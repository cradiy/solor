//! Linux desktop media controls for an application-selected player.
#![cfg(target_os = "linux")]

mod artwork;
mod desktop;
mod metadata;

use anyhow::Result;
use desktop::{Desktop, time};
use futures_lite::future;
use mpris_server::{LocalServer, Property, Signal, TrackId};
use solor_media::{Playback, Player};

/// Publishes the selected player on the session bus after its first source is opened.
/// `bus_name_suffix` identifies the player under `org.mpris.MediaPlayer2`;
/// `identity` is the name shown by the desktop. Dropping the future unpublishes it.
pub async fn serve(player: &Player, bus_name_suffix: &str, identity: &str) -> Result<()> {
    let mut updates = player.subscribe();
    let mut snapshot = loop {
        let Some(snapshot) = updates.next().await else {
            return Ok(());
        };
        if snapshot.path.is_some() {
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
    server: &LocalServer<Desktop>,
    snapshot: Playback,
    number: &mut u64,
) -> Result<()> {
    let desktop = server.imp();
    let new_track = !desktop
        .source
        .borrow()
        .as_ref()
        .is_some_and(|last| snapshot.same_source(last));
    let tags = if new_track {
        let Some(path) = snapshot.path.clone() else {
            return Ok(());
        };
        *number += 1;
        let id = TrackId::try_from(format!("/org/mpris/MediaPlayer2/track/{number}"))?;
        let artwork = snapshot.artwork.clone();
        Some(blocking::unblock(move || metadata::read(&path, id, artwork.as_deref())).await)
    } else {
        None
    };
    let timeline = snapshot.timeline;
    if !snapshot.same_source(&desktop.player.playback()) {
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
