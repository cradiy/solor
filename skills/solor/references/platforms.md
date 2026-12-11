# Platform integration

## Run and package a Cargo target

Use an ordinary Cargo binary or example with `#[solor_platform::main]`. Use `run_window` for a single view on desktop, Android or the Web canvas. Use `run_window_with` if the root needs a `WindowHandle` for window or appearance controls. Desktop apps that open several windows can use one `SystemPlatform::run` event loop and `app.open_window_with`.

The `cargo-solor` package provides the standalone `solor` command and the `cargo-solor` Cargo subcommand. Use the built-in `cargo solor` alias at the root of the Solor checkout. When the developer asks how to install the CLI for other projects, give this command from that checkout:

```sh
cargo install --path crates/cargo-solor --locked --bin solor
```

After installation, run `solor` from the application workspace. Installing the `cargo-solor` binary separately enables `cargo solor` outside the checkout. If Cargo reports that the checkout alias shadows an installed subcommand, invoke the checkout's binary with `cargo run --locked -p cargo-solor --bin solor --` followed by the Solor arguments.

Use `--manifest-path` to select an application manifest from another directory. Resolve target names from Cargo metadata. Pass `-p` for the package, `--bin` for a named binary or `--example` for an example. Pass `-F` for the app features required by that target. Use `--locked` when the application lockfile must stay fixed and `--offline` when using cached dependencies.

`solor run` can offer a platform and target picker in a terminal. In an automated run, pass the platform and enough Cargo target selectors to resolve a single target. These commands select targets in the Solor checkout:

```sh
cargo solor run desktop -p solor-platform --example mounted_window
cargo solor doctor web -p solor-gallery --example web_canvas
cargo solor run web -p solor-gallery --example web_canvas --no-open
cargo solor build web -p solor-gallery --example web_canvas --out-dir dist
```

| Target | Develop | Package |
| --- | --- | --- |
| Linux Wayland or macOS | `solor run desktop` or `cargo run` | Use the application's native packaging workflow. |
| Web | `solor doctor web`, then `solor run web` | `solor build web --out-dir dist` emits a static site. |
| Android | `solor doctor android`, then `solor run android --log` | `solor build android` emits an APK. Use `--release --format aab` for an App Bundle and configure signing for your distribution workflow. |

The Web runner generates the HTML and bindings from the Cargo target. Use `--no-open` to leave browser launch to the caller. Use `--port` to prefer a port. The default is 8000, and the runner tries another port when the preferred one is busy. Read the actual URL from the runner output. Run `doctor web` with the same selected target and features to check the wasm target and matching wasm-bindgen CLI. For a missing or mismatched CLI, use the exact install command in the diagnostic or pass the matching binary with `--wasm-bindgen`. A WebGPU build needs `solor-platform/gpu`; select it with `--renderer gpu`. The Web host can fall back to CPU when GPU initialization is unavailable. Serve the static output over HTTP. Use a fresh output directory or a previous Solor export.

For Android, use `solor doctor android` to inspect the SDK, NDK and managed build tools. Use `solor android devices` for connected device serials and configured AVD names. Use `--device` or `--avd` with `solor run android` to target a specific one. `solor android start` can boot or reuse an AVD independently of the app. `--log` follows the launched application's process. The managed Android and Web build flows take ordinary Cargo targets and handle the platform-specific artifact setup.

[Launcher options](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/lib.rs) · [Shared startup API](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/lib.rs) · [Multiple desktop windows](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/multiple_windows.rs)

## Configure an Android application

For the default managed project, declare the application ID in the selected Cargo package's manifest. Use the shared key for desktop and Android, or override it under `[package.metadata.solor.android]` when Android needs a different identity. `--application-id` can override either for an Android command.

```toml
[package.metadata.solor]
application-id = "com.example.notes"
```

Keep app-provided Kotlin in `android/kotlin` and resources in `android/res`, relative to the package. Under `[package.metadata.solor.android]`, use `activity` for a custom Activity class and `icon` for a PNG path or an Android resource reference. Use `solor_platform::android::with_activity` for a narrowly scoped call to application-owned native code.

Enable the Cargo feature for a Solor Android capability first. The managed build uses the enabled `solor-android` features to add their manifest declarations, such as permissions, receivers or services. Declare additional app-owned permissions in `[package.metadata.solor.android]`. When Android requires a runtime grant for an app-owned permission, request it through `solor_platform::android::request_permissions` and handle denial.

Use `[package.metadata.solor.android.gradle]` when the application owns the Gradle project. Use the generated JNI libraries from `-PsolorLibraries`. The configured `debug-apk`, `release-apk` or `release-aab` task exports the artifact to the path in `-PsolorArtifact`. Manage the manifest, launcher identity, resources and signing in that project.

[Android package metadata](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/android/app_config.rs) · [App-owned Gradle contract](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/android/app_project.rs) · [Feature manifest declarations](https://github.com/cradiy/solor/blob/main/crates/solor-android/Cargo.toml)

## Respond to system behavior

| Need | Shared API and platform behavior |
| --- | --- |
| Monotonic timestamps | Use `solor::Instant` instead of `std::time::Instant` so timing code runs on Web (`wasm32-unknown-unknown`) as well as desktop and Android. |
| App foreground or background state | Read `app_lifecycle()` and subscribe with `observe_app_lifecycle` on Android or Web. It follows Activity or page visibility. Desktop hosts without lifecycle support return an unsupported error. |
| Light or dark appearance | Read `WindowHandle::color_scheme()` and subscribe with `observe_color_scheme`. Apply the app's palette and use its default while the host reports `None`. |
| System accent color | Read `WindowHandle::accent_color()` and subscribe with `observe_accent_color`. Supported on Android 12+ (Material You dynamic color), Linux (XDG Desktop Portal `org.freedesktop.appearance` `accent-color`) and macOS (`NSColor.controlAccentColor` / `NSSystemColorsDidChangeNotification`); other hosts report `None`. |
| Safe-area and IME insets | Read `WindowHandle::insets()` and subscribe with `observe_insets`, then expose the live `Signal<WindowInsets>` to a widget subtree with `solor_widgets::provide_window_insets`. |
| Android system bar contrast | Call `WindowHandle::set_system_bar_appearance(SystemBarAppearance)` on edge-to-edge Android windows so status and navigation bar icons match light or dark app surfaces. |
| Android Back and overlays | `solor-android` checks `Ui::has_dismissible_overlay` and calls `Ui::dismiss_top_overlay` (LIFO) before finishing the Activity, syncing Android 13+ `OnBackInvokedCallback` registration automatically. |
| Reduced motion | Read `WindowHandle::prefers_reduced_motion()` and subscribe with `observe_reduced_motion`. Use it when deciding whether to run decorative transitions or animations. |
| Open an external link | Await `solor_platform::open_url` with an absolute HTTP or HTTPS URL. On Web, start the operation during user activation. |
| Linux desktop panels and menus | Use the re-exported `layer_shell` and `popup` APIs. Anchor native menus to their parent window and pass the initiating input event when a grab is needed. |

Keep each subscription for as long as its callback should run. Use `.bind_to(cx)` for a subscription owned by the current attachment. For file dialogs, save destinations and share sheets, use the [file and sharing recipes](recipes.md#open-a-file-from-a-button).

[Window API](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform.rs) · [Layer panel and popup example](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/layer_panel.rs)
