# Solor CLI and Cargo metadata reference

The `solor` CLI builds, diagnoses, runs, and packages Solor Cargo applications across desktop, Web, Android, and iOS/iPadOS. It reads packaging configuration from `[package.metadata.solor]` and platform-specific subtables in the selected package's `Cargo.toml`. Unknown keys under `[package.metadata.solor.web]` or `[package.metadata.solor.android]` fail the build.

## Install `solor`

Install the standalone `solor` executable from the same revision that the application depends on:

```sh
# From a local Solor checkout
cargo install --path crates/cargo-solor --locked --bin solor

# From Git (pin <SOLOR_REV> to the commit used in Cargo.toml / Cargo.lock)
cargo install --git https://github.com/cradiy/solor.git --rev <SOLOR_REV> --locked cargo-solor --bin solor
```

Add `--force` when upgrading an existing installation, and ensure Cargo's bin directory (`~/.cargo/bin`) is on `PATH`. Verify with `solor --version`.

## Daily workflows

### Target selection

In an interactive terminal, running `solor run` with no arguments discovers runnable targets in the workspace and opens a platform/target picker. In scripts, CI, or workspaces with multiple targets, pass the platform and enough Cargo selectors to resolve one target unambiguously:

- `-p <package>` to choose a workspace package
- `--bin <name>` or `--example <name>` to choose a target
- `--manifest-path <path>` to target a workspace from another directory
- `-F <features>` to enable target features (repeatable)
- `--locked` / `--offline` to enforce lockfile or offline Cargo behavior

### Desktop packaging

Use `desktop` for the host OS. Use `linux`, `windows` or `macos` to select an output platform explicitly. Only `run desktop` opens a window or needs a Wayland session on Linux.

```sh
solor run desktop -p my-app --bin my-app
solor doctor desktop -p my-app --bin my-app
solor build desktop -p my-app --bin my-app --out-dir dist
```

Select formats with a comma-separated list or repeat `--format`. One invocation builds the Cargo target once. Use `all` for every distribution format on the selected OS and `dir` for the unpacked layout. The default Cargo profile is `release`. Pass `--profile <name>` to use an application-defined profile.

| Platform | Default | Additional formats and tools |
| --- | --- | --- |
| Linux | `tar.gz` | `deb` needs `dpkg-deb`, `rpm` needs `rpmbuild`, `pkg.tar.zst` needs `bsdtar` with zstd support. `appimage` needs an icon and `appimagetool` on PATH or in `APPIMAGETOOL`. Set `APPIMAGE_RUNTIME_FILE` to a matching runtime for offline builds. |
| Windows | `zip` | `setup` creates an installer with a Start menu shortcut and uninstaller. Install Inno Setup 6.3+ on the build machine or set `ISCC` to its compiler path. |
| macOS | `app` | Run on a Mac with `codesign`. `dmg` uses `hdiutil` and includes an Applications link. `zip` uses `ditto`. |

```sh
solor doctor linux -p my-app --format deb,pkg.tar.zst
solor build linux -p my-app --format tar.gz,deb,rpm,pkg.tar.zst,appimage
solor build windows -p my-app --format zip,setup
solor build macos -p my-app --format app,dmg
```

For a cross-build, supply `--target <Rust triple>` for x86_64 or aarch64 and provide the matching linker, libraries and format tools. For example, `solor build windows --target x86_64-pc-windows-gnu --format zip` builds a portable archive with an appropriate cross-toolchain. Doctor checks the target and packaging prerequisites. It does not link the application.

Outputs go under `target/solor/<os>/<package>/<bin-or-example>/<target>/` unless `--out-dir` is set. Each archive or installer has a `.sha256` sidecar. Validate the final artifact on a clean target system, including native dependencies. The packager stages the executable and declared files without discovering shared libraries.

### Web (dev server and static site export)

1. Verify the `wasm32-unknown-unknown` target and matching `wasm-bindgen` CLI version for the selected target and features:

```sh
solor doctor web -p my-app --bin my-app
```

If `wasm-bindgen` is missing or its version does not match the project's `Cargo.lock`, follow the exact install command printed by `solor doctor web` or pass a specific binary via `--wasm-bindgen <path>`.

2. Start a local development server (opens the browser by default; automatically picks a free port if `--port` is occupied and prints the actual URL):

```sh
# CPU renderer (solor-render-cpu is compiled at opt-level=3 even in debug builds)
solor run web -p my-app --bin my-app --port 8000

# WebGPU renderer (requires solor-platform/gpu feature; falls back to CPU if unavailable)
solor run web -p my-app --bin my-app -F gpu --renderer gpu --no-open

# Lazy-loaded page modules (requires solor/web-split)
solor run web -p my-app --bin my-app --split-pages
```

3. Export a production static site (uses `--release` by default unless `--profile` is specified):

```sh
solor build web -p my-app --bin my-app --out-dir dist
solor build web -p my-app --bin my-app -F gpu --renderer gpu --out-dir dist
```

`solor build web` generates `index.html`, JS/WASM bindings, workers for the enabled features, and any icons configured under `[package.metadata.solor.web]`. Deploy the entire output directory over HTTP. The output path must be absent, empty, or contain a previous Solor Web export (`.solor-web-build`).

Web builds enable Wasm SIMD by default. If you supply target-specific Rust flags or `RUSTFLAGS`, include `-Ctarget-feature=+simd128` there to retain vectorized rasterization.

During interactive zoom, draw clones of the same `SvgAsset` with `.with_zoom_preview(true)`. Switch back to the original asset on release. The Web renderer can keep the preview visible while a worker rasterizes the exact crop. Local SVGs need no `network` feature. If the worker cannot load, the renderer completes the crop synchronously.

### Android (toolchain, emulator, live run, and APK/AAB packaging)

1. Check Android SDK, NDK, JDK, ADB, and Rust Android targets:

```sh
solor doctor android -p my-app --bin my-app
solor doctor android -p my-app --bin my-app --abi arm64-v8a,x86_64
```

2. Inspect connected devices and configured AVDs, or boot an emulator explicitly:

```sh
solor android devices
solor android start Pixel_9
solor android start Pixel_9 --headless
```

3. Build, install and launch on the selected device or emulator. Set `SERIAL` to an attached device or replace `Pixel_9` with an AVD name from `solor android devices`. Use `--log` for the app process.

```sh
solor run android -p my-app --bin my-app --device "$SERIAL" --log
solor run android -p my-app --bin my-app --avd Pixel_9 --profile release -F gpu --log
```

The managed runner requires a debug APK and rejects `run android --release`. Use `--profile release` to optimize the Rust code while retaining debug packaging. Pass `-F gpu` only if the application defines that feature. For a project targeting Android 11 and later, pass `--min-sdk 30` to both run and build.

4. Build an APK or Play Store App Bundle without connecting a device. Choose `--abi` explicitly for a single test target.

```sh
# Debug APK (host ABI by default)
solor build android -p my-app --bin my-app --out-dir dist

# Debug APK with optimized Rust for an x86_64 emulator
solor build android -p my-app --bin my-app --profile release --abi x86_64 --out-dir dist

# Managed release APK, unsigned without signing options, both ABIs by default
solor build android -p my-app --bin my-app --release --out-dir dist

# Signed release App Bundle (AAB requires --release)
SOLOR_ANDROID_STORE_PASSWORD="..." \
SOLOR_ANDROID_KEY_PASSWORD="..." \
solor build android -p my-app --bin my-app \
  --release --format aab \
  --abi arm64-v8a,x86_64 \
  --keystore release.jks --key-alias my-key \
  --version-code 12 \
  --out-dir dist
```

When signing a release artifact with `--keystore` and `--key-alias`, set `SOLOR_ANDROID_STORE_PASSWORD` in the environment (`SOLOR_ANDROID_KEY_PASSWORD` defaults to `SOLOR_ANDROID_STORE_PASSWORD` when omitted). Supported `--abi` values are `arm64-v8a` and `x86_64`.

### iOS and iPadOS (Simulator, physical devices, and `.app`/`.ipa` packaging)

Requires a macOS host with Xcode installed.

1. Check Xcode, `simctl`, `devicectl`, iOS Simulator runtimes, and Rust targets (`aarch64-apple-ios-sim` / `aarch64-apple-ios`):

```sh
solor doctor ios
```

2. List available Simulator runtimes, Simulators, and connected physical iPhone / iPad devices:

```sh
solor ios devices
```

3. Build, bundle, install, and launch on a Simulator or connected physical device:

```sh
# Simulator (prefers an already-booted simulator; pass --sim to pick one explicitly)
solor run ios -p my-app --bin my-app -F gpu --log
solor run ios -p my-app --bin my-app --sim "iPhone 16 Pro" --bundle-id com.example.app

# Physical device via xcrun devicectl (requires signing identity and .mobileprovision profile)
solor run ios -p my-app --bin my-app --device "$UDID" \
  --sign-identity "Apple Development: ..." \
  --provisioning-profile path/to/dev.mobileprovision \
  --log
```

4. Build an `.app` bundle or signed `.ipa` archive without launching:

```sh
# Simulator .app bundle
solor build ios -p my-app --bin my-app -F gpu --out-dir dist

# Signed device .ipa archive (Payload/<App>.app)
solor build ios -p my-app --bin my-app --release --format ipa \
  --sign-identity "Apple Distribution: ..." \
  --provisioning-profile path/to/dist.mobileprovision \
  --out-dir dist
```

When `--provisioning-profile` is supplied, `solor` checks that the resolved `CFBundleIdentifier` matches the profile's `application-identifier` allowlist and synthesizes concrete Mach-O entitlements automatically (narrowing wildcard team prefixes so no `*` wildcards enter the signed binary). Pass `--entitlements <path>` when the app uses extra capabilities; `$(AppIdentifierPrefix)`, `$(TeamIdentifierPrefix)`, and `$(CFBundleIdentifier)` are expanded against the profile and bundle ID. Inspect signed bundles with `codesign -d --entitlements - --xml path/to/App.app`.

### Agent skills (bundled in `solor`)

The `solor` binary embeds the Solor agent skill (`SKILL.md` and `references/*.md`) at compile time so any workspace or agent config can install or refresh it offline:

```sh
# Inspect bundled skills and files
solor skills list

# Install into a skills root directory (creates <PATH>/solor/SKILL.md)
solor skills install ./.agents/skills
solor skills install ~/.claude/skills
solor skills install ~/.gemini/config/skills

# Overwrite an existing installation after upgrading `solor`
solor skills install ~/.gemini/config/skills --force
```

If `<PATH>` already ends with `/solor`, `solor skills install` writes directly into `<PATH>` instead of creating a nested `solor/solor/` directory.

## Shared metadata (`[package.metadata.solor]`)

| Key | Type | Validation and behavior |
| --- | --- | --- |
| `application-id` | `string` | Non-empty, no NUL bytes. Forwarded as `SOLOR_APPLICATION_ID` for desktop runs and used as the default Android application ID unless overridden under `[package.metadata.solor.android]` or by `--application-id`. |

```toml
[package.metadata.solor]
application-id = "com.example.notes"
```

## Desktop metadata

Declare application identity once in `[package.metadata.solor]`. Set shared packaging options in `[package.metadata.solor.desktop]` and override them under `linux`, `windows` or `macos`. An OS-specific list replaces the shared list. The command-line options `--application-id`, `--app-name`, `--icon` and `--format` take precedence.

```toml
[package.metadata.solor]
application-id = "com.example.notes"
app-name = "Notes"

[package.metadata.solor.desktop]
resources = ["assets/fonts", "assets/preferences.json"]
maintainer = "Notes Team <dev@example.org>"

[package.metadata.solor.linux]
formats = ["tar.gz", "deb"]
icon = "icons/notes.svg"
categories = ["Utility", "TextEditor"]
release = 1

[package.metadata.solor.linux.dependencies]
deb = ["libc6"]
rpm = ["glibc"]
arch = ["glibc"]

[package.metadata.solor.windows]
icon = "icons/notes.ico"
install-scope = "user"

[package.metadata.solor.macos]
icon = "icons/notes.icns"
minimum-system-version = "13.0"
```

Use package-relative paths for icons and resources. List only the files and directories to distribute. Directories are copied recursively without following symlinks. To resolve a packaged file from Rust, use `solor_platform::resource_dir()?.join("assets/preferences.json")`. During `solor run desktop`, the resource root is the selected Cargo package. After packaging it is `share/<binary>` on Linux, `resources` beside the executable on Windows and `Contents/Resources` on macOS.

- Linux accepts SVG or square PNG icons. Supply dependency names in each distribution's syntax. `release` is the positive package revision, separate from the Cargo version.
- Windows installs per user by default. Use `install-scope = "machine"` for an elevated system installation. The ICO file is used by the installer and shortcut. To embed an icon into the executable itself, configure it in the application build.
- Windows `setup` uses the resolved `application-id` as Inno Setup's `AppId` by default. To keep an existing installer identity across upgrades, set `installer-app-id` under `[package.metadata.solor.windows]` to the original value. Enter a GUID with a single pair of braces. Solor escapes it when writing the installer script.
- macOS uses a reverse-DNS application ID and ad hoc signing by default. Set `sign-identity` under `[package.metadata.solor.macos]` for runtime-hardened, timestamped application signing. Notarize separately before public distribution.

### Linux desktop entries

Linux packages include `share/applications/<application-id>.desktop`. The generated launcher and each action invoke the selected Cargo executable with `SOLOR_APPLICATION_ID` set. Add the fields your application handles to its existing Linux table.

```toml
[package.metadata.solor.linux]
generic-name = "Text Editor"
comment = "Write and organize notes"
keywords = ["memo", "markdown"]
mime-types = ["text/plain", "text/markdown"]
url-schemes = ["notes"]
args = ["--open", "%U"]
startup-wm-class = "Notes"

[package.metadata.solor.linux.locales.fr]
name = "Carnet"
keywords = ["texte", "écrire"]

[[package.metadata.solor.linux.actions]]
id = "new-note"
name = "New note"
localized-names = { fr = "Nouvelle note" }
icon = "document-new"
args = ["--new"]

[package.metadata.solor.linux.desktop-keys]
X-GNOME-UsesNotifications = true
```

- Pass one argument per item. Solor quotes literals. Use one standalone `%f` or `%F` for a file or file list, or `%u` or `%U` for a URL or URL list. The [other supported field codes](https://specifications.freedesktop.org/desktop-entry/latest/exec-variables.html) are `%i`, `%c` and `%k`. Each action has independent arguments.
- `url-schemes` adds `x-scheme-handler/<scheme>` to `MimeType`. Handle incoming arguments in the application. Actions appear in declaration order and require unique IDs using ASCII letters, digits or hyphens.
- Localize `name`, `comment`, `generic-name` and `keywords` under `locales.<locale>`. Supply defaults for localized fields. Put each keyword in its own array item.
- Other [desktop keys](https://specifications.freedesktop.org/desktop-entry/latest/recognized-keys.html) include strings `try-exec` and `working-directory`, lists `only-show-in` or `not-show-in`, and booleans `terminal`, `no-display`, `startup-notify`, `dbus-activatable`, `prefers-non-default-gpu` and `single-main-window`. Enable D-Bus activation only if the app provides the corresponding service. Use `desktop-keys` for vendor-prefixed `X-` strings, booleans and string lists.
- For an existing launcher, set `desktop-file = "packaging/notes.desktop"` relative to the package under `[package.metadata.solor.linux]`. It replaces all generated fields, including `Exec`. Use `Exec=env SOLOR_APPLICATION_ID=com.example.notes notes %F` to keep the generated launcher's Wayland identity.
- `icon` points to a file. `icon-name` sets the generated launcher's theme name. Bundled icons use the launcher's main `Icon` name. AppImage requires a name without a path or extension.

## Web metadata (`[package.metadata.solor.web]`)

Read by `solor run web` and `solor build web`. All paths are relative to the selected package's directory.

| Key | Type | Validation and behavior |
| --- | --- | --- |
| `icon` | `string` | Optional non-empty relative path to `.svg` (valid UTF-8 containing `<svg`), `.png` (valid PNG signature), or `.ico` (valid ICO header). Copied into the output site as `favicon.{svg,png,ico}` and injected as `<link rel="icon" type="..." href="./favicon.*">` in `index.html`. |
| `apple-touch-icon` | `string` | Optional non-empty relative path to a `.png` file (valid PNG signature). Copied as `apple-touch-icon.png` and injected as `<link rel="apple-touch-icon" href="./apple-touch-icon.png">` in `index.html`. |

```toml
[package.metadata.solor.web]
icon = "assets/icon.svg"
apple-touch-icon = "assets/apple-touch-icon.png"
```

## Android metadata (`[package.metadata.solor.android]`)

Read by `solor run android` and `solor build android`. For managed builds, optional app-provided Kotlin sources live in `android/kotlin` and Android resources in `android/res` relative to the package root.

| Key | Type | Validation and behavior |
| --- | --- | --- |
| `application-id` | `string` | Optional Android package identifier (dot-separated segments, at least two segments). Overrides `[package.metadata.solor].application-id`; overridden by `--application-id`. |
| `activity` | `string` | Optional fully qualified Activity class name. Defaults to `dev.solor.android.SolorActivity`. |
| `icon` | `string` or `table` | Optional launcher icon: a package-relative `.png` path (packaged as `@mipmap/solor_app_icon`), an Android resource reference (`@mipmap/...` or `@drawable/...`), or an adaptive icon table `{ foreground, background, monochrome?, legacy? }` (see fields below). |
| `alternate-icons` | `table` | Optional map of `<name> = <icon>` entries for runtime launcher icon switching via `<activity-alias>`. Keys must match `[a-z][a-z0-9_]*` and cannot be `"default"`. Each value accepts the same string or adaptive icon table formats as `icon`. |
| `permissions` | `array` | Optional list of app-owned Android permissions. Each entry is either a permission name string or a table `{ name, max-sdk?, never-for-location? }` (`max-sdk` positive integer, `never-for-location` boolean). Merged with feature-declared permissions from `solor-android`. |
| `share-mime-types` | `array<string>` | Optional list of MIME types (for example `"text/plain"`, `"image/*"`) generating `ACTION_SEND` and `ACTION_SEND_MULTIPLE` intent filters. |
| `deep-links` | `array<table>` | Optional `[[package.metadata.solor.android.deep-links]]` entries generating `ACTION_VIEW` intent filters (see fields below). |
| `gradle` | `table` | Optional `[package.metadata.solor.android.gradle]` block for an app-owned Gradle project (see fields below). Cannot be combined with managed `application-id`, `icon`, `alternate-icons`, `permissions`, `share-mime-types`, or `deep-links`; declare those directly in the app-owned Gradle project. |

### Adaptive icon table (`icon` and `alternate-icons.<name>`)

| Key | Type | Validation and behavior |
| --- | --- | --- |
| `foreground` | `string` | Required foreground layer: package-relative `.png` or XML drawable (`.xml`), or `@drawable/...` / `@mipmap/...` resource reference. |
| `background` | `string` | Required background layer: hex color (`#RGB`, `#ARGB`, `#RRGGBB`, `#AARRGGBB`), package-relative `.png` or XML drawable (`.xml`), or `@color/...` / `@drawable/...` / `@mipmap/...` reference. |
| `monochrome` | `string` | Optional Android 13+ themed icon layer: package-relative `.png` or XML drawable (`.xml`), or `@drawable/...` / `@mipmap/...` reference. |
| `legacy` | `string` | Optional package-relative `.png` fallback written to `mipmap-nodpi/`. Required when targeting `--min-sdk` below `26`. |

### `[[package.metadata.solor.android.deep-links]]`

| Key | Type | Validation and behavior |
| --- | --- | --- |
| `schemes` | `array<string>` | Required list of valid URI schemes (for example `["https"]` or `["myapp"]`). |
| `host` | `string` | Optional hostname, IP address, or wildcard host (`*.example.com`). |
| `port` | `integer` | Optional port (`0..=65535`). |
| `path` | `string` | Optional exact path starting with `/`, no control characters. Mutually exclusive with `path-prefix`. |
| `path-prefix` | `string` | Optional path prefix starting with `/`, no control characters. Mutually exclusive with `path`. |
| `auto-verify` | `bool` | Optional Android App Links `android:autoVerify="true"` flag. |

### `[package.metadata.solor.android.gradle]`

| Key | Type | Validation and behavior |
| --- | --- | --- |
| `project` | `string` | Path to the app-owned Gradle project directory, relative to the package root. |
| `debug-apk` | `string` | Gradle task name that exports the debug APK to `-PsolorArtifact`. |
| `release-apk` | `string` | Gradle task name that exports the release APK to `-PsolorArtifact`. |
| `release-aab` | `string` | Gradle task name that exports the release App Bundle to `-PsolorArtifact`. |
| `min-sdk` | `integer` | Optional positive Android API level passed for Rust NDK target selection. |

```toml
[package.metadata.solor.android]
application-id = "com.example.notes"
permissions = [
  "android.permission.CAMERA",
  { name = "android.permission.BLUETOOTH_SCAN", never-for-location = true },
]
share-mime-types = ["text/plain", "image/*"]

[package.metadata.solor.android.icon]
foreground = "assets/android-icon-fg.png"
background = "#18181B"
monochrome = "assets/android-icon-mono.xml"

[package.metadata.solor.android.alternate-icons.dark]
foreground = "assets/android-icon-dark-fg.png"
background = "#09090B"

[[package.metadata.solor.android.deep-links]]
schemes = ["https"]
host = "notes.example.com"
path-prefix = "/open"
auto-verify = true
```

## iOS metadata (`[package.metadata.solor.ios]`)

Read by `solor run ios` and `solor build ios` when generating `Info.plist`.

| Key | Type | Validation and behavior |
| --- | --- | --- |
| `bundle-id` | `string` | Optional reverse-DNS `CFBundleIdentifier` using ASCII letters, digits, hyphens, and dots. Overridden by `--bundle-id`. |
| `app-name` | `string` | Optional non-empty `CFBundleDisplayName` / `CFBundleName` (defaults to the Cargo target name). |
| `deployment-target` | `string` | Optional `MinimumOSVersion` / `IPHONEOS_DEPLOYMENT_TARGET` such as `"16.0"` (defaults to `"16.0"`). |
| `device-family` | `array` | Optional list of `"iphone"`, `"ipad"`, `1`, or `2` (defaults to `[1, 2]`). |
| `orientations` | `array<string>` | Optional list of `UIInterfaceOrientation*` constants written to `UISupportedInterfaceOrientations` and `UISupportedInterfaceOrientations~ipad`. |
| `background-modes` | `array<string>` | Optional list of lowercase ASCII `UIBackgroundModes` tokens (for example `["audio"]` for background audio playback or `["remote-notification"]`). |
| `url-schemes` | `array<string>` | Optional list of RFC 3986 URL schemes written to `CFBundleURLTypes` / `CFBundleURLSchemes` for custom-scheme deep links (`open_url_requests()`). |

```toml
[package.metadata.solor.ios]
bundle-id = "com.example.notes"
app-name = "Notes"
deployment-target = "16.0"
device-family = ["iphone", "ipad"]
background-modes = ["audio"]
url-schemes = ["notes"]
```

## CLI subcommands and options

| Command | Key flags |
| --- | --- |
| `solor run [desktop\|web\|android\|ios]` | Target selection: `-p`, `--bin`, `--example`, `--manifest-path`, `-F`, `--offline`, `--locked`. Build: `--release`, `--profile`, `--renderer cpu\|gpu` (Web), `--wasm-bindgen`, `--split-pages` (Web). Web: `--port`, `--no-open`. Android: `--device`, `--avd`, `--headless`, `--log`, `--application-id`, `--version-code`, `--app-name`, `--min-sdk`, `--target-sdk`, `--compile-sdk`. iOS: `--sim`, `--device`, `--bundle-id`, `--sign-identity`, `--provisioning-profile`, `--entitlements`, `--log`. |
| `solor build <desktop\|linux\|windows\|macos>` | Target selection flags, `--format`, `--target`, `--release`, `--profile`, `--out-dir`, `--app-name`, `--application-id`, `--icon`. |
| `solor build web` | Same target and build flags (uses `--release` by default when `--profile` is omitted), plus `--out-dir`. |
| `solor build android` | Same target, build, and Android app flags, plus `--abi`, `--format apk\|aab` (`aab` requires `--release`), `--keystore`, `--key-alias`, `--out-dir`. |
| `solor build ios` | Same target and build flags, plus `--format app\|ipa`, `--destination simulator\|device`, `--bundle-id`, `--sign-identity`, `--provisioning-profile`, `--entitlements`, `--out-dir`. |
| `solor doctor [web\|desktop\|linux\|windows\|macos\|android\|ios]` | Target selectors, desktop formats and metadata overrides, `--wasm-bindgen` for Web or `--abi` for Android. Defaults to `web`. |
| `solor android devices` | Lists connected ADB devices and configured AVDs. |
| `solor android start [AVD] [--headless]` | Starts or reuses an AVD and waits for boot. |
| `solor ios devices` | Lists installed iOS Simulator runtimes, available simulators, and connected physical iOS devices. |
| `solor skills list` | Lists embedded Solor agent skills and their bundled files. |
| `solor skills install <PATH> [--skill <NAME>] [--force]` | Installs embedded skills into `<PATH>` (pass `--force` to update an existing installation). |

[CLI entry point](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/lib.rs) · [Desktop packaging](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/desktop.rs) · [Web config](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/web/config.rs) · [Android config](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/android/app_config.rs) · [Android signing](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/android/signing.rs) · [iOS tooling](https://github.com/cradiy/solor/blob/main/crates/cargo-solor/src/ios.rs)
