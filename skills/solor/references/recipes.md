# Application recipes

## Open a file from a button

Use `solor-platform` for the picker and a `Signal<SharedString>` for the label. Create the signal in the component that owns the displayed selection. The event starts a foreground task; the dialog result is handled after the await. Cancelling preserves the previous selection.

```rust
use solor::{Render, SharedString, component, div, text};
use solor_platform::{FilePickerOptions, pick_file};

fn document_picker() -> impl Render {
    component(|cx| {
        let name = cx.signal(SharedString::from("Choose a document"));
        div().child(text(name)).on_click(move |cx| {
            cx.spawn(move |cx| async move {
                let options = FilePickerOptions::default()
                    .title("Open document")
                    .filter("Text", ["txt", "md"]);
                if let Some(file) = pick_file(options).await? {
                    cx.set(name, file.name().to_string_lossy().into_owned().into())?;
                }
                Ok(())
            });
            Ok(())
        })
    })
}
```

Retain the `solor_io::FileHandle` in the application model for later access. Use `open_read()` and read chunks for large files. `read_limited(max_bytes)` is useful when the application has an explicit size budget. A provider may expose a file name and reader without a local filesystem path.

## Edit, export or share a file

| Intent | API |
| --- | --- |
| Read several files or browse one directory | Use `pick_files` for a list of file handles or `pick_directory` for an optional `LocationHandle`. Cancelling yields an empty list or `None`, respectively. |
| Save back to the selected file | Use `pick_file_for_edit` and retain the writable handle. Use `pick_directory_for_edit` when the app needs a writable directory. Check provider capabilities before offering an operation. |
| Choose a destination for repeated writes | Use `pick_save_file`. If the provider supports atomic replacement, use `open_write(WriteOptions::atomic_replace())`, write the data and await `close()`. |
| Export a one-off buffer | Await `export_file(name, bytes)`. On desktop and Android, `false` means the dialog was cancelled. On Web, `true` means a download was requested and the browser controls the outcome. |
| Open a file with another installed app | Await `open_file_with_system(&file)`. Desktop needs a local path. Android needs `solor-platform/sharing` and grants temporary read access. |
| Send text or files through the share sheet | Await `share(ShareOptions { title, text, files })` on Android or Web. Android needs `solor-platform/sharing`. Web support varies by browser and payload. |

On Web, first poll a picker, download, external link or share operation from the triggering user gesture before awaiting unrelated work. Handle cancellation and unsupported operations. On Android, incoming shares use `incoming_shares()` with one reader per window and the application's declared `share-mime-types`.

[File pickers](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/file_picker.rs) · [Export and save-as](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/file_export.rs) · [File handle contract](https://github.com/cradiy/solor/blob/main/crates/solor-io/src/file.rs) · [Sharing](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/sharing.rs)

## Choose an image source

When the selected file exposes a native path, pass it as an absolute `PathBuf`. For a provider-backed handle, read the bytes and build an `ImageAsset`. An unavailable or invalid local image leaves the styled box empty. Use explicit decoding in an application that wants its own placeholder or error state. For icons shipped by another library, accept names and compose its `AssetSource` with your application's pack using `with_assets((app_pack, library_pack))`; the first pack to return a value wins. A pack returns `Ok(None)` for names it does not own. For a remote cover, enable `network` and the source format (e.g. `webp`) on the application's `solor` dependency. The URL itself carries the source kind.

```rust
use solor::{IntoElement, Styled, Url, image, px, style::ObjectFit};

fn album_cover(url: Url) -> impl IntoElement {
    image(url).size(px(96.0)).object_fit(ObjectFit::Contain)
}
```

Parse a user's URL at the input boundary with `Url::parse(...)?`. Let the image element load it. For huge images requiring tiling, implement the `ImageRenderer` interface behind `CustomImage` and render the requested region. For symbol icons with a theme color use `svg(name).text_color(ink)`; for illustrations use `svg(name).preserve_colors()`. [Bitmap element](https://github.com/cradiy/solor/blob/main/crates/solor/src/element/image.rs) · [Custom image tests](https://github.com/cradiy/solor/blob/main/crates/solor-render-cpu/tests/custom_image.rs) · [Asset packs](https://github.com/cradiy/solor/blob/main/crates/solor/src/assets.rs) · [SVG example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/svg/main.rs)

## Open a video with application-owned controls

Enable `video` on both `solor-media` and `solor-media-backend`. Create the player once for the screen or application that owns playback. A cloned player refers to the same session. On Linux, opening a file prepares its first frame paused; the user can start it with the Play control.

```rust
use solor::{Render, Styled, component, div};
use solor_media::{VideoPlayer, video_container};
use solor_media_backend::SystemVideoBackend;
use std::path::PathBuf;

fn video_screen(path: PathBuf) -> anyhow::Result<impl Render> {
    let player = VideoPlayer::with_backend(SystemVideoBackend::default())?;
    player.open(path)?;
    Ok(component(move |_| {
        let play = player.clone();
        div()
            .flex_col()
            .child(video_container(player.clone()).flex_1())
            .child(
                div()
                    .flex_row()
                    .child(div().child("Play").on_click(move |_| play.play()))
                    .child(div().child("Pause").on_click(move |_| player.pause())),
            )
    }))
}
```

Give the screen a bounded height so the flexible video surface has space. Open the next source on the same player to keep controls attached. For status labels or custom subtitles, call `player.observe(cx, ...)` and update the signals that those controls display. For authenticated media, pass a `MediaRequest` with headers to `open` on a backend that supports them. Enable `solor-media-backend/network` for desktop network media. For audio-only playback enable `audio` on both crates and use `AudioPlayer::with_backend(SystemAudioBackend)`. With an application-supplied backend, enable `audio` or `video` and use the player's `with_backend` constructor. [Player lifecycle](https://github.com/cradiy/solor/blob/main/crates/solor-media/src/video.rs) · [Video container and overlays](https://github.com/cradiy/solor/blob/main/crates/solor-media/src/video/view.rs) · [Player controls and subtitles](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/video/player.rs) · [Audio UI](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/audio.rs)

## Track playback and publish controls

Use `Playback::duration` for the known length and `Playback::seekable` for seek availability. Both can be unknown. `clock_anchor` is a sampled position. Read `MediaControls::timeline` for progress during playback.

When scrubbing, capture the current source at the start of the drag so a delayed release cannot seek a newly opened track.

- Audio uses `let snapshot = player.playback();` followed by `player.seek_if_current(&snapshot, position)?;` on release.
- Video uses `player.playback().source_id`. If it was `Some(id)` at drag start, call `player.seek_if_current(id, position, SeekMode::Accurate)?;` on release.

Use `SystemVideoBackend::with_subtitle_cues()` on Linux, macOS or Windows for application-rendered subtitles. Windows selects the first text track exposed by Media Foundation. Use `player.subtitle_tracks().await?` and `player.select_subtitle_track(Some(&track)).await?` to switch, or pass `None` to hide subtitles.

For desktop integration enable `solor-media/system-controls` with `audio` or `video`. Keep the publication task in the player owner's scope. This Linux audio example takes an existing player and the window to raise.

```rust
use solor::{Context, platform::WindowHandle};
use solor_media::{AudioPlayer, system_controls::MediaSession};

fn publish_controls(cx: &mut Context<'_>, player: AudioPlayer, window: WindowHandle) {
    cx.spawn(move |_| async move {
        MediaSession::new("notes", "Notes")
            .with_desktop_entry("org.example.Notes")
            .with_raise(move || {
                window.activate();
                Ok(())
            })
            .publish_player(&player)
            .await
    });
}
```

Supply the actual desktop file basename for Linux MPRIS. For application-owned transport state, `MediaSession::publish` takes a stream of `Playback` snapshots and a command handler. Keep artwork and command capabilities synchronized with the current source.

For independent thumbnails, import `VideoBackend`, call `open_frame_extractor(&source)` on a supported backend and await `frame_at(position, mode)`. Reuse the extractor for serial requests. Opening can block, so keep that work off the UI thread on native targets. Handle unsupported backends separately from active playback.

[Transport state](https://github.com/cradiy/solor/blob/main/crates/solor-media-core/src/controls.rs) · [MediaSession](https://github.com/cradiy/solor/blob/main/crates/solor-media/src/system_controls.rs) · [Frame extraction](https://github.com/cradiy/solor/blob/main/crates/solor-media-backend/tests/video_extract.rs)
