# Crates and features

## Choose the dependency source

In an existing app, keep the dependency source already in use and match it when adding another Solor crate. In a workspace, reuse its shared dependency declarations. For a local checkout, use path dependencies to the crates in that checkout.

Use `cargo metadata --no-deps --format-version 1` for direct requirements, targets and local feature names. Use `Cargo.lock` or resolved `cargo metadata --locked --format-version 1` for the exact Git commit and crate manifest paths. Add `--offline` when dependencies are cached.

For a new external app using upstream Git, resolve the default branch before writing the manifest.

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

If upstream is unavailable, use a verified existing lock or a user-supplied checkout and disclose the source. Leave placeholders in illustrative text only. For an upgrade, change the Solor crates together, refresh the application lockfile, and check the selected features and targets. Mixing Git revisions or a path and a Git copy of `solor` can produce incompatible `Signal`, `Ui` and trait types. Use `cargo tree -d` and inspect the package sources before changing code.

Put the window example from [the skill entry point](../SKILL.md) in `src/main.rs` and use the [run command for the target](platforms.md#run-and-package-a-cargo-target). Cargo package names use hyphens; Rust imports use underscores, as in `use solor_platform::WindowOptions`. A direct `solor` dependency enables PNG and JPEG by default. [Package settings](https://github.com/cradiy/solor/blob/main/Cargo.toml) · [Core features](https://github.com/cradiy/solor/blob/main/crates/solor/Cargo.toml)

## Which crate owns the work?

| Crate | When to depend on it |
| --- | --- |
| [solor](https://github.com/cradiy/solor/blob/main/crates/solor/src/lib.rs) | Application UI, state, text, layout, interaction, drawing declarations, images and virtual lists. |
| [solor-platform](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/lib.rs) | Window and canvas startup, shared platform services and the optional `tui` facade. See [platforms](platforms.md). |
| [solor-tui](https://github.com/cradiy/solor/blob/main/crates/solor-tui/src/lib.rs) | Direct terminal host, native cell output, Kitty graphics, inline regions and caller-owned event loops. A terminal-only binary can omit `solor-platform`. See [terminal choices](tui.md). |
| [solor-widgets](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/lib.rs) | Controls, charts, overlays and the `WidgetTheme` contract. Choose a [theme or local styles](widgets.md). |
| [solor-icons](https://github.com/cradiy/solor/blob/main/crates/solor-icons/src/lib.rs) | [Use built-in vector icons and terminal glyphs](icons.md), embed local SVGs or select icons from the optional `lucide`, `tabler`, `fluent` and `material-symbols` collections. |
| [solor-neutral](https://github.com/cradiy/solor/blob/main/crates/solor-neutral/src/lib.rs) | Neutral light/dark themes via `NeutralTheme`. |
| [solor-material3](https://github.com/cradiy/solor/blob/main/crates/solor-material3/src/lib.rs) | Material 3 color, shape and motion tokens, `Material3Theme` and its extension traits. |
| [solor-liquid-glass](https://github.com/cradiy/solor/blob/main/crates/solor-liquid-glass/src/lib.rs) | `LiquidGlassTheme` and optical surface styles for widgets. Use `solor-effects` for glass within a scene and [solor-platform for desktop glass](wayland.md#apply-desktop-glass). |
| [solor-inspector](https://github.com/cradiy/solor/blob/main/crates/solor-inspector/src/lib.rs) | Wrap a GUI subtree with `InspectorHost` for [interactive debugging](components.md#choose-the-verification-boundary). |
| [solor-game](https://github.com/cradiy/solor/blob/main/crates/solor-game/src/lib.rs) | Embedded fixed or variable step simulations, input bindings, sprites, collision and tilemaps. Optional `gamepad` support. |
| [solor-3d](https://github.com/cradiy/solor/blob/main/crates/solor-3d/src/lib.rs) | Camera, geometry, animation and optional native GPU mesh rendering. See [games and 3D](games.md). |
| [solor-io](https://github.com/cradiy/solor/blob/main/crates/solor-io/src/lib.rs) | File and directory handles, asynchronous I/O and provider-backed storage. Add it directly when an application names these types or I/O options. |
| [cargo-solor](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/lib.rs) | Development launcher and packaging tool. Its `solor` and `cargo-solor` executables operate on Cargo targets. |
| [solor-linux](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/lib.rs) | Direct Wayland host or protocol integration. For panels, popups and [additional surface protocols](wayland.md#attach-a-wayland-extension), use the Linux APIs re-exported by `solor-platform`. |
| [solor-macos](https://github.com/cradiy/solor/blob/main/crates/solor-macos/src/lib.rs) | Direct macOS host integration. A normal macOS window goes through the same `solor-platform` entry point as Linux. |
| [solor-web](https://github.com/cradiy/solor/blob/main/crates/solor-web/src/lib.rs) | Direct browser host integration. Use `solor-platform` for the shared Web entry point. |
| [solor-android](https://github.com/cradiy/solor/blob/main/crates/solor-android/src/lib.rs) | Direct Android host integration. For [Activity state, JNI and embedded Views](android.md), use `solor_platform::android` behind `#[cfg(target_os = "android")]`. The facade supplies the matching JNI types. |
| [solor-base](https://github.com/cradiy/solor/blob/main/crates/solor-base/src/lib.rs) | Use `solor_base` for `SharedString`, `Rgba`, lengths, logical and device geometry, and `Instant` in libraries that do not need the UI runtime. UI code can use the same types through `solor`, `solor::layout`, `solor::style` and `solor::raster`. |
| [solor-macros](https://github.com/cradiy/solor/blob/main/crates/solor-macros/src/lib.rs) | Macro implementations. Use the `solor_platform::main` and `solor::lazy_page` re-exports in app code. |
| [solor-render-cpu](https://github.com/cradiy/solor/blob/main/crates/solor-render-cpu/src/lib.rs) | Render frames into pixels in a custom host, tests, or an offscreen exporter. The native platform already selects a renderer for ordinary windows. |
| [solor-render-gpu](https://github.com/cradiy/solor/blob/main/crates/solor-render-gpu/src/lib.rs) | Integrate Solor frames with an application-owned wgpu device, queue and render target. |
| [solor-effects](https://github.com/cradiy/solor/blob/main/crates/solor-effects/src/lib.rs) | `ContourGlow`, `LiquidGlass`, `ImageDrift`, `TimedText` and transition presets including [`page_slide`](navigation.md) with GPU and software paths. Plain navigation stacks and property transitions live in `solor`. |
| [solor-shader](https://github.com/cradiy/solor/blob/main/crates/solor-shader/src/lib.rs) | Direct shader program validation and execution tooling. Applications applying an effect use the `solor` shader API. |
| [solor-media](https://github.com/cradiy/solor/blob/main/crates/solor-media/src/lib.rs) | Audio/video players, playback state, a video element, shared playback contracts and system media controls. Select the features needed by the app. |
| [solor-media-backend](https://github.com/cradiy/solor/blob/main/crates/solor-media-backend/src/lib.rs) | Platform implementations for audio and video playback. |
| [solor-media-core](https://github.com/cradiy/solor/blob/main/crates/solor-media-core/src/lib.rs) | Implement a playback backend, session or media control contract independently of the GUI. The application-facing media crate re-exports the common types. |
| [solor-gallery](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/Cargo.toml) | Browse runnable examples of the frameworks above. Its feature bundles describe the gallery executable; select library features individually in an application. |

## UI and media features

| Capability | Dependencies, entry point and constraints | Implementation or example |
| --- | --- | --- |
| System notifications | Enable `solor-platform/notifications` on Linux, Windows, Android or Web. Check permission and capabilities before posting. | [Delivery, replies and worker setup](system-services.md#send-and-update-a-notification) |
| Linux and Windows system tray | Enable `solor-platform/tray`. Install the item on `Application` to keep running without windows. | [Tray ownership and menu actions](system-services.md#keep-an-app-available-from-the-tray) |
| Layout, styling and text | Use `solor::Styled`, typed lengths, `Fonts` and `FontFamily`. Use host fonts when the chosen family is available. For embedded bytes, register once and pass the collection to `Ui::with_fonts`. Use `solor_platform::register_font` when the embedded family also needs to be available to the Web host. | [Font setup](https://github.com/cradiy/solor/blob/main/crates/solor/src/text/fonts.rs) · [Style declarations](https://github.com/cradiy/solor/blob/main/crates/solor/tests/style_declarations.rs) |
| Read-only text selection | Use `text(...).selectable(true)`, `.selection_handle(&handle)`, `.on_range_click(ranges, cb)` and `div().selection_scope(true)` in `solor`, or `TextView` and `SelectionArea` in `solor-widgets`. Supports single- and cross-node drag, word/line selection, `Ctrl/Cmd+A/C` copy, Android touch long-press handles and Copy/Select All menu without opening the soft keyboard, and Web synchronous DOM `copy` events. | [Selection core](https://github.com/cradiy/solor/blob/main/crates/solor/src/text/selection.rs) · [TextView widget](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/components/text_view.rs) · [Notebook preview](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/notes.rs) |
| SVG and asset packs | Pass an `EmbeddedSvg` directly to `svg`, a string for a registered asset, a path value for a file, or a parsed `SvgAsset`. Use [`icon_set!`](icons.md) for a fixed list of embedded icons and `AssetSource` for custom lookup. SVGs inherit foreground ink by default. | [SVG example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/svg/main.rs) · [Asset contracts](https://github.com/cradiy/solor/blob/main/crates/solor/src/assets.rs) |
| Raster images and image backgrounds | The `solor` crate defaults to PNG/JPEG. Select `webp`, `gif`, `bmp`, `ico`, `tiff` or `image-full` as needed. Pass a path or `ImageFile` for a local file, a name for an asset, or `ImageAsset` for decoded/byte input. Use `ObjectFit::Contain` to show the whole image and `Cover` to fill the box with cropping. | [Image and background example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/image/main.rs) · [Animated images](https://github.com/cradiy/solor/tree/main/crates/solor-gallery/examples/animated_images) |
| HTTP images | Enable `solor/network` and the required codec. Pass a parsed `solor::Url` to `image`; a string is an asset name. Native requests use ureq with Rustls. On Web, browser fetch applies the server's CORS policy for cross-origin requests. | [Image source types](https://github.com/cradiy/solor/blob/main/crates/solor/src/element/image.rs) · [Network image tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/network_images.rs) |
| Transitions, paint and WGSL | Style transitions, subtree `SnapshotTransition` / `snapshot_transition` and custom paint belong to `solor`. Enable `solor-platform/shader` for the native CPU shader path. CPU execution supports a subset of WGSL. For GPU windows enable `solor-platform/gpu` and select `Renderer::Gpu` via `with_renderer` or the window options. | [Snapshot transition](https://github.com/cradiy/solor/blob/main/crates/solor/src/snapshot_transition.rs) · [Transition examples](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/transitions.rs) · [CPU shader](https://github.com/cradiy/solor/tree/main/crates/solor-platform/examples/cpu_shader) · [GPU fills](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/gpu_fills.rs) |
| Audio | Enable `audio` on `solor-media` and `solor-media-backend`. Construct the player with `AudioPlayer::with_backend(SystemAudioBackend)`. Use `player.supports_url_sources()` to decide whether to show HTTP(S) playback controls. Android and Web use their native media hosts. Desktop uses Symphonia for decoding and Rodio for output. Linux builds need ALSA development libraries. | [Gallery audio controls](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/audio.rs) |
| Video | Enable `video` on `solor-media` and `solor-media-backend`. Use `VideoPlayer::with_backend(SystemVideoBackend::default())`. Use `video_container` to display it. System video is available on Linux (GStreamer 1.24+), macOS (AVFoundation), Windows (Media Foundation), Android and Web. Linux builds need GStreamer 1.24+ development libraries and playback needs plugins for the source streams. | [Video recipe](recipes.md#open-a-video-with-application-owned-controls) |
| Network media and desktop controls | Enable `solor-media-backend/network` for HTTP(S) desktop audio and for network video on Linux and Windows. Use `MediaRequest` for application headers. On Windows, video with custom headers requires HTTP byte ranges. Enable `solor-media/system-controls` and spawn a foreground task that awaits `solor_media::system_controls::publish(&player, id, name)` for Windows SMTC, macOS Now Playing, or Linux MPRIS over D-Bus. Own the task at the playback lifetime so closing a transient control does not stop publication. | [Media requests](https://github.com/cradiy/solor/blob/main/crates/solor-media-core/src/source.rs) · [Publishing controls](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/video/player.rs) |

For local audio and HTTP streams, add both entries under `[dependencies]` using the same resolved `<SOLOR_REV>`.

```toml
solor-media = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["audio"] }
solor-media-backend = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["audio", "network"] }
```

For an unexpected dependency in your application, run `cargo tree -e features -i <crate>` with the same features used for the application build. For instance, an audio-only application can select `audio` on both crates without installing GStreamer for video.
