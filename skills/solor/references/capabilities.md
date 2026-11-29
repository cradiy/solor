# Crates and features

## Pin the framework in an external application

For a new integration, run the following read-only query yourself when preparing the dependency change:

```sh
git ls-remote --symref https://github.com/cradiy/solor.git HEAD
```

The `ref:` line identifies the default branch. Take the full 40-hex SHA on the line ending in `HEAD` and substitute it for **every** `<SOLOR_REV>` below before writing the application's Cargo.toml. The source links in this guide identify the implementation the examples were checked against; query the remote for the installation pin.

```toml
[dependencies]
anyhow = "1"
solor = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>" }
solor-platform = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>" }
```

When extending an existing app, read its current Solor pin and reuse it for each added crate. If its manifest still tracks a branch, use the revision already resolved in its Cargo.lock to pin the current build. For a requested upgrade, query the remote again, change all Solor revisions together, refresh the application lockfile, and check the application with its selected features.

Put the window example from [the skill entry point](../SKILL.md) in `src/main.rs` and run `cargo run` in the application. Cargo package names use hyphens; Rust imports use underscores, as in `use solor_platform::WindowOptions`. A direct `solor` dependency enables PNG and JPEG by default. [Package settings](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/Cargo.toml) · [Core features](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/Cargo.toml)

## Which crate owns the work?

| Crate | When to depend on it |
| --- | --- |
| [solor](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/lib.rs) | Application UI, state, text, layout, interaction, drawing declarations, images and virtual lists. |
| [solor-platform](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/src/lib.rs) | Application entry point, native windows, renderer selection, system file pickers and the application event loop. |
| [solor-linux](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-linux/src/lib.rs) | Direct Wayland host or protocol integration. For ordinary panels and popups, first look at the Linux APIs re-exported by `solor-platform`. |
| [solor-macos](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-macos/src/lib.rs) | Direct macOS host integration. A normal macOS window goes through the same `solor-platform` entry point as Linux. |
| [solor-render-cpu](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-render-cpu/src/lib.rs) | Render frames into pixels in a custom host, tests, or an offscreen exporter. The native platform already selects a renderer for ordinary windows. |
| [solor-render-gpu](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-render-gpu/src/lib.rs) | Integrate Solor frames with an application-owned wgpu device, queue and render target. |
| [solor-shader](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-shader/src/lib.rs) | Direct shader program validation and execution tooling. Applications applying an effect use the `solor` shader API. |
| [solor-media](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-media/src/lib.rs) | Audio/video players, playback state, a video element, artwork and system media controls. Select the features needed by the app. |
| [solor-media-backend](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-media-backend/src/lib.rs) | Construct the system audio or video backend and give it to the matching player. |
| [solor-media-core](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-media-core/src/lib.rs) | Implement a playback backend, session or media control contract independently of the GUI. The application-facing media crate re-exports the common types. |
| [solor-gallery](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/Cargo.toml) | Browse runnable examples of the frameworks above. Its feature bundles describe the gallery executable; select library features individually in an application. |

## Capability recipes

| Capability | Dependencies, entry point and constraints | Implementation or example |
| --- | --- | --- |
| Native windows | `solor` + `solor-platform`. Use `run_window` for one window, or `run` with `app.open_window_with` for windows that open other windows and need their own handles. Use one event loop. Native host selection currently implements Linux Wayland and macOS. | [Multi-window example](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/examples/multiple_windows.rs) · [System selection](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/src/lib.rs) |
| Desktop shell | On Linux, use layer-shell for panels and anchored XDG popups for native menus. Bind the popup to its parent and use the input event when a grab is needed. Available roles depend on compositor protocols. | [Layer panel with menu](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/examples/layer_panel.rs) |
| File pickers | Await `solor_platform::pick_path` or `pick_paths` with `FilePickerOptions`. Cancellation yields `None` or an empty collection. | [Public picker API](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/src/lib.rs) · [Gallery file interaction](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/src/files.rs) |
| Layout, styling and text | Use `solor::Styled`, typed lengths, `Fonts` and `FontFamily`. Register a font once with `Fonts::add_font` and pass the collection to `Ui::with_fonts`. Default UI font discovery uses the system. | [Font setup](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/text/fonts.rs) · [Style declarations](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/tests/style_declarations.rs) |
| SVG and asset packs | Use `svg(name)` for a registered asset, a path value for a file, or `SvgAsset` for bytes. Implement `AssetSource` for a reusable pack. SVGs use foreground ink by default; `.preserve_colors()` draws the original colors. | [SVG example](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/examples/svg/main.rs) · [Asset contracts](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/assets.rs) |
| Raster images and image backgrounds | The `solor` crate defaults to PNG/JPEG. Select `webp`, `gif`, `bmp`, `ico`, `tiff` or `image-full` as needed. Pass a path or `ImageFile` for a local file, a name for an asset, or `ImageAsset` for decoded/byte input. Use `ObjectFit::Contain` to show the whole image and `Cover` to fill the box with cropping. | [Image and background example](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/examples/image/main.rs) · [Animated images](https://github.com/cradiy/solor/tree/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/examples/animated_images) |
| HTTP images | Enable `solor/network` and the required codec. Pass a parsed `solor::Url` to `image`; a string is an asset name. This path uses ureq with Rustls. | [Image source types](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/element/image.rs) · [Network image tests](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/tests/network_images.rs) |
| Transitions, paint and WGSL | Transitions and custom paint belong to `solor`. Enable `solor-platform/shader` for the native CPU shader path. CPU execution supports a subset of WGSL. For GPU windows enable `solor-platform/gpu` and select `Renderer::Gpu` via `with_renderer` or the window options. | [Transition examples](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/src/transitions.rs) · [CPU shader](https://github.com/cradiy/solor/tree/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/examples/cpu_shader) · [GPU fills](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/examples/gpu_fills.rs) |
| Audio | Enable `audio` on **both** `solor-media` and `solor-media-backend`. Construct `AudioPlayer::new(SystemAudioBackend)`. The native backend uses Symphonia for decoding and Rodio for output. Linux native audio builds need the audio system libraries used by Rodio/CPAL (ALSA). | [Backend dependencies](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-media-backend/Cargo.toml) · [Gallery audio controls](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/src/audio.rs) |
| Video | Enable `video` on **both** media crates. Use `VideoPlayer`, `SystemVideoBackend::default()` and `video_container`. The provided Linux backend uses GStreamer 1.24+; building requires its development libraries and playback needs installed plugins for the file's streams. | [Linux backend](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-media-backend/src/video.rs) · [Container and borderless player](https://github.com/cradiy/solor/tree/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/examples/video) |
| Network media and desktop controls | Add `solor-media-backend/network` to the selected audio/video backend for HTTP(S). Use `MediaRequest` for application headers. Enable `solor-media/system-controls` and spawn a foreground task that awaits `system_controls::publish(&player, id, name)` for Linux MPRIS over D-Bus. Own the task at the playback lifetime so closing a transient control does not stop publication. | [Media requests](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-media-core/src/source.rs) · [Publishing controls](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/examples/video/player.rs) |
| Web canvas | The gallery demonstrates a wasm host with `wasm-bindgen`, `web-sys` and the CPU renderer. It provides the viewport and transfers pixels to the canvas. Check its event handling against the browser interactions the app needs. | [Web host](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/examples/web_canvas/lib.rs) · [Target-specific dependencies](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/Cargo.toml) |

For example, reuse the application's resolved `<SOLOR_REV>` in these additional entries under `[dependencies]` to play local audio and HTTP streams:

```toml
solor-media = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["audio"] }
solor-media-backend = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["audio", "network"] }
```

For an unexpected dependency in your application, run `cargo tree -e features -i <crate>` with the same features used for the application build. For instance, an audio-only application can select the two audio features above without installing GStreamer for video.
