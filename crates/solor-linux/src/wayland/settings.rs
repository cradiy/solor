use super::wake::EventWake;
use anyhow::{Context as _, Result};
use dbus::{
    Message,
    arg::{ArgType, Iter, PropMap, RefArg, Variant, prop_cast},
    blocking::Connection,
    channel::{BusType, Channel},
    message::MatchRule,
};
use rustix::{
    event::{PollFd, PollFlags, poll},
    io::retry_on_intr,
};
use solor::{Rgba, platform::ColorScheme};
use std::{
    collections::HashMap,
    os::fd::BorrowedFd,
    sync::{Arc, Mutex},
    task::Wake,
    thread,
    time::Duration,
};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
const REDUCED_MOTION: &str = "reduced-motion";
const COLOR_SCHEME: &str = "color-scheme";
const ACCENT_COLOR: &str = "accent-color";

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Preferences {
    pub(super) reduced_motion: bool,
    pub(super) color_scheme: Option<ColorScheme>,
    pub(super) accent_color: Option<Rgba>,
}

pub(super) struct Monitor {
    pending: Arc<Mutex<Option<Preferences>>>,
    stop: Arc<EventWake>,
}

impl Monitor {
    pub(super) fn start(wake: Arc<EventWake>) -> Result<Self> {
        let stop = EventWake::new()?;
        let pending = Arc::new(Mutex::new(None));
        let worker_stop = stop.clone();
        let worker_pending = pending.clone();
        thread::Builder::new()
            .name("solor-desktop-settings".into())
            .spawn(move || {
                if let Err(error) = watch(&worker_stop, |settings| {
                    *worker_pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(settings);
                    wake.wake_by_ref();
                }) {
                    log::debug!("observe desktop appearance settings: {error:#}");
                }
            })?;
        Ok(Self { pending, stop })
    }

    pub(super) fn take(&self) -> Option<Preferences> {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.wake_by_ref();
    }
}

fn watch(stop: &EventWake, mut publish: impl FnMut(Preferences)) -> Result<()> {
    let mut channel = Channel::get_private(BusType::Session)?;
    channel.set_watch_enabled(true);
    let connection = Connection::from(channel);
    let signal = MatchRule::new_signal(INTERFACE, "SettingChanged")
        .with_sender(PORTAL)
        .with_path(OBJECT);
    connection.add_match_no_cb(&signal.match_str())?;
    let proxy = connection.with_proxy(PORTAL, OBJECT, Duration::from_secs(2));
    let initial: Result<(HashMap<String, PropMap>,), _> =
        proxy.method_call(INTERFACE, "ReadAll", (vec![APPEARANCE],));
    let mut current = Preferences::default();
    if let Ok((namespaces,)) = initial
        && let Some(values) = namespaces.get(APPEARANCE)
    {
        apply_read_all(&mut current, values);
    }
    let mut last = Preferences::default();
    let channel = connection.channel();
    loop {
        while let Some(message) = channel.pop_message() {
            if signal.matches(&message) {
                apply_setting_changed(&mut current, &message);
            }
        }
        if last != current {
            last = current;
            publish(current);
        }
        anyhow::ensure!(channel.is_connected(), "desktop settings bus disconnected");
        let watch = channel.watch();
        let mut interest = PollFlags::empty();
        interest.set(PollFlags::IN, watch.read);
        interest.set(PollFlags::OUT, watch.write);
        #[allow(unsafe_code)]
        // SAFETY: The connected channel owns this socket and is only used on
        // this thread. The temporary poll borrows it before libdbus runs again.
        let events = unsafe {
            let fd = BorrowedFd::borrow_raw(watch.fd);
            let mut events = [
                PollFd::new(&stop.0, PollFlags::IN),
                PollFd::new(&fd, interest),
            ];
            retry_on_intr(|| poll(&mut events, None))?;
            events[0].revents()
        };
        if !events.is_empty() {
            return Ok(());
        }
        channel
            .read_write(Some(Duration::ZERO))
            .ok()
            .context("read desktop settings bus")?;
    }
}

fn apply_read_all(current: &mut Preferences, values: &PropMap) {
    current.reduced_motion = prop_cast::<u32>(values, REDUCED_MOTION) == Some(&1);
    current.color_scheme =
        prop_cast::<u32>(values, COLOR_SCHEME).and_then(|value| color_scheme(*value));
    current.accent_color = values
        .get(ACCENT_COLOR)
        .and_then(|variant| accent_color_from_refarg(&*variant.0));
}

fn apply_setting_changed(current: &mut Preferences, message: &Message) {
    let Ok((APPEARANCE, key, Variant(mut value))) =
        message.read3::<&str, &str, Variant<Iter<'_>>>()
    else {
        return;
    };
    match key {
        REDUCED_MOTION => {
            if let Some(v) = value.get::<u32>() {
                current.reduced_motion = v == 1;
            }
        }
        COLOR_SCHEME => {
            if let Some(v) = value.get::<u32>() {
                current.color_scheme = color_scheme(v);
            }
        }
        ACCENT_COLOR => {
            if let Some(rgb) = value.get::<(f64, f64, f64)>() {
                current.accent_color = srgb_accent_color(rgb);
            }
        }
        _ => {}
    }
}

fn accent_color_from_refarg(mut arg: &dyn RefArg) -> Option<Rgba> {
    while arg.arg_type() == ArgType::Variant {
        arg = arg.as_iter()?.next()?;
    }
    if arg.arg_type() != ArgType::Struct {
        return None;
    }
    let mut fields = arg.as_iter()?;
    let read_double = |field: &dyn RefArg| -> Option<f64> {
        (field.arg_type() == ArgType::Double)
            .then(|| field.as_f64())
            .flatten()
    };
    let r = read_double(fields.next()?)?;
    let g = read_double(fields.next()?)?;
    let b = read_double(fields.next()?)?;
    if fields.next().is_some() {
        return None;
    }
    srgb_accent_color((r, g, b))
}

fn srgb_accent_color((r, g, b): (f64, f64, f64)) -> Option<Rgba> {
    let channel = |v: f64| -> Option<u8> {
        (v.is_finite() && (0.0..=1.0).contains(&v)).then(|| (v * 255.0).round() as u8)
    };
    Some(Rgba::new(channel(r)?, channel(g)?, channel(b)?, 255))
}

fn color_scheme(value: u32) -> Option<ColorScheme> {
    match value {
        1 => Some(ColorScheme::Dark),
        2 => Some(ColorScheme::Light),
        _ => None,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/settings.rs"]
mod tests;
