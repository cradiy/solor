use super::timeline;
use anyhow::Result;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use clap::{Arg, ArgAction, Command, value_parser};
use solor::{
    Context, Div, Fill, IntoElement, Rgba, SharedString, Styled, Ui, component, div, px, rgb, svg,
    text,
};
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use solor_media::Url;
use solor_media::{MediaSource, PlaybackState, SeekMode, VideoPlayer, video_container};
use solor_media_backend::SystemVideoBackend;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use solor_platform::current_platform;
#[cfg(any(
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
))]
use solor_platform::run_window;
#[cfg(target_os = "ios")]
use solor_platform::run_window_with;
use solor_platform::{FilePickerOptions, WindowOptions, pick_file};
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use std::path::PathBuf;

pub(super) const ACCENT: Rgba = rgb(0xa6efc7);
const INK: Rgba = rgb(0x101715);
const PAPER: Rgba = rgb(0xf0f4f2);
const MUTED: Rgba = rgb(0xa4afab);

const PLAY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M7 4.8a1 1 0 0 1 1.5-.86l12 7.2a1 1 0 0 1 0 1.72l-12 7.2A1 1 0 0 1 7 19.2z"/></svg>"#;
const PAUSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="5" y="4" width="5" height="16" rx="1.3"/><rect x="14" y="4" width="5" height="16" rx="1.3"/></svg>"#;
const SPEAKER: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M3 9h4l6-5v16l-6-5H3z"/><path d="M16 8q4 4 0 8m2-11q7 7 0 14" fill="none" stroke="black" stroke-width="1.7"/></svg>"#;
#[cfg(not(target_os = "android"))]
const NEXT_FRAME: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5 4.5v15l11-7.5z"/><rect x="17" y="4" width="2" height="16" rx="1"/></svg>"#;
const FOLDER: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="none" stroke="black" stroke-width="1.7" stroke-linejoin="round" d="M3 18V6a1 1 0 0 1 1-1h5l2.5 3H19a1 1 0 0 1 1 1v2M3 18l3-7h16l-3 8H4z"/></svg>"#;
const FILM: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="none" stroke="black" stroke-width="1.5"><rect x="2" y="4" width="20" height="16" rx="2"/><path d="M7 4v16m10-16v16M2 9h5m-5 6h5m10-6h5m-5 6h5"/></g></svg>"#;

fn surface(cx: &mut Context<'_>, base: Rgba, hover: Rgba) -> Div {
    let color = cx.signal(Fill::from(base));
    div()
        .flex_none()
        .items_center()
        .justify_center()
        .bg(color)
        .cursor_pointer()
        .on_hover(move |inside, cx| cx.set(color, if inside { hover } else { base }.into()))
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn source(input: PathBuf) -> Result<MediaSource> {
    if let Some(text) = input.to_str()
        && let Some((scheme, _)) = text.split_once("://")
        && (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
    {
        return Ok(Url::parse(text)?.into());
    }
    Ok(input.into())
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub(super) fn run() -> Result<()> {
    let urls = cfg!(any(
        target_os = "macos",
        feature = "network",
        feature = "media"
    ));
    let args = Command::new("video")
        .arg(
            Arg::new("source")
                .help(if urls {
                    "Video file or HTTP(S) URL"
                } else {
                    "Video file"
                })
                .value_parser(value_parser!(PathBuf)),
        )
        .arg(
            Arg::new("borderless")
                .long("borderless")
                .action(ArgAction::SetTrue)
                .requires("source")
                .help("Play in a draggable, undecorated window (Space to pause, Escape to close)"),
        );
    let args = args.arg(
        Arg::new("text-subtitles")
            .long("text-subtitles")
            .action(ArgAction::SetTrue)
            .help("Draw embedded text subtitles with Solor"),
    );
    let mut args = args.get_matches();
    let text_subtitles = args.get_flag("text-subtitles");
    let backend = if text_subtitles {
        SystemVideoBackend::with_subtitle_cues()
    } else {
        SystemVideoBackend::default()
    };
    let player = VideoPlayer::with_backend(backend)?;
    let source = args
        .remove_one::<PathBuf>("source")
        .map(source)
        .transpose()?;
    let title = source
        .as_ref()
        .map(|s| SharedString::from(s.display_name().as_ref()))
        .unwrap_or_else(|| "Video player".into());
    if args.get_flag("borderless") {
        return super::borderless::run(
            player,
            source.expect("borderless requires a source"),
            &title,
            text_subtitles,
        );
    }
    current_platform()?.run(move |app| {
        let window = app.open_window(
            WindowOptions::new("Solor · Video")
                .size(px(840.), px(534.))
                .min_size(px(300.), px(220.)),
            Ui::new(),
            view(player.clone(), title, text_subtitles),
        )?;
        player.set_output_window(&window);
        if let Some(source) = source {
            player.open(source)?;
        }
        Ok(())
    })
}

#[cfg(target_os = "ios")]
pub(super) fn run() -> Result<()> {
    let player = VideoPlayer::with_backend(SystemVideoBackend::default())?;
    run_window_with(
        WindowOptions::new("Solor · Video").size(px(840.), px(534.)),
        Ui::new(),
        move |window| {
            player.set_output_window(&window);
            view(player, "Video player".into(), false)
        },
    )
}

#[cfg(any(
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(super) fn run() -> Result<()> {
    let player = VideoPlayer::with_backend(SystemVideoBackend::default())?;
    run_window(
        WindowOptions::new("Solor · Video").size(px(840.), px(534.)),
        Ui::new(),
        view(player, "Video player".into(), false),
    )
}

pub(super) fn publish_controls(cx: &mut Context<'_>, player: VideoPlayer) {
    cx.spawn(move |_| async move {
        #[cfg(target_family = "wasm")]
        let id = "SolorVideo";
        #[cfg(not(target_family = "wasm"))]
        let id = format!("SolorVideo.instance{}", std::process::id());
        #[cfg(not(target_family = "wasm"))]
        let id = id.as_str();
        if let Err(error) = solor_media::system_controls::publish(&player, id, "Solor Video").await
        {
            log::warn!("Could not publish video controls: {error:#}");
        }
        Ok(())
    });
}

pub(super) fn video_surface(
    player: &VideoPlayer,
    text_subtitles: bool,
    cx: &mut Context<'_>,
) -> Div {
    let surface = video_container(player.clone());
    if !text_subtitles {
        return surface;
    }
    let caption = cx.signal(SharedString::default());
    let visible = cx.signal(false);
    let mut previous: Option<std::sync::Arc<str>> = None;
    player.observe(cx, move |snapshot, cx| {
        let current = snapshot.subtitle().map(|cue| &cue.text);
        if current != previous.as_ref() {
            cx.set(caption, current.map_or("", |s| s.as_ref()).into())?;
            cx.set(visible, current.is_some())?;
            previous = current.cloned();
        }
        Ok(())
    });
    surface.child_when(visible, move || {
        div()
            .absolute()
            .left(px(12.))
            .right(px(12.))
            .bottom(px(22.))
            .items_center()
            .child(
                div()
                    .rounded_md()
                    .bg(solor::rgba(0x101715df))
                    .px(px(10.))
                    .py(px(4.))
                    .child(
                        text(caption)
                            .text_size(px(18.))
                            .text_center()
                            .text_color(PAPER),
                    ),
            )
    })
}

fn view(
    player: VideoPlayer,
    initial_title: SharedString,
    text_subtitles: bool,
) -> impl solor::Render {
    component(move |cx| {
        publish_controls(cx, player.clone());
        let title = cx.signal(initial_title);
        let status = cx.signal(SharedString::from("Choose a file"));
        let playing = cx.signal(false);
        let paused = cx.signal(true);
        let vacant = cx.signal(true);
        let failed = cx.signal(false);
        let elapsed = cx.signal(SharedString::from("0:00"));
        let total = cx.signal(SharedString::from("–:––"));
        let progress = cx.signal(0_f32);
        let drag = cx.signal(None);
        let seek_range = cx.signal(None);
        let mut last_range = None;
        let volume_label = cx.signal(SharedString::from("100%"));
        let mut last_output = None;
        let mut times = None;
        player.observe(cx, move |s, cx| {
            let output = (s.muted, (s.volume * 100.).round() as u8);
            if last_output != Some(output) {
                let label = if output.0 {
                    "Muted".into()
                } else {
                    format!("{}%", output.1).into()
                };
                cx.set(volume_label, label)?;
                last_output = Some(output);
            }
            let error = matches!(s.state, PlaybackState::Failed(_));
            let range = s
                .source_id
                .zip(s.duration)
                .filter(|_| !error && s.seekable == Some(true));
            if range != last_range {
                cx.set(seek_range, range)?;
                cx.set(drag, None)?;
                last_range = range;
            }
            cx.set(failed, error)?;
            cx.set(vacant, s.frame.is_none() && !error)?;
            let running = s.play_requested;
            cx.set(playing, running)?;
            cx.set(paused, !running)?;
            let label = match &s.state {
                PlaybackState::Idle => "Choose a file",
                PlaybackState::Loading => "Opening…",
                PlaybackState::Playing => "Playing",
                PlaybackState::Paused => "Paused",
                PlaybackState::Ended => "Finished",
                PlaybackState::Stopped => "Stopped",
                PlaybackState::Failed(message) => message,
            };
            let label = match s.buffering_percent {
                Some(percent) if running || s.state == PlaybackState::Loading => {
                    format!("Buffering {percent}%").into()
                }
                _ => label.into(),
            };
            cx.set(status, label)?;
            let pos = if s.state == PlaybackState::Ended {
                s.duration.or(s.timestamp)
            } else {
                s.timestamp
            }
            .unwrap_or_default();
            let stamp = (pos.as_secs(), s.duration.map(|d| d.as_secs()));
            if times != Some(stamp) {
                cx.set(elapsed, clock(stamp.0))?;
                cx.set(total, stamp.1.map(clock).unwrap_or_else(|| "–:––".into()))?;
                times = Some(stamp);
            }
            let fraction = s
                .duration
                .filter(|t| !t.is_zero())
                .map_or(0., |t| pos.div_duration_f32(t).clamp(0., 1.));
            cx.set(progress, fraction)
        });

        let retry_player = player.clone();
        let retry = move || {
            let player = retry_player.clone();
            component(move |cx| {
                surface(cx, rgb(0x27312e), rgb(0x35433d))
                    .px(px(16.))
                    .h(px(36.))
                    .rounded_full()
                    .child(text("Retry").whitespace_nowrap())
                    .on_click(move |cx| {
                        if let Err(error) = player.reload() {
                            cx.set(status, error.to_string().into())?;
                        }
                        Ok(())
                    })
            })
        };
        let transport = player.clone();
        let toggle = surface(cx, ACCENT, rgb(0xcdfcde))
            .rounded_full()
            .size(px(44.))
            .text_color(INK)
            .label("Play / pause")
            .child_when(paused, || svg(PLAY).size(px(19.)))
            .child_when(playing, || svg(PAUSE).size(px(19.)))
            .on_click(move |cx| {
                let snapshot = transport.playback();
                if (snapshot.frame.is_some() || snapshot.seekable.is_some())
                    && !matches!(snapshot.state, PlaybackState::Failed(_))
                    && let Err(error) = transport.toggle_playback()
                {
                    cx.set(status, error.to_string().into())?;
                }
                Ok(())
            });
        let mute = player.clone();
        let volume = player.clone();
        let sound = surface(cx, rgb(0x19201d), rgb(0x35433d))
            .w(px(72.))
            .h(px(26.))
            .rounded_full()
            .flex_row()
            .gap(px(5.))
            .label("Click to mute or unmute · Scroll to adjust volume")
            .child(svg(SPEAKER).size(px(15.)))
            .child(text(volume_label).whitespace_nowrap().text_size(px(12.)))
            .on_click(move |_| mute.set_muted(!mute.playback().muted))
            .on_scroll(move |event, _| {
                let delta = event.delta.y.get();
                if delta != 0. {
                    let gain = (volume.playback().volume - delta / 400.).clamp(0., 1.);
                    volume.set_volume(gain)?;
                }
                Ok(())
            });
        #[cfg(not(target_os = "android"))]
        let advance = player.clone();
        #[cfg(not(target_os = "android"))]
        let next_frame = Some(
            surface(cx, rgb(0x19201d), rgb(0x35433d))
                .size(px(36.))
                .rounded_full()
                .label("Pause and advance one frame")
                .child(svg(NEXT_FRAME).size(px(18.)))
                .on_click(move |cx| {
                    if advance.playback().frame.is_some()
                        && let Err(error) = advance.next_frame()
                    {
                        cx.set(status, error.to_string().into())?;
                    }
                    Ok(())
                }),
        );
        #[cfg(target_os = "android")]
        let next_frame = None::<Div>;
        let skip = player.clone();
        let step = surface(cx, rgb(0x19201d), rgb(0x35433d))
            .w(px(42.))
            .h(px(36.))
            .rounded_full()
            .label("Forward one second")
            .child(
                text("+1 s")
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .whitespace_nowrap(),
            )
            .on_click(move |cx| {
                let snapshot = skip.playback();
                if snapshot.seekable == Some(true)
                    && let (Some(source), Some(time)) = (snapshot.source_id, snapshot.timestamp)
                {
                    let next = time.saturating_add(std::time::Duration::from_secs(1));
                    if let Err(error) = skip.seek_if_current(
                        source,
                        snapshot.duration.map_or(next, |end| end.min(next)),
                        SeekMode::Accurate,
                    ) {
                        cx.set(status, error.to_string().into())?;
                    }
                }
                Ok(())
            });
        let choose = player.clone();
        let open = surface(cx, rgb(0x27312e), rgb(0x35433d))
            .flex_row()
            .gap(px(8.))
            .rounded_full()
            .w(px(88.))
            .h(px(36.))
            .border(px(1.))
            .border_color(rgb(0x414d47))
            .child(svg(FOLDER).size(px(17.)))
            .child(text("Open").whitespace_nowrap().text_size(px(13.)))
            .label("Open a video file")
            .on_click(move |cx| {
                let player = choose.clone();
                cx.spawn(move |cx| async move {
                    match pick_file(FilePickerOptions::default().title("Open video")).await {
                        Ok(Some(file)) => {
                            let source = MediaSource::from(file);
                            let name = SharedString::from(source.display_name().as_ref());
                            match player.open(source) {
                                Ok(()) => cx.set(title, name)?,
                                Err(e) => cx.set(status, e.to_string().into())?,
                            }
                        }
                        Ok(None) => {}
                        Err(e) => cx.set(status, e.to_string().into())?,
                    }
                    Ok(())
                });
                Ok(())
            });

        div()
            .w_full()
            .h_full()
            .bg(rgb(0x0c100f))
            .text_color(PAPER)
            .child(
                video_surface(&player, text_subtitles, cx)
                    .min_h(px(0.))
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child_when(vacant, || svg(FILM).size(px(52.)).text_color(rgb(0x47534c)))
                    .child_when(failed, retry),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .px(px(18.))
                    .pt(px(6.))
                    .pb(px(14.))
                    .gap(px(4.))
                    .bg(rgb(0x19201d))
                    .border_t(px(1.))
                    .border_color(rgb(0x323c36))
                    .child(
                        div()
                            .w_full()
                            .flex_row()
                            .gap(px(12.))
                            .items_center()
                            .child(time_label(elapsed))
                            .child(
                                timeline::rail(drag, seek_range, player, progress, status).flex_1(),
                            )
                            .child(time_label(total))
                            .child(sound),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex_none()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(toggle)
                                    .children(next_frame),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(2.))
                                    .child(
                                        text(title)
                                            .truncate()
                                            .text_size(px(16.))
                                            .line_height(px(21.)),
                                    )
                                    .child(
                                        text(status)
                                            .truncate()
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .text_color(MUTED),
                                    ),
                            )
                            .child(step)
                            .child(open),
                    ),
            )
    })
}

fn clock(s: u64) -> SharedString {
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
    .into()
}

fn time_label(value: solor::Signal<SharedString>) -> impl IntoElement {
    text(value)
        .text_size(px(12.))
        .line_height(px(16.))
        .font_family("monospace")
        .whitespace_nowrap()
        .flex_none()
        .text_color(MUTED)
}
