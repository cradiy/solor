# Crates and features

## Choose the dependency source

In an existing app, keep the dependency source already in use and match it when adding another Solor crate. In a workspace, reuse its shared dependency declarations. For a local checkout, use path dependencies to the crates in that checkout.

For a new external app using upstream Git, resolve the default branch before writing the manifest:

```sh
git ls-remote --symref https://github.com/cradiy/solor.git HEAD
```

The `ref:` line identifies the default branch. Take the full 40-hex SHA on the line ending in `HEAD` and substitute it for **every** `<SOLOR_REV>` below before writing the application's Cargo.toml. The source links point to the upstream tree for navigation. Verify signatures against the dependency selected by the application.

```toml
[dependencies]
anyhow = "1"
solor = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>" }
solor-platform = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>" }
```

For an upgrade, change the Solor crates together, refresh the application lockfile, and check the selected features and targets.

Put the window example from [the skill entry point](../SKILL.md) in `src/main.rs` and use the [run command for the target](platforms.md#run-and-package-a-cargo-target). Cargo package names use hyphens; Rust imports use underscores, as in `use solor_platform::WindowOptions`. A direct `solor` dependency enables PNG and JPEG by default. [Package settings](https://github.com/cradiy/solor/blob/main/Cargo.toml) · [Core features](https://github.com/cradiy/solor/blob/main/crates/solor/Cargo.toml)

## Which crate owns the work?

| Crate | When to depend on it |
| --- | --- |
| [solor](https://github.com/cradiy/solor/blob/main/crates/solor/src/lib.rs) | Application UI, state, text, layout, interaction, drawing declarations, images and virtual lists. |
| [solor-widgets](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/lib.rs) | Unstyled-by-default UI widgets, typed `WidgetTheme` trait, `WidgetThemeRuntime` (`provide_widget_theme`), per-instance `Styled` / `.style_with` / `.decorate` customization, overlays, navigation, inputs, calendars and safe-area inset propagation. |
| [solor-neutral](https://github.com/cradiy/solor/blob/main/crates/solor-neutral/src/lib.rs) | Clean neutral light/dark `WidgetTheme` (`NeutralTheme::light()`, `NeutralTheme::dark()`) for desktop and cross-platform apps. |
| [solor-material3](https://github.com/cradiy/solor/blob/main/crates/solor-material3/src/lib.rs) | Material 3 Expressive `WidgetTheme` (`Material3Theme`), HCT dynamic color roles (`M3ColorRoles`, `resolve_color_roles`), shape/elevation/motion/type tokens, typed variant extensions and Material-exclusive widgets (`LoadingIndicator`, `FabMenu`). |
| [solor-liquid-glass](https://github.com/cradiy/solor/blob/main/crates/solor-liquid-glass/src/lib.rs) | Cross-platform Liquid Glass `WidgetTheme` (`LiquidGlassTheme`, `light_palette`, `dark_palette`) built on `solor-effects::LiquidGlass` and `solor-widgets::SurfaceBackdrop` with GPU multi-pass WGSL and CPU parity across desktop, Android and Web. |
| [solor-platform](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/lib.rs) | Shared application entry point, window or canvas host selection, and platform services. |
| [solor-io](https://github.com/cradiy/solor/blob/main/crates/solor-io/src/lib.rs) | File and directory handles, asynchronous I/O and provider-backed storage. Add it directly when an application names these types or I/O options. |
| [cargo-solor](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/lib.rs) | Development launcher and packaging tool. Its `solor` and `cargo-solor` executables operate on Cargo targets. |
| [solor-linux](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/lib.rs) | Direct Wayland host or protocol integration. For ordinary panels and popups, first look at the Linux APIs re-exported by `solor-platform`. |
| [solor-macos](https://github.com/cradiy/solor/blob/main/crates/solor-macos/src/lib.rs) | Direct macOS host integration. A normal macOS window goes through the same `solor-platform` entry point as Linux. |
| [solor-render-cpu](https://github.com/cradiy/solor/blob/main/crates/solor-render-cpu/src/lib.rs) | Render frames into pixels in a custom host, tests, or an offscreen exporter. The native platform already selects a renderer for ordinary windows. |
| [solor-render-gpu](https://github.com/cradiy/solor/blob/main/crates/solor-render-gpu/src/lib.rs) | Integrate Solor frames with an application-owned wgpu device, queue and render target. |
| [solor-effects](https://github.com/cradiy/solor/blob/main/crates/solor-effects/src/lib.rs) | Apply a CPU or GPU contour glow to a subtree with `ContourGlow::apply`, or use `into_shader` to compose its passes. Use `LiquidGlass` (`regular()`, `clear()`, `tinted(...)`, `.pill()`, `.lens()`, `GlassLight`, `GlassSpring`, `.apply(...)`, `.paint(...)`, `.into_shader()`, `LiquidGlass::cpu_filter()`) for cross-platform optical backdrop refraction, frost, dispersion and specular rim lighting on GPU and CPU. Use `ImageDrift` for a CPU or GPU image field driven by an image and elapsed time. Use `TimedText` for locally shaped karaoke lines on CPU or GPU, driven by a playback position signal. Use `CircularReveal`, `WaveReveal`, `PortalZoom`, `BlindsWipe`, `DirectionalWipe`, `CrossFade` and `TransitionPreset` for synchronized GPU WGSL + CPU-parity `SnapshotTransition` animations. |
| [solor-shader](https://github.com/cradiy/solor/blob/main/crates/solor-shader/src/lib.rs) | Direct shader program validation and execution tooling. Applications applying an effect use the `solor` shader API. |
| [solor-media](https://github.com/cradiy/solor/blob/main/crates/solor-media/src/lib.rs) | Audio/video players, playback state, a video element, shared playback contracts and system media controls. Select the features needed by the app. |
| [solor-media-backend](https://github.com/cradiy/solor/blob/main/crates/solor-media-backend/src/lib.rs) | Platform implementations for audio and video playback. |
| [solor-media-core](https://github.com/cradiy/solor/blob/main/crates/solor-media-core/src/lib.rs) | Implement a playback backend, session or media control contract independently of the GUI. The application-facing media crate re-exports the common types. |
| [solor-gallery](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/Cargo.toml) | Browse runnable examples of the frameworks above. Its feature bundles describe the gallery executable; select library features individually in an application. |

## UI and media features

| Capability | Dependencies, entry point and constraints | Implementation or example |
| --- | --- | --- |
| Layout, styling and text | Use `solor::Styled`, typed lengths, `Fonts` and `FontFamily`. Use host fonts when the chosen family is available. For embedded bytes, register once and pass the collection to `Ui::with_fonts`. Use `solor_platform::register_font` when the embedded family also needs to be available to the Web host. | [Font setup](https://github.com/cradiy/solor/blob/main/crates/solor/src/text/fonts.rs) · [Style declarations](https://github.com/cradiy/solor/blob/main/crates/solor/tests/style_declarations.rs) |
| Read-only text selection | Use `text(...).selectable(true)`, `.selection_handle(&handle)`, `.on_range_click(ranges, cb)` and `div().selection_scope(true)` in `solor`, or `TextView` and `SelectionArea` in `solor-widgets`. Supports single- and cross-node drag, word/line selection, `Ctrl/Cmd+A/C` copy, Android touch long-press handles and Copy/Select All menu without opening the soft keyboard, and Web synchronous DOM `copy` events. | [Selection core](https://github.com/cradiy/solor/blob/main/crates/solor/src/text/selection.rs) · [TextView widget](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/components/text_view.rs) · [Notebook preview](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/notes.rs) |
| SVG and asset packs | Use `svg(name)` for a registered asset, a path value for a file, or `SvgAsset` for bytes. Implement `AssetSource` for a reusable pack. SVGs use foreground ink by default; `.preserve_colors()` draws the original colors. | [SVG example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/svg/main.rs) · [Asset contracts](https://github.com/cradiy/solor/blob/main/crates/solor/src/assets.rs) |
| Raster images and image backgrounds | The `solor` crate defaults to PNG/JPEG. Select `webp`, `gif`, `bmp`, `ico`, `tiff` or `image-full` as needed. Pass a path or `ImageFile` for a local file, a name for an asset, or `ImageAsset` for decoded/byte input. Use `ObjectFit::Contain` to show the whole image and `Cover` to fill the box with cropping. | [Image and background example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/image/main.rs) · [Animated images](https://github.com/cradiy/solor/tree/main/crates/solor-gallery/examples/animated_images) |
| HTTP images | Enable `solor/network` and the required codec. Pass a parsed `solor::Url` to `image`; a string is an asset name. Native requests use ureq with Rustls. On Web, browser fetch applies the server's CORS policy for cross-origin requests. | [Image source types](https://github.com/cradiy/solor/blob/main/crates/solor/src/element/image.rs) · [Network image tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/network_images.rs) |
| Transitions, paint and WGSL | Style transitions, subtree `SnapshotTransition` / `snapshot_transition` and custom paint belong to `solor`. Enable `solor-platform/shader` for the native CPU shader path. CPU execution supports a subset of WGSL. For GPU windows enable `solor-platform/gpu` and select `Renderer::Gpu` via `with_renderer` or the window options. | [Snapshot transition](https://github.com/cradiy/solor/blob/main/crates/solor/src/snapshot_transition.rs) · [Transition examples](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/transitions.rs) · [CPU shader](https://github.com/cradiy/solor/tree/main/crates/solor-platform/examples/cpu_shader) · [GPU fills](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/gpu_fills.rs) |
| Audio | Enable `audio` on `solor-media` and `solor-media-backend`. Construct the player with `AudioPlayer::with_backend(SystemAudioBackend)`. Use `player.supports_url_sources()` to decide whether to show HTTP(S) playback controls. Android and Web use their native media hosts. Desktop uses Symphonia for decoding and Rodio for output. Linux builds need ALSA development libraries. | [Gallery audio controls](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/audio.rs) |
| Video | Enable `video` on `solor-media` and `solor-media-backend`. Use `VideoPlayer::with_backend(SystemVideoBackend::default())`. Use `video_container` to display it. System video is available on Linux (GStreamer 1.24+), macOS (AVFoundation), Android and Web. Linux builds need GStreamer 1.24+ development libraries and playback needs plugins for the source streams. | [Video recipe](recipes.md#open-a-video-with-application-owned-controls) |
| Network media and desktop controls | Enable `solor-media-backend/network` for HTTP(S) with desktop audio or Linux video. Use `MediaRequest` for application headers. Enable `solor-media/system-controls` and spawn a foreground task that awaits `solor_media::system_controls::publish(&player, id, name)` for Linux MPRIS over D-Bus. Own the task at the playback lifetime so closing a transient control does not stop publication. | [Media requests](https://github.com/cradiy/solor/blob/main/crates/solor-media-core/src/source.rs) · [Publishing controls](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/video/player.rs) |

For example, reuse the application's resolved `<SOLOR_REV>` in these additional entries under `[dependencies]` to play local audio and HTTP streams:

```toml
solor-media = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["audio"] }
solor-media-backend = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["audio", "network"] }
```

For an unexpected dependency in your application, run `cargo tree -e features -i <crate>` with the same features used for the application build. For instance, an audio-only application can select `audio` on both crates without installing GStreamer for video.
