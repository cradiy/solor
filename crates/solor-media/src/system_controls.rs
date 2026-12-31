//! System media controls for application-owned playback.
use anyhow::Result;
use futures_util::{Stream, StreamExt, future::LocalBoxFuture};
use solor_media_core::{MediaCommand, MediaControls, Playback, PlaybackTimeline};
use std::rc::Rc;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod macos;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;
#[cfg(target_os = "windows")]
mod windows;

type Clock = Box<dyn Fn() -> LocalBoxFuture<'static, Result<Option<PlaybackTimeline>>>>;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) type RaiseHandler = Box<dyn Fn() -> Result<()>>;

/// Publishes application snapshots and routes system commands to an application handler.
pub struct MediaSession {
    id: String,
    name: String,
    clock: Option<Clock>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    desktop_entry: Option<String>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    on_raise: Option<RaiseHandler>,
}

impl MediaSession {
    /// Identifies one session instance and names it in the system media controls.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            clock: None,
            desktop_entry: None,
            on_raise: None,
        }
    }

    /// Queries a live clock for position reads and relative seeks.
    /// By default these use the timeline anchor in the latest published snapshot.
    pub fn with_clock(
        mut self,
        clock: impl AsyncFn() -> Result<Option<PlaybackTimeline>> + 'static,
    ) -> Self {
        let clock = Rc::new(clock);
        self.clock = Some(Box::new(move || {
            let clock = clock.clone();
            Box::pin(async move { clock().await })
        }));
        self
    }

    /// Associates a desktop entry name (basename without `.desktop`) so Linux
    /// MPRIS hosts can match the application's `.desktop` icon and metadata.
    pub fn with_desktop_entry(mut self, entry: impl Into<String>) -> Self {
        let raw = entry.into();
        let trimmed = raw.strip_suffix(".desktop").unwrap_or(&raw).trim();
        self.desktop_entry = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }

    /// Registers a handler invoked when the system media control asks to raise
    /// or focus the application window (enables MPRIS `CanRaise`).
    pub fn with_raise(mut self, on_raise: impl Fn() -> Result<()> + 'static) -> Self {
        self.on_raise = Some(Box::new(on_raise));
        self
    }

    /// Serves the supplied playback state until the stream ends or this future is dropped.
    /// The handler receives actions enabled by the latest snapshot.
    pub async fn publish(
        self,
        updates: impl Stream<Item = Playback>,
        on_command: impl Fn(MediaCommand) -> Result<()> + 'static,
    ) -> Result<()> {
        self.run(updates, on_command, |_| true).await
    }

    /// Publishes the transport, clock, and metadata of a player once a source is opened.
    pub async fn publish_player(self, player: &impl MediaControls) -> Result<()> {
        let clock = player.clone();
        let transport = player.clone();
        let source = player.clone();
        let updates = player
            .updates()
            .skip_while(|p| std::future::ready(p.source.is_none()));
        self.with_clock(async move || clock.timeline().await)
            .run(
                updates,
                move |cmd| transport.control(cmd),
                move |p| {
                    let live = source.playback();
                    (live.source.is_none() && p.source.is_none()) || p.same_source(&live)
                },
            )
            .await
    }

    async fn run(
        self,
        updates: impl Stream<Item = Playback>,
        on_command: impl Fn(MediaCommand) -> Result<()> + 'static,
        is_current: impl Fn(&Playback) -> bool + 'static,
    ) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            android::publish(self, updates, on_command, is_current).await
        }
        #[cfg(target_os = "linux")]
        {
            linux::publish(self, updates, on_command, is_current).await
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            macos::publish(self, updates, on_command, is_current).await
        }
        #[cfg(target_os = "windows")]
        {
            windows::publish(self, updates, on_command, is_current).await
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            web::publish(self, updates, on_command, is_current).await
        }
        #[cfg(not(any(
            target_os = "linux",
            target_os = "android",
            target_os = "macos",
            target_os = "ios",
            target_os = "windows",
            all(target_arch = "wasm32", target_os = "unknown")
        )))]
        {
            let _ = (
                self.id,
                self.name,
                self.clock,
                self.desktop_entry,
                self.on_raise,
                updates,
                on_command,
                is_current,
            );
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "system media controls are unavailable on this target",
            )
            .into())
        }
    }
}

/// Publishes the transport, clock and metadata of a player once a source is opened.
pub async fn publish(
    player: &impl MediaControls,
    session_id: &str,
    display_name: &str,
) -> Result<()> {
    MediaSession::new(session_id, display_name)
        .publish_player(player)
        .await
}
