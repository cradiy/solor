//! Linux desktop media controls for an application-selected player.
#![cfg(target_os = "linux")]

mod artwork;
mod metadata;

use anyhow::Result;
use futures_lite::future;
use mpris_server::{PlaybackStatus, Player as DesktopPlayer, TrackId};
use solor_media::{PlaybackState, Player};
use std::sync::Arc;

/// Publishes the selected player on the session bus after its first source is opened.
/// `bus_name_suffix` identifies the player under `org.mpris.MediaPlayer2`;
/// `identity` is the name shown by the desktop. Dropping the future unpublishes it.
pub async fn serve(player: &Player, bus_name_suffix: &str, identity: &str) -> Result<()> {
    let mut updates = player.subscribe();
    let mut playback = loop {
        let Some(snapshot) = updates.next().await else {
            return Ok(());
        };
        if snapshot.path.is_some() {
            break snapshot;
        }
    };
    let desktop = DesktopPlayer::builder(bus_name_suffix)
        .identity(identity)
        .build()
        .await?;
    let control = |action: fn(&Player) -> Result<()>| {
        let player = player.clone();
        move |_: &DesktopPlayer| {
            if let Err(error) = action(&player) {
                log::warn!("Desktop playback command failed: {error:#}");
            }
        }
    };
    desktop.connect_play(control(Player::play));
    desktop.connect_pause(control(Player::pause));
    desktop.connect_play_pause(control(Player::toggle_playback));
    desktop.connect_stop(control(Player::stop));

    let publish = async {
        let mut track = None;
        let mut track_number = 0_u64;
        loop {
            if let Some(path) = &playback.path
                && !track
                    .as_ref()
                    .is_some_and(|(last, _cover)| Arc::ptr_eq(path, last))
            {
                track_number += 1;
                let id =
                    TrackId::try_from(format!("/org/mpris/MediaPlayer2/track/{track_number}"))?;
                let source = path.clone();
                let artwork = playback.artwork.clone();
                let (metadata, embedded) =
                    blocking::unblock(move || metadata::read(&source, id, artwork.as_deref()))
                        .await;
                if !player
                    .playback()
                    .path
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(path, current))
                {
                    let Some(next) = updates.next().await else {
                        return Ok(());
                    };
                    playback = next;
                    continue;
                }
                desktop.set_metadata(metadata).await?;
                track = Some((path.clone(), embedded));
            }
            let status = match playback.state {
                PlaybackState::Playing => PlaybackStatus::Playing,
                PlaybackState::Paused => PlaybackStatus::Paused,
                _ => PlaybackStatus::Stopped,
            };
            let ready = matches!(
                playback.state,
                PlaybackState::Paused
                    | PlaybackState::Playing
                    | PlaybackState::Stopped
                    | PlaybackState::Ended
            );
            desktop.set_can_play(ready).await?;
            desktop.set_can_pause(ready).await?;
            desktop.set_playback_status(status).await?;
            let Some(next) = updates.next().await else {
                return Ok(());
            };
            playback = next;
        }
    };
    future::race(publish, async {
        desktop.run().await;
        Ok(())
    })
    .await
}
