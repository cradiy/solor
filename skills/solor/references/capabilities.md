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

Put the window example from [the skill entry point](../SKILL.md) in `src/main.rs` and run `cargo run` in the application. Cargo package names use hyphens; Rust imports use underscores, as in `use solor_platform::WindowOptions`. A direct `solor` dependency enables PNG and JPEG by default. [Package settings](https://github.com/cradiy/solor/blob/main/Cargo.toml) · [Core features](https://github.com/cradiy/solor/blob/main/crates/solor/Cargo.toml)

## Which crate owns the work?

| Crate | When to depend on it |
| --- | --- |
| [solor](https://github.com/cradiy/solor/blob/main/crates/solor/src/lib.rs) | Application UI, state, text, layout, interaction, drawing declarations, images and virtual lists. |
| [solor-platform](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/lib.rs) | Application entry point, native windows, renderer selection, system file pickers and the application event loop. |
| [solor-linux](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/lib.rs) | Direct Wayland host or protocol integration. For ordinary panels and popups, first look at the Linux APIs re-exported by `solor-platform`. |
| [solor-macos](https://github.com/cradiy/solor/blob/main/crates/solor-macos/src/lib.rs) | Direct macOS host integration. A normal macOS window goes through the same `solor-platform` entry point as Linux. |
| [solor-render-cpu](https://github.com/cradiy/solor/blob/main/crates/solor-render-cpu/src/lib.rs) | Render frames into pixels in a custom host, tests, or an offscreen exporter. The native platform already selects a renderer for ordinary windows. |
| [solor-render-gpu](https://github.com/cradiy/solor/blob/main/crates/solor-render-gpu/src/lib.rs) | Integrate Solor frames with an application-owned wgpu device, queue and render target. |
| [solor-shader](https://github.com/cradiy/solor/blob/main/crates/solor-shader/src/lib.rs) | Direct shader program validation and execution tooling. Applications applying an effect use the `solor` shader API. |
| [solor-media](https://github.com/cradiy/solor/blob/main/crates/solor-media/src/lib.rs) | Audio/video players, playback state, a video element, shared playback contracts and system media controls. Select the features needed by the app. |
| [solor-media-backend](https://github.com/cradiy/solor/blob/main/crates/solor-media-backend/src/lib.rs) | Platform implementations for audio and video playback. |
| [solor-media-core](https://github.com/cradiy/solor/blob/main/crates/solor-media-core/src/lib.rs) | Implement a playback backend, session or media control contract independently of the GUI. The application-facing media crate re-exports the common types. |
| [solor-gallery](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/Cargo.toml) | Browse runnable examples of the frameworks above. Its feature bundles describe the gallery executable; select library features individually in an application. |

## Capability recipes

| Capability | Dependencies, entry point and constraints | Implementation or example |
| --- | --- | --- |
| App visibility | Use `solor_platform::app_lifecycle()` for the initial phase and `observe_app_lifecycle` for later transitions. Android follows Activity visibility and Web follows document visibility. Keep the subscription or bind it to the current component with `.bind_to(cx)`. | [Shared platform API](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/lib.rs) |
| Reduced motion | Use `WindowHandle::prefers_reduced_motion()` and `observe_reduced_motion`. Android follows system animation settings, macOS follows Accessibility, Web follows the browser media query, and Linux uses the Settings Portal when it reports this preference. | [Window API](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform.rs) |
| Color scheme | Read `WindowHandle::color_scheme()` and keep or bind an `observe_color_scheme` subscription for subsequent changes. Apply the application's own light or dark palette. Use the application's default when the host reports `None`, including while the Linux Settings Portal loads. | [Window API](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform.rs) |
| Native windows | `solor` + `solor-platform`. Use `run_window` for one window, or `run` with `app.open_window_with` for windows that open other windows and need their own handles. Use one event loop. Native host selection currently implements Linux Wayland and macOS. | [Multi-window example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/multiple_windows.rs) · [System selection](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/lib.rs) |
| Desktop shell | On Linux, use layer-shell for panels and anchored XDG popups for native menus. Bind the popup to its parent and use the input event when a grab is needed. Available roles depend on compositor protocols. | [Layer panel with menu](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/layer_panel.rs) |
| File pickers | Await `solor_platform::pick_file` or `pick_files` with `FilePickerOptions` to get file handles. Use `pick_directory` with `PickerOptions` to get a directory handle. Cancellation yields `None` or an empty collection. On Web, start the picker during user activation. | [File picker recipe](recipes.md#open-a-file-from-a-button) |
| Open with the system | Await `solor_platform::open_file_with_system(&file)`. Android requires the `sharing` feature and grants temporary read access. Linux and macOS open the local path with the handler's existing file permissions. | [System file opening](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/sharing.rs) |
| System sharing | Await `solor_platform::share(ShareOptions { title, text, files })`. Android requires the `sharing` feature. On Web, first poll from a user gesture and handle unsupported payloads and cancellation. Browser file selections can be shared without reading their bytes into Rust. | [Share API](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/sharing.rs) |
| Layout, styling and text | Use `solor::Styled`, typed lengths, `Fonts` and `FontFamily`. Register a font once with `Fonts::add_font` and pass the collection to `Ui::with_fonts`. Default UI font discovery uses the system. | [Font setup](https://github.com/cradiy/solor/blob/main/crates/solor/src/text/fonts.rs) · [Style declarations](https://github.com/cradiy/solor/blob/main/crates/solor/tests/style_declarations.rs) |
| SVG and asset packs | Use `svg(name)` for a registered asset, a path value for a file, or `SvgAsset` for bytes. Implement `AssetSource` for a reusable pack. SVGs use foreground ink by default; `.preserve_colors()` draws the original colors. | [SVG example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/svg/main.rs) · [Asset contracts](https://github.com/cradiy/solor/blob/main/crates/solor/src/assets.rs) |
| Raster images and image backgrounds | The `solor` crate defaults to PNG/JPEG. Select `webp`, `gif`, `bmp`, `ico`, `tiff` or `image-full` as needed. Pass a path or `ImageFile` for a local file, a name for an asset, or `ImageAsset` for decoded/byte input. Use `ObjectFit::Contain` to show the whole image and `Cover` to fill the box with cropping. | [Image and background example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/image/main.rs) · [Animated images](https://github.com/cradiy/solor/tree/main/crates/solor-gallery/examples/animated_images) |
| HTTP images | Enable `solor/network` and the required codec. Pass a parsed `solor::Url` to `image`; a string is an asset name. This path uses ureq with Rustls. | [Image source types](https://github.com/cradiy/solor/blob/main/crates/solor/src/element/image.rs) · [Network image tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/network_images.rs) |
| Transitions, paint and WGSL | Transitions and custom paint belong to `solor`. Enable `solor-platform/shader` for the native CPU shader path. CPU execution supports a subset of WGSL. For GPU windows enable `solor-platform/gpu` and select `Renderer::Gpu` via `with_renderer` or the window options. | [Transition examples](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/transitions.rs) · [CPU shader](https://github.com/cradiy/solor/tree/main/crates/solor-platform/examples/cpu_shader) · [GPU fills](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/gpu_fills.rs) |
| Audio | Enable `audio` on `solor-media` and `solor-media-backend`. Construct the player with `AudioPlayer::with_backend(SystemAudioBackend)`. Use `player.supports_url_sources()` to decide whether to show HTTP(S) playback controls. Android and Web use their native media hosts. Desktop uses Symphonia for decoding and Rodio for output. Linux builds need ALSA development libraries. | [Gallery audio controls](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/audio.rs) |
| Video | Enable `video` on `solor-media` and `solor-media-backend`. Use `VideoPlayer::with_backend(SystemVideoBackend::default())`. Use `video_container` to display it. System video is available on Linux, Android and Web. Linux builds need GStreamer 1.24+ development libraries and playback needs plugins for the source streams. | [Video recipe](recipes.md#open-a-video-with-application-owned-controls) |
| Network media and desktop controls | Enable `solor-media-backend/network` for HTTP(S) with desktop audio or Linux video. Use `MediaRequest` for application headers. Enable `solor-media/system-controls` and spawn a foreground task that awaits `solor_media::system_controls::publish(&player, id, name)` for Linux MPRIS over D-Bus. Own the task at the playback lifetime so closing a transient control does not stop publication. | [Media requests](https://github.com/cradiy/solor/blob/main/crates/solor-media-core/src/source.rs) · [Publishing controls](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/video/player.rs) |
| Web canvas | Use the shared `run_window` entry point. Run `solor run web` for development and `solor build web` for distribution. | [Web host](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/web_canvas/main.rs) · [Target-specific dependencies](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/Cargo.toml) |

For example, reuse the application's resolved `<SOLOR_REV>` in these additional entries under `[dependencies]` to play local audio and HTTP streams:

```toml
solor-media = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["audio"] }
solor-media-backend = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["audio", "network"] }
```

For an unexpected dependency in your application, run `cargo tree -e features -i <crate>` with the same features used for the application build. For instance, an audio-only application can select `audio` on both crates without installing GStreamer for video.
