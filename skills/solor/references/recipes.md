# Application recipes

## Open a file from a button

Use `solor-platform` for the picker and a `Signal<SharedString>` for the label. Create the signal in the component that owns the displayed selection. The event starts a foreground task; the dialog result is handled after the await. Cancelling preserves the previous selection.

```rust
use solor::{Render, SharedString, component, div, text};
use solor_platform::{FilePickerOptions, pick_path};

fn document_picker() -> impl Render {
    component(|cx| {
        let name = cx.signal(SharedString::from("Choose a document"));
        div().child(text(name)).on_click(move |cx| {
            cx.spawn(async move |cx| {
                let options = FilePickerOptions::files()
                    .title("Open document")
                    .filter("Text", ["txt", "md"]);
                if let Some(path) = pick_path(options).await? {
                    cx.set(name, path.display().to_string().into())?;
                }
                Ok(())
            });
            Ok(())
        })
    })
}
```

If the application needs the actual file later, keep its `PathBuf` in the document model; display text is only a label. To load large file contents on native targets, move the owned path into `cx.spawn_blocking` inside the task. [Picker API](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/src/lib.rs) · [Filters and options](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/platform/file_picker.rs) · [Foreground and blocking tasks](state.md)

## Choose an image source

For a filename supplied by a picker, pass an absolute `PathBuf`. For icons shipped by another library, accept names and compose its `AssetSource` with your application's pack using `with_assets((app_pack, library_pack))`; the first pack to return a value wins. A pack returns `Ok(None)` for names it does not own. For a remote cover, enable `network` and the source format (e.g. `webp`) on the application's `solor` dependency. The URL itself carries the source kind.

```rust
use solor::{IntoElement, Styled, Url, image, px, style::ObjectFit};

fn album_cover(url: Url) -> impl IntoElement {
    image(url).size(px(96.0)).object_fit(ObjectFit::Contain)
}
```

Parse a user's URL at the input boundary with `Url::parse(...)?`. Let the image element load it. For huge images requiring tiling, implement the `ImageRenderer` interface behind `CustomImage` and render the requested region. For symbol icons with a theme color use `svg(name).text_color(ink)`; for illustrations use `svg(name).preserve_colors()`. [Bitmap element](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/element/image.rs) · [Custom image tests](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-render-cpu/tests/custom_image.rs) · [Asset packs](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/assets.rs) · [SVG example](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/examples/svg/main.rs)

## Open a video with application-owned controls

Enable the `video` feature on both `solor-media` and `solor-media-backend`. Create the player once for the screen or application that owns playback. A cloned player refers to the same session. On Linux, opening a file prepares its first frame paused; the user can start it with the Play control.

```rust
use solor::{Render, Styled, component, div};
use solor_media::{VideoPlayer, video_container};
use solor_media_backend::SystemVideoBackend;
use std::path::PathBuf;

fn video_screen(path: PathBuf) -> anyhow::Result<impl Render> {
    let player = VideoPlayer::new(SystemVideoBackend::default())?;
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

Give the screen a bounded height so the flexible video surface has space. Open the next source on the same player to keep controls attached. For status labels or custom subtitles, call `player.observe(cx, ...)` and update the signals that those controls display. For authenticated media, enable the backend's `network` feature and pass a `MediaRequest` with headers to `open`. For audio-only playback use `AudioPlayer` and `SystemAudioBackend`. [Player lifecycle](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-media/src/video.rs) · [Video container and overlays](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-media/src/video/view.rs) · [Player controls and subtitles](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/examples/video/player.rs) · [Audio UI](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/src/audio.rs)
