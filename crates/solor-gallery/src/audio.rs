use crate::{CITRON, INK, MUTED, PAPER, activation_button, label};
use solor::{Context, Div, IntoElement, SharedString, Styled, component, div, px, text};
use solor_media::{PlaybackState, Player};
use solor_platform::{FilePickerOptions, pick_path};
use std::time::Duration;

pub(super) fn page(player: Player) -> impl IntoElement {
    component(move |cx| {
        let track = cx.signal(SharedString::from("Choose an audio file"));
        let status = cx.signal(SharedString::from("Idle"));
        let picking = cx.signal(false);
        player.observe(cx, move |playback, cx| {
            if let Some(path) = &playback.path {
                let filename = path.file_name().unwrap_or(path.as_os_str());
                cx.set(track, filename.to_string_lossy().into_owned().into())?;
            }
            let label = match &playback.state {
                PlaybackState::Idle => "Idle",
                PlaybackState::Loading => "Opening",
                PlaybackState::Paused => "Paused",
                PlaybackState::Playing => "Playing",
                PlaybackState::Stopped => "Stopped",
                PlaybackState::Ended => "Finished",
                PlaybackState::Failed(error) => error,
            };
            cx.set(status, SharedString::from(label))
        });
        let open_player = player.clone();
        let open = button("Open audio", true, move |cx| {
            if *cx.read(picking)? {
                return Ok(());
            }
            cx.set(picking, true)?;
            let player = open_player.clone();
            cx.spawn(move |cx| async move {
                let selection = pick_path(FilePickerOptions::files().title("Open audio")).await;
                cx.set(picking, false)?;
                let result = selection.and_then(|path| {
                    if let Some(path) = path {
                        player.open(path)?;
                        player.play()?;
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    cx.set(status, error.to_string().into())?;
                }
                Ok(())
            });
            Ok(())
        });
        let controls = div()
            .flex_row()
            .gap(px(8.))
            .child(open)
            .child(transport("Play", player.clone(), Player::play, status))
            .child(transport("Pause", player.clone(), Player::pause, status))
            .child(transport(
                "Rewind to start",
                player,
                |player| player.seek(Duration::ZERO),
                status,
            ));
        div()
            .p(px(22.))
            .items_stretch()
            .gap(px(16.))
            .child(label("Audio", 33., 44.).letter_spacing(px(-1.3)))
            .child(
                div()
                    .p(px(20.))
                    .rounded_lg()
                    .bg(INK)
                    .text_color(PAPER)
                    .gap(px(8.))
                    .child(text(track).text_size(px(24.)).truncate())
                    .child(text(status).text_size(px(15.)).text_color(CITRON)),
            )
            .child(controls)
    })
}

fn transport(
    caption: &'static str,
    player: Player,
    action: impl Fn(&Player) -> anyhow::Result<()> + Clone + 'static,
    status: solor::Signal<SharedString>,
) -> Div {
    button(caption, false, move |cx| {
        if player.playback().path.is_some()
            && let Err(error) = action(&player)
        {
            cx.set(status, error.to_string().into())?;
        }
        Ok(())
    })
}

fn button(
    caption: &'static str,
    primary: bool,
    activate: impl Fn(&mut Context<'_>) -> anyhow::Result<()> + Clone + 'static,
) -> Div {
    activation_button(
        div()
            .px(px(12.))
            .py(px(6.))
            .rounded_md()
            .bg(if primary { CITRON } else { PAPER })
            .text_color(if primary { INK } else { MUTED })
            .child(label(caption, 14., 20.)),
        None,
        activate,
    )
}
