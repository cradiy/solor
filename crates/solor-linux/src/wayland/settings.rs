use super::wake::EventWake;
use anyhow::{Context as _, Result};
use dbus::{
    arg::{PropMap, Variant, prop_cast},
    blocking::Connection,
    channel::{BusType, Channel},
    message::MatchRule,
};
use rustix::{
    event::{PollFd, PollFlags, poll},
    io::retry_on_intr,
};
use solor::platform::ColorScheme;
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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Preferences {
    pub(super) reduced_motion: bool,
    pub(super) color_scheme: Option<ColorScheme>,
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
        current.reduced_motion = prop_cast::<u32>(values, REDUCED_MOTION) == Some(&1);
        current.color_scheme =
            prop_cast::<u32>(values, COLOR_SCHEME).and_then(|value| color_scheme(*value));
    }
    let mut last = Preferences::default();
    let channel = connection.channel();
    loop {
        while let Some(message) = channel.pop_message() {
            if signal.matches(&message)
                && let Ok((APPEARANCE, key, Variant(value))) =
                    message.read3::<&str, &str, Variant<u32>>()
            {
                match key {
                    REDUCED_MOTION => current.reduced_motion = value == 1,
                    COLOR_SCHEME => current.color_scheme = color_scheme(value),
                    _ => {}
                }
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

fn color_scheme(value: u32) -> Option<ColorScheme> {
    match value {
        1 => Some(ColorScheme::Dark),
        2 => Some(ColorScheme::Light),
        _ => None,
    }
}
