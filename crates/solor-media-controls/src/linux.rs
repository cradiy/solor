mod artwork;
mod desktop;
mod metadata;

use anyhow::Result;
use desktop::{Desktop, time};
use futures_lite::{StreamExt, future};
use mpris_server::{LocalServer, Property, Signal, TrackId};
use solor_media_core::{MediaControls, Playback};
use std::{pin::pin, sync::Arc};

pub(super) async fn publish(
    player: &impl MediaControls,
    bus_name_suffix: &str,
    identity: &str,
) -> Result<()> {
    let mut updates = pin!(player.updates());
    let mut snapshot = loop {
        let Some(snapshot) = updates.next().await else {
            return Ok(());
        };
        if snapshot.source.is_some() {
            break snapshot;
        }
    };
    let server = LocalServer::new(bus_name_suffix, Desktop::new(player.clone(), identity)).await?;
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
    server: &LocalServer<Desktop<impl MediaControls>>,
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
    let timeline = snapshot.timeline;
    let current = desktop.player.playback();
    if (snapshot.source.is_some() || current.source.is_some()) && !snapshot.same_source(&current) {
        return Ok(());
    }

    let mut changes = Vec::new();
    let length = timeline.and_then(|t| t.duration).map(time);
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
    let ready = desktop::ready(&snapshot);
    if desktop.ready.replace(ready) != ready {
        changes.extend([Property::CanPlay(ready), Property::CanPause(ready)]);
    }
    let seekable = ready && timeline.is_some_and(|t| t.seekable);
    if desktop.seekable.replace(seekable) != seekable {
        changes.push(Property::CanSeek(seekable));
    }
    let volume = f64::from(snapshot.effective_volume());
    if desktop.volume.replace(volume) != volume {
        changes.push(Property::Volume(volume));
    }
    let revision = snapshot.timeline_revision;
    let previous = desktop.source.replace(Some(snapshot));
    if !changes.is_empty() {
        server.properties_changed(changes).await?;
    }
    if !new_track
        && previous.is_some_and(|p| p.timeline_revision != revision)
        && let Some(timeline) = timeline
    {
        server
            .emit(Signal::Seeked {
                position: time(timeline.position),
            })
            .await?;
    }
    Ok(())
}
