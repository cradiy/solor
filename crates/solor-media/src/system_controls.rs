//! System media controls for application-owned playback.
use anyhow::Result;
use futures_util::{Stream, StreamExt, future::LocalBoxFuture};
use solor_media_core::{MediaCommand, MediaControls, Playback, PlaybackTimeline};
use std::rc::Rc;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;

type Clock = Box<dyn Fn() -> LocalBoxFuture<'static, Result<Option<PlaybackTimeline>>>>;

/// Publishes application snapshots and routes system commands to an application handler.
pub struct MediaSession {
    id: String,
    name: String,
    clock: Option<Clock>,
}

impl MediaSession {
    /// Identifies one session instance and names it in the system media controls.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            clock: None,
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

    /// Serves the supplied playback state until the stream ends or this future is dropped.
    /// The handler receives actions enabled by the latest snapshot.
    pub async fn publish(
        self,
        updates: impl Stream<Item = Playback>,
        on_command: impl Fn(MediaCommand) -> Result<()> + 'static,
    ) -> Result<()> {
        self.run(updates, on_command, |_| true).await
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
        #[cfg(target_os = "macos")]
        {
            macos::publish(self, updates, on_command, is_current).await
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            web::publish(self, updates, on_command, is_current).await
        }
        #[cfg(not(any(
            target_os = "linux",
            target_os = "android",
            target_os = "macos",
            all(target_arch = "wasm32", target_os = "unknown")
        )))]
        {
            let _ = (
                self.id, self.name, self.clock, updates, on_command, is_current,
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
    let clock = player.clone();
    let transport = player.clone();
    let source = player.clone();
    let updates = player
        .updates()
        .skip_while(|p| std::future::ready(p.source.is_none()));
    MediaSession::new(session_id, display_name)
        .with_clock(async move || clock.timeline().await)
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
