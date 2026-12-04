use crate::{CITRON, INK, MUTED, PAPER, activation_button, label};
use solor::clipboard::Clipboard;
use solor::{Context, Div, IntoElement, SharedString, Styled, component, div, px, text};
use solor_media::{AudioPlayer, PlaybackState, Url};
use solor_platform::{FilePickerOptions, pick_file};
use std::time::Duration;

pub(super) fn page(player: AudioPlayer, clipboard: Clipboard) -> impl IntoElement {
    component(move |cx| {
        let track = cx.signal(SharedString::from("Choose an audio file"));
        let status = cx.signal(SharedString::from("Idle"));
        let gain = cx.signal(SharedString::from("100%"));
        let picking = cx.signal(false);
        player.observe(cx, move |playback, cx| {
            if let Some(source) = &playback.source {
                cx.set(track, source.display_name().into_owned().into())?;
            }
            cx.set(
                gain,
                if playback.muted {
                    "Muted".into()
                } else {
                    format!("{:.0}%", playback.volume * 100.).into()
                },
            )?;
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
                let selection = pick_file(FilePickerOptions::files().title("Open audio")).await;
                cx.set(picking, false)?;
                let result = selection.and_then(|file| {
                    if let Some(file) = file {
                        player.open(file)?;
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
        let sources = div().flex_row().flex_wrap().gap(px(8.)).child(open);
        let sources = if cfg!(target_os = "android") {
            sources
        } else {
            let stream_player = player.clone();
            sources.child(button("Play URL from clipboard", false, move |cx| {
                let read = clipboard.read_text();
                let player = stream_player.clone();
                cx.spawn(move |cx| async move {
                    let result = async {
                        let input = read
                            .await?
                            .ok_or_else(|| anyhow::anyhow!("Copy an audio URL first"))?;
                        player.open(Url::parse(input.trim())?)?;
                        player.play()
                    }
                    .await;
                    if let Err(error) = result {
                        cx.set(status, error.to_string().into())?;
                    }
                    Ok(())
                });
                Ok(())
            }))
        };
        let volume = div()
            .flex_row()
            .gap(px(8.))
            .items_center()
            .child(transport(
                "Quieter",
                player.clone(),
                |p| p.set_volume((p.playback().volume - 0.1).max(0.)),
                status,
            ))
            .child(text(gain))
            .child(transport(
                "Louder",
                player.clone(),
                |p| p.set_volume((p.playback().volume + 0.1).min(1.)),
                status,
            ))
            .child(transport(
                "Toggle mute",
                player.clone(),
                |p| p.set_muted(!p.playback().muted),
                status,
            ));
        let controls = div()
            .flex_row()
            .flex_wrap()
            .gap(px(8.))
            .child(transport("Play", player.clone(), AudioPlayer::play, status))
            .child(transport(
                "Pause",
                player.clone(),
                AudioPlayer::pause,
                status,
            ))
            .child(transport("Stop", player.clone(), AudioPlayer::stop, status))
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
            .child(sources)
            .child(controls)
            .child(volume)
    })
}

fn transport(
    caption: &'static str,
    player: AudioPlayer,
    action: impl Fn(&AudioPlayer) -> anyhow::Result<()> + Clone + 'static,
    status: solor::Signal<SharedString>,
) -> Div {
    button(caption, false, move |cx| {
        if player.playback().source.is_some()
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
