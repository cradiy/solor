use anyhow::{Result, bail};
use solor::{
    Styled, Ui, component,
    keyboard::{Key, KeyBinding},
    px, rgb,
};
use solor_media::{MediaSource, PlaybackState, VideoPlayer};
use solor_platform::{PendingContentSize, WindowOptions, current_platform};

struct Close;
struct Toggle;

pub(super) fn run(
    player: VideoPlayer,
    source: MediaSource,
    title: &str,
    text_subtitles: bool,
) -> Result<()> {
    let dimensions = PendingContentSize::default();
    let options = WindowOptions::new(title)
        .without_decorations()
        .size(px(1280.), px(720.))
        .deferred_content_size(&dimensions)
        .content_bounds_fraction(2.0 / 3.0);
    let mut ui = Ui::new();
    ui.bind_keys([
        KeyBinding::new(Key::Escape, Close),
        KeyBinding::new(Key::Space, Toggle),
    ]);
    let initial_size = dimensions.clone();
    current_platform()?.run(move |app| {
        let playback = player.clone();
        let window = app.open_window_with(options, ui, move |window| {
            component(move |cx| {
                let startup = player.clone();
                cx.spawn(move |_| async move {
                    let mut updates = startup.subscribe();
                    while let Some(snapshot) = updates.next().await {
                        if let PlaybackState::Failed(message) = snapshot.state {
                            bail!("{message}");
                        }
                        if let Some(frame) = snapshot.frame {
                            initial_size.resolve(frame.dimensions())?;
                            return startup.play();
                        }
                        if snapshot.state == PlaybackState::Ended {
                            break;
                        }
                    }
                    bail!("video ended before its first frame")
                });
                super::player::publish_controls(cx, player.clone());
                super::player::video_surface(&player, text_subtitles, cx)
                    .bg(rgb(0))
                    .auto_focus()
                    .window_drag_region()
                    .on_action(move |_: &Close, _| {
                        window.close();
                        Ok(())
                    })
                    .on_action(move |_: &Toggle, _| player.toggle_playback())
            })
        })?;
        playback.set_output_window(&window);
        playback.open(source)
    })
}
