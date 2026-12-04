use super::MediaSession;
use anyhow::Result;
use futures_util::{Stream, StreamExt};
use solor_android::MediaNotification;
use solor_media_core::{MediaCommand, Playback, PlaybackState};
use std::{cell::RefCell, pin::pin, rc::Rc, sync::Arc};

pub(super) async fn publish(
    session: MediaSession,
    updates: impl Stream<Item = Playback>,
    on_command: impl Fn(MediaCommand) -> Result<()> + 'static,
    is_current: impl Fn(&Playback) -> bool + 'static,
) -> Result<()> {
    let mut updates = pin!(updates);
    let latest = Rc::new(RefCell::<Option<Playback>>::new(None));
    let on_command = Rc::new(on_command);
    let is_current = Rc::new(is_current);
    let mut notification = None;
    while let Some(snapshot) = updates.next().await {
        if !is_current(&snapshot) {
            continue;
        }
        let Some(source) = &snapshot.source else {
            latest.replace(None);
            notification = None;
            continue;
        };
        let previous = latest.borrow().clone();
        let new_source = previous
            .as_ref()
            .is_none_or(|old| !snapshot.same_source(old));
        if new_source {
            latest.replace(None);
            drop(notification.take());
        }

        let state_changed = new_source
            || previous.as_ref().is_none_or(|old| {
                snapshot.state != old.state
                    || snapshot.capabilities != old.capabilities
                    || snapshot.rate != old.rate
                    || snapshot.rate_range != old.rate_range
                    || snapshot.timeline_revision != old.timeline_revision
                    || snapshot.timeline.map(|sample| sample.duration)
                        != old.timeline.map(|sample| sample.duration)
            });
        let mut timeline = snapshot.timeline;
        if state_changed
            && matches!(
                snapshot.state,
                PlaybackState::Paused | PlaybackState::Playing | PlaybackState::Ended
            )
            && let Some(clock) = &session.clock
        {
            match clock().await {
                Ok(sample) => timeline = sample.or(timeline),
                Err(error) => log::warn!("Could not read the Android media clock: {error:#}"),
            }
        }
        if !is_current(&snapshot) {
            continue;
        }
        if notification.is_none() {
            let latest = latest.clone();
            let on_command = on_command.clone();
            let is_current = is_current.clone();
            let owner = source.clone();
            notification = Some(MediaNotification::open(
                &session.id,
                source.clone(),
                move |command| {
                    let snapshot = latest.borrow().clone();
                    if snapshot.as_ref().is_some_and(|snapshot| {
                        snapshot
                            .source
                            .as_ref()
                            .is_some_and(|source| Arc::ptr_eq(source, &owner))
                            && is_current(snapshot)
                    }) && let Err(error) = on_command(command)
                    {
                        log::warn!("Could not apply Android media command: {error:#}");
                    }
                },
            )?);
        }
        let host = notification.as_ref().unwrap();
        if new_source
            || previous.as_ref().is_none_or(|old| {
                !Arc::ptr_eq(&snapshot.metadata, &old.metadata) || snapshot.artwork != old.artwork
            })
        {
            host.update_metadata(&session.name, &snapshot)?;
        }
        if state_changed {
            host.update_state(&snapshot, timeline)?;
        }
        latest.replace(Some(snapshot));
    }
    Ok(())
}
