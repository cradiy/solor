# Platform integration

## Run and package a Cargo target

For a graphical host, use an ordinary Cargo binary or example with `#[solor_platform::main]`. Use `run_window` for a single view on desktop, Android, iOS or the Web canvas. Use `run_window_with` if the root needs a `WindowHandle` for window or appearance controls. Desktop apps that open several windows can use one `SystemPlatform::run` event loop and `app.open_window_with`.

The `cargo-solor` package provides the standalone `solor` command and the `cargo-solor` Cargo subcommand. Use the built-in `cargo solor` alias at the root of the Solor checkout. For an external project, install the standalone binary from a checkout matching the application revision when installation is requested.

```sh
cargo install --path crates/cargo-solor --locked --bin solor
```

After installation, run `solor` from the application workspace. Installing the `cargo-solor` binary separately enables `cargo solor` outside the checkout. If Cargo reports that the checkout alias shadows an installed subcommand, invoke the checkout's binary with `cargo run --locked -p cargo-solor --bin solor --` followed by the Solor arguments.

Use `--manifest-path` to select an application manifest from another directory. Resolve target names from Cargo metadata. Pass `-p` for the package, `--bin` for a named binary or `--example` for an example. Pass `-F` for the app features required by that target. Use `--locked` when the application lockfile must stay fixed and `--offline` when using cached dependencies.

`solor run` can offer a platform and target picker in a terminal. In an automated run, pass the platform and enough Cargo target selectors to resolve a single target. The following examples select targets in the Solor checkout. In an external workspace substitute the application package and target, and use the installed `solor` command.

```sh
cargo solor run desktop -p solor-platform --example mounted_window
cargo solor build desktop -p solor-platform --example mounted_window --out-dir dist
cargo solor doctor web -p solor-gallery --example web_canvas
cargo solor run web -p solor-gallery --example web_canvas --no-open
cargo solor build web -p solor-gallery --example web_canvas --out-dir dist
```

| Target | Develop | Package |
| --- | --- | --- |
| Terminal | `cargo run -p <package> --bin <binary>` in an interactive terminal. Pass application arguments after `--`. | Build the binary with Cargo. See [terminal host modes](tui.md). |
| Linux Wayland | `solor run desktop` or `cargo run` | `solor build linux --format tar.gz,deb,rpm,pkg.tar.zst,appimage` |
| macOS | `solor run desktop` or `cargo run` | `solor build macos --format app,dmg,zip` |
| Windows 11 | `solor run desktop` or `cargo run` with CPU windows by default. Use `WindowOptions::transparent()` for per-pixel alpha on CPU or GPU. For DX12, enable `solor-platform/gpu` and choose `Renderer::Gpu` per application or window. CPU and GPU windows can coexist. Use `.parent(&owner)` for an auxiliary window that can outlive its owner or `.modal_for(&owner)` for a dialog that blocks its owner. | `solor build windows --format zip,setup` |
| Web | `solor doctor web`, then `solor run web` | `solor build web --out-dir dist` emits a static site. |
| Android | `solor doctor android`, then `solor run android --log` | `solor build android` emits an APK. Use `--release --format aab` for an App Bundle and configure signing for your distribution workflow. |
| iOS / iPadOS | `solor doctor ios`, then `solor run ios --log` (macOS + Xcode) | `solor build ios` emits a `.app` bundle; pass `--format ipa --sign-identity ... --provisioning-profile ...` for a signed device `.ipa`. See [iOS and iPadOS guide](ios.md). |

Use `solor doctor desktop` with the same selectors and formats as `solor build desktop` to check the host packaging tools and resources. See [desktop packaging](cli-metadata.md#desktop-packaging) for defaults, platform requirements and resource paths. Only launching a Linux desktop window needs a Wayland session. Both packaging and tool checks work in headless CI.

The Web runner generates the HTML and bindings from the Cargo target. Use `--no-open` to leave browser launch to the caller. Use `--port` to prefer a port. The default is 8000, and the runner tries another port when the preferred one is busy. Read the actual URL from the runner output. Run `doctor web` with the same selected target and features to check the wasm target and matching wasm-bindgen CLI. For a missing or mismatched CLI, use the exact install command in the diagnostic or pass the matching binary with `--wasm-bindgen`. A WebGPU build needs `solor-platform/gpu`; select it with `--renderer gpu`. The Web host can fall back to CPU when GPU initialization is unavailable. Serve the static output over HTTP. Use a fresh output directory or a previous Solor export.

For Web packages built with `solor run web` or `solor build web`, declare optional icons under `[package.metadata.solor.web]`. Use `icon` for an SVG, PNG or ICO path relative to the package root and `apple-touch-icon` for a PNG. The CLI copies the icons into the generated site and links them from `index.html`. See the [CLI and Cargo metadata reference](cli-metadata.md) for validation rules.

For Android, use `solor doctor android` to inspect the SDK, NDK and managed build tools. Use `solor android devices` for connected device serials and configured AVD names. Use `--device` or `--avd` with `solor run android` to target a specific one. `solor android start` can boot or reuse an AVD independently of the app. `--log` follows the launched application's process. The managed Android and Web build flows take ordinary Cargo targets and handle the platform-specific artifact setup.

[Launcher options](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/lib.rs) · [Shared startup API](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/lib.rs) · [Multiple desktop windows](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/multiple_windows.rs)

## Choose a window and resource owner

- Set `WindowOptions::renderer` for one window, or `current_platform()?.with_renderer(...)` for a platform default. Compile `solor-platform/gpu` before selecting `Renderer::Gpu`. Use [GPU integration](games.md#draw-a-native-3d-scene) for application-managed passes and device replacement.
- Keep one desktop event loop with `current_platform()?.run(...)` for multiple windows. Use `Application::open_window_with` when a view needs its own handle. Choose `WindowOptions::without_decorations` and `.window_drag_region()` on a custom title area. Keep interactive children outside the drag region.
- For desktop IPC, create a bounded `Application::channel` during setup. Send owned messages from workers and open or update windows in the UI callback. Each live sender keeps the loop alive even with no windows. Drop it when the service stops.
- Put Wayland-only imports and calls behind Linux target configuration. Use `Application::open_layer_surface` for panels, `open_popup` for anchored native menus, and ordinary in-view overlays for portable menus. Use `WindowHandle::activate` for a desktop activation request. For [compositor backdrops and protocol extensions](wayland.md), obtain the panel’s UI handle through `open_layer_surface_with`.

[Desktop application API](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/lib.rs) · [Window options](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform.rs) · [Layer panel](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/layer_panel.rs)

## Switch fullscreen at runtime

Obtain a `WindowHandle` from `run_window_with` or `Application::open_window_with`. Call `window.set_fullscreen(true)` to enter and `window.set_fullscreen(false)` to leave. No GPU feature is required. This control uses `solor-platform` and `solor-widgets`.

```rust
use solor_platform::WindowHandle;
use solor_widgets::Button;

fn fullscreen_button(window: WindowHandle) -> Button {
    Button::new("Toggle fullscreen").on_press(move |_| {
        let active = window.state().is_some_and(|state| state.fullscreen);
        window.set_fullscreen(!active)?;
        Ok(())
    })
}
```

Success means the request was submitted. For a checked menu item or custom title bar, read `window.state()` for the initial value, then use `window.observe_state(...).bind_to(cx)` to follow confirmed changes, including exits initiated by the host. State can be `None` before the first configure. A closed window returns `BrokenPipe` and an unsupported role returns `Unsupported`.

| Host | Behavior |
| --- | --- |
| Linux Wayland | Use an XDG toplevel. The compositor selects the output and confirms fullscreen through configure events. Panels, lock surfaces and popups have separate roles. |
| Web | Call directly in a click or key handler before awaiting or spawning work. The page enters fullscreen together with the canvas, text input and video layers. Browser policy or missing user activation can prevent entry. A rejected request leaves the confirmed state unchanged. |
| macOS | A regular window transitions through native fullscreen. Wait for the state change before updating title bar layout. |
| Windows | The window fills its current monitor. Exit restores the previous frame and window placement, including maximization. Requests made while minimized take effect on restore. |
| Android | The Activity hides system bars and restores their prior visibility on exit. Observe insets separately when positioning controls. |

[Window handle](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform.rs) · [Wayland requests](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/wayland/application.rs) · [Browser state](https://github.com/cradiy/solor/blob/main/crates/solor-web/src/window_state.rs)

## Diagnose window frame rates

When a continuously animated window runs slower than a headless benchmark, check `WindowOptions::frame_pacing` first. Keep the default `Vsync` for ordinary UI. For a game or interactive viewport, try a finite cap and compare it with `Uncapped`. Pacing only schedules requested frames. An idle view still needs a redraw request.

Pass these options to `run_window` or `run_window_with` with `solor-platform/gpu` enabled.

```rust
use solor_platform::{FramePacing, Renderer, WindowOptions};

fn game_window() -> WindowOptions<'static> {
    WindowOptions::new("Game")
        .renderer(Renderer::Gpu)
        .frame_pacing(FramePacing::Limit(144))
}
```

| Policy | Wayland scheduling | Wayland GPU present mode |
| --- | --- | --- |
| `Vsync` (default) or `Limit(0)` | Wait for the compositor's `wl_surface.frame` callback before starting the next frame. | `Fifo` |
| `Limit(n)` for positive `n` | Skip the callback wait. Space frame starts at least `1 / n` seconds apart. | `Mailbox` if supported, otherwise `Fifo` |
| `Uncapped` | Skip the callback wait. Start the next requested frame as soon as buffers permit. | `Mailbox` if supported, otherwise `Fifo` |

At 120 Hz one refresh takes 8.33 ms. Repeatedly missing a refresh can produce a cadence near 60 FPS. A headless timing alone cannot identify the cause. `Mailbox` can replace a queued frame with a newer one, so higher submission rates can cost more power without increasing visible FPS. Other hosts may stay display-paced.

1. Compare the same release build, scene, GPU, device-pixel size and display. With the handle from `run_window_with`, switch via `window.set_frame_pacing(FramePacing::Uncapped)`, then try `Limit(144)` and `Vsync`. Allow the surface to settle after each change.
2. Take two `window.frame_stats()` samples from that window a second apart. When both are available, use `later.rates_since(earlier)`. Compare `rendered` (renderer output), `submitted` (new buffers) and `presented` (compositor-confirmed frames). If `presented` is `None`, report visible FPS as unknown.

[Wayland scheduling](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/wayland/presentation.rs) · [Callback wait](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/wayland/application.rs) · [GPU present mode](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/wayland/gpu.rs) · [Beacon FPS sampling](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/beacon/main.rs)

## Configure an Android application

For editor focus, keyboard avoidance, scalable text, state restoration or embedding a native control, see [Android views, input and Activity state](android.md).

For the default managed project, declare the application ID in the selected Cargo package's manifest. Use the shared key for desktop and Android, or override it under `[package.metadata.solor.android]` when Android needs a different identity. `--application-id` can override either for an Android command.

```toml
[package.metadata.solor]
application-id = "com.example.notes"
```

Keep app-provided Kotlin in `android/kotlin` and resources in `android/res`, relative to the package. Under `[package.metadata.solor.android]`, use `activity` for a custom Activity class, `icon` for a PNG path, resource reference, or adaptive icon table (`foreground`, `background`, optional `monochrome`/`legacy`), and `alternate-icons` to declare `<activity-alias>` entries for runtime launcher icon switching via `solor_platform::android::{available_app_icons, current_app_icon, set_app_icon, AppIconApply}` (defaults to applying on background `onStop` to avoid foreground kills). Use `solor_platform::android::with_activity` for a narrowly scoped call to application-owned native code.

Enable the Cargo feature for a Solor Android capability first. The managed build uses the enabled `solor-android` features to add their manifest declarations, such as permissions, receivers or services. Declare additional app-owned permissions in `[package.metadata.solor.android]`. When Android requires a runtime grant for an app-owned permission, request it through `solor_platform::android::request_permissions` and handle denial.

Use `[package.metadata.solor.android.gradle]` when the application owns the Gradle project. Use the generated JNI libraries from `-PsolorLibraries`. The configured `debug-apk`, `release-apk` or `release-aab` task exports the artifact to the path in `-PsolorArtifact`. Manage the manifest, launcher identity, resources and signing in that project.

[Android package metadata](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/android/app_config.rs) · [App-owned Gradle contract](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/android/app_project.rs) · [Feature manifest declarations](https://github.com/cradiy/solor/blob/main/crates/solor-android/Cargo.toml) · [Full CLI and Cargo metadata reference](cli-metadata.md)

For a full-bleed page, choose `WindowOptions::inset_handling(InsetHandling::Application)` and [bind content padding to the live insets](android.md#keep-the-caret-above-the-ime). `SystemBarStyle::Light` means light icons on a dark surface. See [Orbit](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/orbit/main.rs).

Solor's Activity registers predictive Back callbacks on API 34+ and a commit callback on API 33. Older versions use the Activity back action. Support commit-only input on every version. The text edit menu or visible keyboard can consume Back before page navigation. Verify cancellation and completion from both edges, then test Back at the root. [Android Back bridge](https://github.com/cradiy/solor/blob/main/crates/solor-android/android/src/main/kotlin/dev/solor/android/SystemBack.kt) · [Activity dispatch](https://github.com/cradiy/solor/blob/main/crates/solor-android/android/src/main/kotlin/dev/solor/android/SolorActivity.kt)

## Check Android scrolling and fonts

Compare the same Rust profile on the selected device. The [managed Android runner](cli-metadata.md#android-toolchain-emulator-live-run-and-apkaab-packaging) accepts `--profile release` for optimized Rust in a debug APK. It uses `adb install -r` to update a compatible installation in place. If signing or version checks fail, inspect the package and signing identity before considering any action that would erase app data. For an external app use `solor` with the application's package, target and features.

```sh
cargo solor android devices
cargo solor run android -p solor-gallery --example orbit --device "$SERIAL" --profile release
cargo solor run android -p solor-gallery --example orbit --device "$SERIAL" --profile release -F gpu
```

- Set `SERIAL` to the chosen device. With `solor-platform/gpu` enabled, Android prefers GPU and can fall back to CPU on initialization failure. Use `WindowOptions::renderer(Renderer::Cpu)` for a CPU control with the same features. Check the actual backend. The CLI's `--renderer` flag applies to Web.
- Revisit the same list with the same data, scale and refresh rate. Compare the first pass with a warmed pass. Separate finger tracking, the first frames after release, sustained fling and the boundary. Inspect frame intervals and P95 alongside average FPS. Compare [virtualized rows and handoff](lists.md#route-scroll-remainders) before changing friction. A smooth drag followed by a hitch at release calls for inspecting frame timing at that boundary.
- For CJK or mixed scripts, start with the system font. The bridge enumerates available files on API 29+ and asks Android's text shaper for a script and locale match on API 31+. Avoid hard-coded OEM paths and family names. Check the affected text, weight, locale and [system font size](android.md#follow-font-and-motion-preferences) on the target device.

[Android runner](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/android.rs) · [Renderer selection](https://github.com/cradiy/solor/blob/main/crates/solor-android/src/lib.rs) · [Touch timing](https://github.com/cradiy/solor/blob/main/crates/solor-android/src/bridge.rs) · [System fallback](https://github.com/cradiy/solor/blob/main/crates/solor/src/text/fonts/android.rs)

### Interpret Android frame counters

Android schedules work on display callbacks. `FramePacing::Limit(n)` can reduce animation ticks. `Uncapped` still uses the display callback. Compare [two frame samples](#diagnose-window-frame-rates) from the same live window, then narrow down the observed behavior.

| Observation | What to check |
| --- | --- |
| `rendered` rises faster than `submitted` | Unchanged CPU or GPU output can skip a new surface buffer. Android reports `presented: None`. Use a device presentation trace for visible frame intervals. |
| A fling stutters | Bind `cx.observe_frame_timing(listener).bind_to(cx)` during the measurement. Compare successive `started_at` values and the `flush`, `layout`, `record` and `render` durations. These measure host work. The optional `submission` fields cover encoding and the queue call, excluding GPU completion. |
| An async task completes while the view stays still | A task wake polls ready work. Update a signal consumed by the view, or call `cx.notify(signal)?` after an in-place external write. `window.request_redraw()` alone can reuse cached paint. Check continuous frame listeners if idle submissions keep rising. |
| A page becomes expensive again after backgrounding | Separate a warm scroll from first use after resume. The host trims caches while idle and more aggressively when hidden. For application-owned caches bind `solor_platform::observe_memory_trim(listener)?.bind_to(cx)`. |

[Timing fields](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform/timing.rs) · [Android scheduling and counters](https://github.com/cradiy/solor/blob/main/crates/solor-android/src/bridge.rs) · [Resource notifications](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/resources.rs)

## Respond to system behavior

| Need | Shared API and platform behavior |
| --- | --- |
| System notifications and tray | See [notification permissions, replacement IDs and tray lifetime](system-services.md). The tray keeps the desktop loop alive after the last window closes. |
| Monotonic timestamps | Use `solor::Instant` instead of `std::time::Instant` so timing code runs on Web (`wasm32-unknown-unknown`) as well as desktop and Android. |
| App foreground or background state | On the UI thread, read `app_lifecycle()` and keep the subscription from `observe_app_lifecycle`. Windows counts visible, non-minimized application windows even when covered. macOS uses activation and occlusion, Android uses Activity visibility, and Web uses document visibility. |
| Light or dark appearance | Read `WindowHandle::color_scheme()` and subscribe with `observe_color_scheme`. Apply the app's palette and use its default while the host reports `None`. |
| System accent color | Read `WindowHandle::accent_color()` and subscribe with `observe_accent_color`. Supported on Android 12+ (Material You dynamic color), Linux (XDG Desktop Portal `org.freedesktop.appearance` `accent-color`) and macOS (`NSColor.controlAccentColor` / `NSSystemColorsDidChangeNotification`); other hosts report `None`. |
| Safe-area and IME insets | Read `WindowHandle::insets()` and subscribe with `observe_insets`, then expose the live `Signal<WindowInsets>` to a widget subtree with `solor_widgets::provide_window_insets`. |
| Android system bar contrast | Call `WindowHandle::set_system_bar_appearance(SystemBarAppearance)` on edge-to-edge Android windows so status and navigation bar icons match light or dark app surfaces. |
| Android Back and overlays | Use a [navigation stack](navigation.md) for retained history or [`.on_back`](navigation.md#preview-and-commit-back) for a custom router. The top overlay takes priority. |
| Motion preferences | Use `WindowHandle::prefers_reduced_motion()` and `observe_reduced_motion` to decide whether to run a decorative animation. For [system-scaled durations](android.md#follow-font-and-motion-preferences) use `animation_scale()` and `observe_animation_scale`. |
| Open an external link | Await `solor_platform::open_url` with an absolute HTTP or HTTPS URL. On Web, start the operation during user activation. |
| Linux desktop panels and menus | Use the re-exported `layer_shell` and `popup` APIs. Anchor native menus to their parent window and pass the initiating input event when a grab is needed. |

Keep each subscription for as long as its callback should run. Use `.bind_to(cx)` for a subscription owned by the current attachment. For file dialogs, save destinations and share sheets, use the [file and sharing recipes](recipes.md#open-a-file-from-a-button).

[Window API](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform.rs) · [Layer panel and popup example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/layer_panel.rs)
