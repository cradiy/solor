use anyhow::{Result, bail};
use solor::{
    Styled, Ui, component,
    keyboard::{Key, KeyBinding},
    px, rgb,
};
use solor_media::{PlaybackState, VideoPlayer, video_container};
use solor_platform::{WindowOptions, current_platform};

struct Close;
struct Toggle;

pub(super) fn run(player: VideoPlayer, title: &str) -> Result<()> {
    // Preroll the session that will play in the window, before choosing its initial size.
    let dimensions = pollster::block_on(async {
        let mut updates = player.subscribe();
        while let Some(playback) = updates.next().await {
            if let PlaybackState::Failed(message) = playback.state {
                bail!("{message}");
            }
            if let Some(frame) = playback.frame {
                return Ok(frame.dimensions());
            }
            if playback.state == PlaybackState::Ended {
                break;
            }
        }
        bail!("video ended before its first frame")
    })?;
    let options = WindowOptions::new(title)
        .without_decorations()
        .size(px(1280.), px(720.))
        .fixed_content_size(dimensions)
        .content_bounds_fraction(2.0 / 3.0);
    let mut ui = Ui::new();
    ui.bind_keys([
        KeyBinding::new(Key::Escape, Close),
        KeyBinding::new(Key::Space, Toggle),
    ]);
    current_platform()?.run(move |app| {
        let playback = player.clone();
        app.open_window_with(options, ui, move |window| {
            component(move |_| {
                video_container(player.clone())
                    .bg(rgb(0))
                    .auto_focus()
                    .window_drag_region()
                    .on_action(move |_: &Close, _| {
                        window.close();
                        Ok(())
                    })
                    .on_action(move |_: &Toggle, _| {
                        if player.playback().state == PlaybackState::Playing {
                            player.pause()
                        } else {
                            player.play()
                        }
                    })
            })
        })?;
        playback.play()
    })
}
