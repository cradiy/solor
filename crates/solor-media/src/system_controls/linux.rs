mod artwork;
mod desktop;
mod metadata;

use super::MediaSession;
use anyhow::Result;
use desktop::{Desktop, time};
use futures_lite::{StreamExt, future};
use mpris_server::{LocalServer, Property, Signal, TrackId};
use solor_media_core::{MediaCommand, Playback};
use std::{pin::pin, sync::Arc};

pub(super) async fn publish(
    session: MediaSession,
    updates: impl futures_util::Stream<Item = Playback>,
    on_command: impl Fn(MediaCommand) -> Result<()> + 'static,
    is_current: impl Fn(&Playback) -> bool + 'static,
) -> Result<()> {
    let mut updates = pin!(updates);
    let Some(mut snapshot) = updates.next().await else {
        return Ok(());
    };
    let desktop = Desktop::new(
        session.name,
        session.desktop_entry.unwrap_or_default(),
        session.on_raise,
        session.clock,
        on_command,
        is_current,
    );
    let server = LocalServer::new(&session.id, desktop).await?;
    let publish = async {
        let mut number = 0;
        loop {
            publish_snapshot(&server, snapshot, &mut number).await?;
            let Some(next) = updates.next().await else {
                return Ok(());
            };
            snapshot = next;
        }
    };
    future::race(publish, async {
        server.run().await;
        Ok(())
    })
    .await
}

async fn publish_snapshot(
    server: &LocalServer<Desktop>,
    snapshot: Playback,
    number: &mut u64,
) -> Result<()> {
    let desktop = server.imp();
    let (new_track, tags_changed) = {
        let last = desktop.source.borrow();
        let same = last.as_ref().is_some_and(|p| snapshot.same_source(p));
        let changed = last.as_ref().is_none_or(|p| {
            !Arc::ptr_eq(&snapshot.metadata, &p.metadata) || snapshot.artwork != p.artwork
        });
        (!same && snapshot.source.is_some(), changed)
    };
    let tags = if snapshot.source.is_none() {
        Some((mpris_server::Metadata::default(), None))
    } else if new_track || tags_changed {
        if new_track {
            *number += 1;
        }
        let id = TrackId::try_from(format!("/org/mpris/MediaPlayer2/track/{number}"))?;
        let track = snapshot.clone();
        Some(blocking::unblock(move || metadata::publish(&track, id)).await)
    } else {
        None
    };
    if !(desktop.is_current)(&snapshot) {
        return Ok(());
    }
    let mut changes = Vec::new();
    let length = snapshot.duration.map(time);
    if let Some((mut metadata, cover)) = tags {
        metadata.set_length(length);
        changes.push(Property::Metadata(metadata.clone()));
        desktop.metadata.replace(metadata);
        desktop.cover.replace(cover);
    } else if desktop.metadata.borrow().length() != length {
        let mut metadata = desktop.metadata.borrow_mut();
        metadata.set_length(length);
        changes.push(Property::Metadata(metadata.clone()));
    }

    let status = desktop::status(&snapshot);
    if desktop.status.replace(status) != status {
        changes.push(Property::PlaybackStatus(status));
    }
    let capabilities = snapshot.capabilities;
    let old = desktop.capabilities.replace(capabilities);
    for (changed, property) in [
        (
            old.play != capabilities.play,
            Property::CanPlay(capabilities.play),
        ),
        (
            old.pause != capabilities.pause,
            Property::CanPause(capabilities.pause),
        ),
        (
            old.seek != capabilities.seek,
            Property::CanSeek(capabilities.seek),
        ),
        (
            old.next != capabilities.next,
            Property::CanGoNext(capabilities.next),
        ),
        (
            old.previous != capabilities.previous,
            Property::CanGoPrevious(capabilities.previous),
        ),
    ] {
        if changed {
            changes.push(property);
        }
    }
    let volume = f64::from(snapshot.effective_volume());
    if desktop.volume.replace(volume) != volume {
        changes.push(Property::Volume(volume));
    }
    let rate = snapshot.rate;
    let (min, max) = (*snapshot.rate_range.start(), *snapshot.rate_range.end());
    let revision = snapshot.timeline_revision;
    let clock_anchor = snapshot.clock_anchor;
    let previous = desktop.source.replace(Some(snapshot));
    let old = previous.as_ref();
    if rate != old.map_or(1.0, |p| p.rate) {
        changes.push(Property::Rate(rate));
    }
    if min != old.map_or(1.0, |p| *p.rate_range.start()) {
        changes.push(Property::MinimumRate(min));
    }
    if max != old.map_or(1.0, |p| *p.rate_range.end()) {
        changes.push(Property::MaximumRate(max));
    }
    if !changes.is_empty() {
        server.properties_changed(changes).await?;
    }
    if !new_track
        && previous.is_some_and(|p| p.timeline_revision != revision)
        && let Some(position) = clock_anchor
    {
        server
            .emit(Signal::Seeked {
                position: time(position),
            })
            .await?;
    }
    Ok(())
}
