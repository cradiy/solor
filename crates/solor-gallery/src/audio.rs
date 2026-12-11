use crate::{
    INK, LILAC, LINE, MUTED, PAPER, activation_button, label, mode_color, specimen_view,
    theme_color,
};
use solor::clipboard::Clipboard;
use solor::{Context, Div, IntoElement, SharedString, Styled, component, div, px, text};
use solor_media::{AudioPlayer, PlaybackState, Url};
use solor_platform::{FilePickerOptions, pick_file};
use std::time::Duration;

mod outputs;

pub(super) fn page(player: AudioPlayer, clipboard: Clipboard, compact: bool) -> impl IntoElement {
    component(move |cx| {
        let track = cx.signal(SharedString::from("Choose an audio file"));
        let status = cx.signal(SharedString::from("Idle"));
        let gain = cx.signal(SharedString::from("100%"));
        let rate = cx.signal(SharedString::from("1.00×"));
        let adjustable_rate = cx.signal(false);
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
            cx.set(rate, format!("{:.2}×", playback.rate).into())?;
            cx.set(
                adjustable_rate,
                playback.rate_range.start() < playback.rate_range.end()
                    && !matches!(playback.state, PlaybackState::Failed(_)),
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
                let selection = pick_file(FilePickerOptions::default().title("Open audio")).await;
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
        let sources = if player.supports_url_sources() {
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
        } else {
            sources
        };
        let volume = div()
            .flex_row()
            .flex_wrap()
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
                player.clone(),
                |player| player.seek(Duration::ZERO),
                status,
            ));
        let hero_bg = mode_color(cx, INK, "surface");
        let hero_fg = mode_color(cx, PAPER, "foreground");
        let hero_accent = mode_color(cx, LILAC, "primary");
        let hero_edge = theme_color(cx, "edge", LINE);
        let page = div()
            .p(px(if compact { 14. } else { 22. }))
            .items_stretch()
            .gap(px(16.))
            .child(
                label(
                    "Audio",
                    if compact { 28. } else { 33. },
                    if compact { 36. } else { 44. },
                )
                .letter_spacing(px(-1.3)),
            )
            .child(
                div()
                    .p(px(if compact { 16. } else { 20. }))
                    .rounded_lg()
                    .bg(hero_bg)
                    .border(px(1.))
                    .border_color(hero_edge)
                    .text_color(hero_fg)
                    .gap(px(8.))
                    .child(
                        text(track)
                            .text_size(px(if compact { 20. } else { 24. }))
                            .truncate(),
                    )
                    .child(text(status).text_size(px(15.)).text_color(hero_accent)),
            )
            .child(sources)
            .child(controls)
            .child(volume)
            .children(outputs::panel(cx));
        specimen_view(page.child_when(adjustable_rate, move || {
            div()
                .flex_row()
                .flex_wrap()
                .gap(px(8.))
                .items_center()
                .child(rate_button("Slower", player.clone(), -0.25, status))
                .child(text(rate))
                .child(rate_button("Faster", player.clone(), 0.25, status))
        }))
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

fn rate_button(
    caption: &'static str,
    player: AudioPlayer,
    step: f64,
    status: solor::Signal<SharedString>,
) -> Div {
    button(caption, false, move |cx| {
        let playback = player.playback();
        let rate =
            (playback.rate + step).clamp(*playback.rate_range.start(), *playback.rate_range.end());
        if playback.source.is_some() && rate != playback.rate {
            let player = player.clone();
            cx.spawn(move |cx| async move {
                if let Err(error) = player.set_playback_rate(rate).await {
                    cx.set(status, error.to_string().into())?;
                }
                Ok(())
            });
        }
        Ok(())
    })
}

fn button(
    caption: impl Into<SharedString>,
    primary: bool,
    activate: impl Fn(&mut Context<'_>) -> anyhow::Result<()> + Clone + 'static,
) -> Div {
    let caption = caption.into();
    div().child(component(move |cx| {
        let bg = if primary {
            mode_color(cx, LILAC, "primary_subtle")
        } else {
            theme_color(cx, "muted_surface", PAPER)
        };
        let fg = if primary {
            theme_color(cx, "primary_foreground", INK)
        } else {
            theme_color(cx, "foreground", MUTED)
        };
        activation_button(
            div()
                .px(px(12.))
                .py(px(6.))
                .rounded_md()
                .bg(bg)
                .text_color(fg)
                .child(
                    text(caption.clone())
                        .text_size(px(14.))
                        .line_height(px(20.)),
                ),
            None,
            activate.clone(),
        )
    }))
}
