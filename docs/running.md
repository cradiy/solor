# Run a Solor application

Install the standalone `solor` tool and the `cargo solor` entry point from the
Solor workspace.

```sh
cargo install --path crates/cargo-solor --locked
```

```sh
solor doctor
solor run
solor run web -p solor-gallery
solor run web -p solor-gallery --example web_canvas
```

Run either command from a Cargo project, or point it at one with
`--manifest-path`. The Solor workspace also provides `cargo solor` through a
Cargo alias for development without installation.

The runner reads Cargo's target list. By default it looks for binaries in the
current package or the workspace's default members. It honors Cargo's
`default-run` setting. Use `--package` and `--bin` to select a binary, or
`--example NAME` for a Cargo example such as `examples/NAME.rs` or
`examples/NAME/main.rs`. With no platform argument, an interactive terminal
offers available platform and target combinations. Desktop runs on macOS and
Linux with Wayland. Web availability in the menu is based on Solor
dependencies. The selected program must support the Web target.
Use `--features` to enable optional Cargo features for the selected package.

## Application identity

Declare a shared application ID in the selected Cargo package's `Cargo.toml`.

```toml
[package.metadata.solor]
application-id = "com.example.app"
```

On Linux, `solor run desktop` supplies this ID as the default Wayland
application identifier. A window can supply its own ID through
`WindowOptions::app_id`.

## Android devices

```sh
solor doctor android
solor doctor android --abi arm64-v8a,x86_64
solor android devices
solor android start
solor android start --headless Pixel_API_37
```

These commands also work through `cargo solor`. The standalone tool can run
them outside a Cargo project. SDK discovery uses `ANDROID_HOME`, the former
`ANDROID_SDK_ROOT`, the tools on `PATH`, and the default SDK location for the
host. Install the Android SDK Platform-Tools and Emulator through Android
Studio's SDK Manager, then configure an AVD in Device Manager.

`doctor android` checks the SDK platform, NDK, JDK, Gradle, and installed Rust
targets for a Solor-managed build at the default API levels. It checks the
host ABI by default. Use `--abi` to check the ABIs needed for your devices or
distribution build. ADB and AVD availability are reported separately, so a
build-only machine can pass without device tools. App-owned Gradle projects
set their own Gradle and SDK requirements.

The device list shows ADB connections and configured AVDs. Start selects the
only configured AVD automatically. If there are multiple, pass its name or
select one in an interactive terminal. Start reuses an already running
instance, waits for Android to boot, and prints its ADB serial and preferred
ABI list. The emulator stays running. Pass `--headless` on a host without a
graphical session.

Solor uses an installed Android CLI when available and falls back to the SDK
Emulator. Explicit emulator home settings such as `ANDROID_AVD_HOME` use the
SDK Emulator directly. These commands prepare devices for development.

### Build and run Android apps

Use a normal Cargo binary or example with `#[solor_platform::main]` on its
`main` function. Mount the root with `solor_platform::run_window` just as on
desktop and Web.

```sh
cargo solor build android -p solor-gallery --example web_canvas --abi x86_64
cargo solor run android -p solor-gallery --example web_canvas
solor run android -p solor-gallery --example web_canvas --log
```

`build android` produces a debug APK without a device by default. Use
`--out-dir` to export it. Supported ABIs are `x86_64` and `arm64-v8a`.
`run android` builds for the selected device's ABI, installs the APK, and
launches the app.
Use `--device SERIAL` to select a connected device, or `--avd NAME` to start
or reuse an emulator.

Pass `--log` to stream logcat for the launched Activity's process, including
startup records still in the device log buffer. Solor uses the process name
and UID resolved by Android, including for custom `android:process` settings
and launcher aliases. Press `Ctrl+C` to stop streaming and leave the app open.
Solor waits briefly if the process is still starting. If launch fails or the
process never appears, it checks the device's crash buffer for records matching
the app since this launch.

The build requires JDK 17 or newer, Gradle 9.4.1 or newer, an Android NDK,
the matching Rust target, and an installed compile SDK supported by the
Android Gradle plugin. Gradle can resolve build dependencies on the first
build. Use `--offline` after they are cached. `ANDROID_NDK_HOME`,
`JAVA_HOME`, and `GRADLE_HOME` select tool installations.

Solor-managed `build android` and `run android` require an explicit
[application ID](#application-identity) in `Cargo.toml`. The ID applies to
the package's binaries and examples in both debug and release builds.
Use `application-id` under `[package.metadata.solor.android]` if the Android
package needs its own ID. Pass `--application-id` to override the configured ID
for one invocation.
Both commands also accept `--version-code`, `--app-name`, `--min-sdk`,
`--target-sdk`, and `--compile-sdk`. The default minimum API is 26 and the
default target API is 36. The compile SDK defaults to the lowest installed SDK
that satisfies the target API, the host's API 33 compile-time minimum, and the
host plugin's compatibility range. The NDK linker uses the same minimum API as
the Android manifest.

Solor generates the Cargo and Gradle builds under Cargo's target directory.
Gradle reads the Kotlin host directly from the resolved `solor-android` crate.
The Android host renders a single Solor window on the CPU, sends touch events,
and keeps the mounted UI when its rendering surface is recreated.
System Back consults the window's `set_close_guard` handler, when installed.
On Android 13 and newer, the host registers the handler with Android's Back
dispatcher while the Activity is resumed. A guard that returns false keeps the
window open. Windows without a guard use Android's system Back behavior.
`WindowHandle::state` reports the window as active while the Activity is
resumed, has a rendering surface, and holds window focus. Use `observe_state`
to receive changes on the UI thread. Changes within one event-loop turn are
coalesced.

Read the current foreground state with `solor_platform::app_lifecycle()`.
Use `observe_app_lifecycle()` to receive subsequent changes on the UI thread
when the Activity starts or stops, even when it has no rendering surface.
In Android multi-window, an Activity that stays visible remains in the
foreground while another window has focus. The subscription ends when
dropped or when the Solor window closes.

```rust,ignore
use solor_platform::{AppLifecycle, app_lifecycle, observe_app_lifecycle};

let mut refresh = move |phase| set_refresh_enabled(phase == AppLifecycle::Foreground);
refresh(app_lifecycle()?);
observe_app_lifecycle(refresh)?.bind_to(cx);
```

On Android 11 and newer, `WindowHandle::set_fullscreen(true)` requests immersive
fullscreen. Android hides the status and navigation bars and lets the user
reveal them temporarily by swiping from an edge. Observe `WindowState::fullscreen`
for confirmation. Call `set_fullscreen(false)` to restore the prior system bar
visibility and behavior. The viewport continues to respect the display cutout,
window caption, and on-screen keyboard.
On Android 11 and newer, `WindowHandle::set_system_bar_appearance` sets the
foreground for the status bar and navigation bar independently. The default host
uses dark icons for its light window theme. Choose `SystemBarStyle::Light` or
`Dark` for a known background, or `Automatic` to follow Android's light or dark
appearance. A custom Activity that handles `uiMode` changes should call
`super.onConfigurationChanged` to reapply these styles.
Use `WindowHandle::set_screen_orientation` to request portrait, landscape,
their reversed orientations, or a lock to the current orientation. `Automatic`
returns the choice to Android. The host applies the latest request on the main
Looper and receives viewport changes through the normal surface lifecycle. Android
can ignore fixed orientation requests on large displays or in multi-window mode.
On Android 11 and newer, `WindowHandle::insets` reports the safe area, on-screen
keyboard insets, and host padding in logical pixels. Use `observe_insets` to
receive changes on the UI thread. `WindowInsets::effective()` gives the extra
space to avoid inside the viewport, after accounting for the host padding.
The host applies this padding by default. Use
`WindowOptions::new(title).inset_handling(InsetHandling::Application)` to draw
edge to edge, including under the system bars and display cutouts. In this mode
Solor reports zero host padding. Use the reported insets to position interactive
content inside the safe area and clear of the on-screen keyboard.
Mouse and trackpad input reported as a cursor uses the same pointer events as
desktop, including hover, mouse buttons, drag capture, and two-axis scrolling.
On API 34 and newer, Android's two-finger trackpad scroll gestures are routed
at the cursor position where the gesture started.
The shared cursor styles use Android system pointer icons. Set `cursor(Cursor::None)`
to hide the pointer over an element. The default icon is restored when the pointer
leaves the view or the window loses focus.
Physical keyboard input uses the same `KeyEvent` and shortcut handling as
desktop windows, including key releases, modifiers, and held-key repeat.

Call `WindowHandle::perform_haptic_feedback` from an interaction in the focused
window. Android uses system touch feedback and honors the user's settings without
requiring the `VIBRATE` permission. Long-press feedback is available throughout
the supported Android range. Confirmation, rejection, and gesture feedback
require API 30. Selection feedback requires API 34. The return value reports
whether the host accepted the request.

`WindowHandle::prefers_reduced_motion` reports whether Android's animator
duration scale is zero. Use `observe_reduced_motion` to update the application's
animations when this preference changes. Android is observed while the Activity
is resumed, and the preference is refreshed when the Activity resumes.

Tapping a focused text input opens the system keyboard. The Android input
connection edits the same `TextInputState` used on desktop, including
composition, text selection, surrounding text, and Unicode-aware deletion.
On API 30 and newer, new connections give Android an initial snapshot of the
text around the selection. Android trims this snapshot for the input method.
Selections larger than Android's snapshot capacity remain available through
the regular input connection queries.
On API 33 and newer, changes to committed text outside the input method's
editing commands invalidate its editing context. Android can then request
a fresh snapshot of the visible text, selection, and composition.
On API 34 and newer, the input method can replace a specified range with a
suggestion. A successful replacement finishes composition and applies the
requested cursor position in the same edit.
The viewport resizes when the keyboard opens. On API 29 and newer, input methods
can request one-time or monitored updates for the insertion point. On API 33 and
newer they can also request editor bounds. These use the last submitted Solor
frame and include the selection and composing text.
Tapping text reveals a draggable insertion handle. Long-pressing selects a word
and reveals two draggable selection handles. Long-pressing the editor or tapping
the insertion handle opens Android's floating edit menu. Cut, copy, paste, and
select all operate on the focused text input using the system clipboard. The menu
follows the selection and hides while a handle is being dragged. The menu and
handles dismiss when the editor loses focus or the input method starts editing.
Back dismisses an open menu. On API 29 and newer, dragging a handle shows
Android's magnifier at the moving endpoint while it is visible.
Dragging a handle to a vertical scroll viewport edge reveals clipped lines of
the same editor and moves the selected endpoint as they come into view.
Dragging to a horizontal edge of a clipped input styled with `WhiteSpace::Pre`
reveals more text while the opposite selection endpoint stays fixed.
On API 29 and newer it reads the device's system font catalog. On API 31 and
newer the default sans-serif face comes from Android's text shaper. Earlier
versions resolve the default from the legacy system font configuration when
available. Solor's text engine selects fallback glyphs from the available
fonts.

Use [the clipboard API](component-api.md#clipboard) for plain-text copy and
paste. Await `solor_platform::open_url` on the UI thread to open an HTTP or
HTTPS link in the Android app selected by the system. An unavailable handler
returns an error.

Use `solor_platform::pick_file` or `pick_files` on the UI thread to receive
read-only document handles from Android's system picker. These handles expose
a content URI, optional metadata, and sequential reads through `solor-io`.
One picker can be open at a time. Cancelling returns no selection. Android
filters using MIME types when it can map every requested extension and
controls the picker labels and starting location. Use the handle while the
temporary document grant is valid, or persist the selected document with
`FileHandle::persist` if the provider offers persistent access.

An element with `on_drop_files` can receive read-only content URI handles from
other Android apps. Use `on_file_drop_hover` to highlight the drop target.
Android exposes the drag payload at release, so the hover can also appear for
items that do not contain a file. Android keeps temporary drop grants until the
receiving Activity is destroyed.
Use `FileHandle::persist` when the source offers a persistable grant.

Use `solor_platform::pick_file_for_edit` to select an existing document for
in-place writing. Document providers control write support and whether a grant
can be retained in a bookmark.

Use `solor_platform::pick_save_file` to create a document through Android's
system picker, or `export_file` to create it and write bytes in one call.
The picker grants access to that document. See [file I/O](file-io.md) for
writing and bookmark behavior.

Use `solor_platform::pick_directory` to select a read-only document tree.
The resulting `LocationHandle` lists children and opens files by relative
path. Persist the directory handle to retain tree access when offered.
Use `pick_directory_for_edit` for a read/write tree grant and to create
directories and files or edit supported documents within the tree.

#### Android memory and thermal events

Use `solor_platform::observe_memory_trim()` to receive system requests
to release rebuildable allocations. `UiHidden` is suitable for releasing
resources used only by the on-screen UI, and `Background` for shrinking
rebuildable caches. Android can deliver these requests while the Activity
is stopped. The same request can arrive more than once.
[Android memory levels](https://developer.android.com/reference/android/content/ComponentCallbacks2)

Read the current thermal state with `thermal_state()` and use
`observe_thermal_state()` for subsequent changes in severity. Both require
Android API 29 or newer and an available thermal status service. Neither
observer requires a Manifest permission.

Both callbacks run on the UI thread. Keep the returned subscriptions or
use `.bind_to(cx)` to keep them with the current component.

#### App-owned Android code and resources

The selected Cargo package can contain `android/kotlin/` and `android/res/`.
Gradle compiles the package's Kotlin alongside the Solor host and packages
its Android resources. The package can configure its launcher and
permissions in its own `Cargo.toml`.

```toml
[package.metadata.solor.android]
icon = "@mipmap/ic_launcher"
activity = "com.example.app.MainActivity"
permissions = ["android.permission.INTERNET"]
```

`icon` can also be a PNG path relative to the package, such as
`"assets/icon.png"`. Resource references can use adaptive launcher icons in
`android/res/mipmap-anydpi-v26/`. Permissions go into the application
Manifest. A permission can include an API ceiling, for example
`{ name = "android.permission.READ_EXTERNAL_STORAGE", max-sdk = 28 }`.
When the user invokes a capability that needs a runtime permission, use
`solor_platform::android::permission_status` to check the installed grant and
`request_permissions` to show the system prompt from a foreground UI task.
Declare every requested permission in the Manifest, including permissions
requested together, such as fine and coarse location.

~~~rust
#[cfg(target_os = "android")]
use solor_platform::android::{PermissionStatus, request_permissions};

#[cfg(target_os = "android")]
async fn request_location() -> anyhow::Result<Option<Vec<PermissionStatus>>> {
    request_permissions(&[
        "android.permission.ACCESS_COARSE_LOCATION",
        "android.permission.ACCESS_FINE_LOCATION",
    ]).await
}
~~~

Results follow the request order and include Android's rationale hint for
denied permissions. A false hint also occurs before the first request.
An interrupted prompt returns `None`. Activity destruction ends a pending
request with an error. Android allows one permission prompt at a time.
Dropping the Rust future discards its result while Android completes the
prompt. Use the relevant Android settings flow for special access permissions.

An app can add native behaviors in an Activity subclass. Keep the superclass
lifecycle calls so Solor can mount and release the Rust window.

```kotlin
package com.example.app

import android.view.HapticFeedbackConstants
import dev.solor.android.SolorActivity

class MainActivity : SolorActivity() {
    fun hapticTick(): Boolean =
        window.decorView.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
}
```

Call the application-owned method through the Activity's JNI context on the
Solor UI thread.

```rust
#[cfg(target_os = "android")]
fn haptic_tick() -> anyhow::Result<bool> {
    solor_platform::android::with_activity(|env, activity| {
        Ok(env.call_method(activity, "hapticTick", "()Z", &[])?.z()?)
    })
}
```

For Kotlin-to-Rust callbacks, declare an `external` method on an
application-owned Kotlin class and register its Rust implementation with
JNI inside `with_activity` before Kotlin invokes it. JNI local references
belong to the callback passed to `with_activity`.
The application ID is sufficient to use the default host without custom Kotlin
or Android resources.

#### App-owned Gradle projects

Opt in from the application package's `Cargo.toml` when the app owns its
Gradle project, Manifest, SDK settings, Kotlin code, dependencies, and signing.
Set the application ID in the Gradle module's `defaultConfig.applicationId`.

```toml
[package.metadata.solor.android.gradle]
project = "android"
min-sdk = 26
debug-apk = ":app:exportSolorDebug"
release-apk = ":app:exportSolorReleaseApk"
release-aab = ":app:exportSolorReleaseBundle"
```

Paths are relative to the Cargo package. `project` defaults to `android`.
Set the tasks for the formats your project exports. In this mode,
`run android` requests the debug APK by default and `run android --release`
requests the release APK. Supply an installable, signed APK for either
command. Solor runs the project's Gradle Wrapper when present and otherwise
uses `GRADLE_HOME` or `PATH`.

Solor compiles the selected Rust target and passes these Gradle properties.

| Property | Value |
| --- | --- |
| `solorLibraries` | JNI directory containing each ABI's `libsolor_app.so` |
| `solorAbis` | Comma-separated list of the compiled ABIs |
| `solorMinSdk` | Minimum API level used by the Rust linker |
| `solorNdk` | NDK used to build the Rust library |
| `solorHost` | Android host directory with the Solor Kotlin sources |
| `solorVideo` | Whether the resolved Android host enables video |
| `solorArtifact` | Fresh absolute path where the task writes one APK or AAB |

Add `solorLibraries` to the application's `jniLibs` source set. Match the
variant's minimum SDK to `solorMinSdk`. The optional CLI `--min-sdk`
overrides the configured Rust minimum. To use Solor's Activity and JNI bridge,
include the Kotlin directory at `solorHost/src/main/kotlin` and reference
`dev.solor.android.SolorActivity` or a subclass in the app's Manifest.
Include the Kotlin playback sources selected by `solorVideo`. For video builds,
enable AndroidX and resolve the Media3 dependency from Google's Maven repository.
Enable `android:enableOnBackInvokedCallback="true"` on the hosting Activity
to deliver system Back to its close guard on Android 13 and newer.
When overriding `onRequestPermissionsResult` in a Solor Activity subclass,
call the superclass for permission results owned by Solor. Solor uses
request codes above `0x4000_0000` for runtime permissions.

For example, a module with a standard debug APK output can define:

```kotlin
val solorLibraries = providers.gradleProperty("solorLibraries")
val solorHost = providers.gradleProperty("solorHost")
val solorArtifact = providers.gradleProperty("solorArtifact")
val solorVideo = providers.gradleProperty("solorVideo").map(String::toBoolean).orElse(false)

android {
    sourceSets.getByName("main") {
        solorLibraries.orNull?.let { jniLibs.directories.add(it) }
        solorHost.orNull?.let {
            val host = file(it)
            val playback = if (solorVideo.get()) "video" else "audioOnly"
            kotlin.directories.add(host.resolve("src/main/kotlin").path)
            kotlin.directories.add(host.resolve("src/$playback/kotlin").path)
        }
    }
}

dependencies {
    if (solorVideo.get()) implementation("androidx.media3:media3-exoplayer:1.9.0")
}

tasks.register("exportSolorDebug") {
    dependsOn("assembleDebug")
    val apk = layout.buildDirectory.file("outputs/apk/debug/app-debug.apk")
    doLast {
        apk.get().asFile.copyTo(file(solorArtifact.get()), overwrite = true)
    }
}
```

The export task must write its artifact on each invocation. For split APK
builds, export an APK that can be installed on its own. Solor reads the app
ID and launcher Activity from the exported APK before installing it.
`package.metadata.solor.android.activity` can select an explicit launch
component. The Gradle project controls its own signing and packaging.

#### Android distribution builds

```sh
cargo solor build android --release -p solor-gallery --out-dir dist
cargo solor build android --release --format aab -p solor-gallery \
  --version-code 2 \
  --keystore /path/to/upload-key.jks --key-alias upload --out-dir dist
```

`--release` uses Cargo's release profile and Android's release variant. It
packages both `arm64-v8a` and `x86_64` by default. Use `--abi` for a subset.
`--format aab` builds an Android App Bundle. APK is the default format.

Use your app's permanent Android identifier in `Cargo.toml` for distribution.
Increase `--version-code` with each release. The user-visible version comes
from the Cargo package version.

Without a keystore, release artifacts are unsigned. To sign, pass `--keystore`
and `--key-alias`. Supply the keystore password through
`SOLOR_ANDROID_STORE_PASSWORD` and, if different, the key password through
`SOLOR_ANDROID_KEY_PASSWORD`. APK signing requires SDK Build-Tools. App
Bundle signing uses the selected JDK.

#### Android system sharing

Enable the `sharing` feature on `solor-platform` and call
`share(ShareOptions)` or `open_file_with_system(&file)` from a UI task.
`ShareOptions` accepts plain text or a URL, one or more files, and an
optional share sheet title.

```rust,ignore
use solor_platform::{share, ShareOptions};

share(ShareOptions {
    text: Some("See the attached document".into()),
    files: vec![file.clone()],
    ..ShareOptions::default()
}).await?;
```

Use Android document handles or files in `SystemLocation::AppData` or
`SystemLocation::Cache`. Files are served in place with temporary read-only
URI grants. Finish writing first and keep the files available while the
receiving application uses them. Success reports that Android opened the share
sheet or launched an installed handler.

Solor-managed builds add the provider from the resolved Cargo feature.
An app-owned Gradle project using the Solor host declares this provider
inside its manifest's `application` element:

```xml
<provider
    android:name="dev.solor.android.ShareFileProvider"
    android:authorities="${applicationId}.solor.share"
    android:exported="false"
    android:grantUriPermissions="true" />
```

To receive shares, opt into the MIME types your application handles in its
`Cargo.toml`:

```toml
[package.metadata.solor.android]
share-mime-types = ["text/plain", "image/*"]
```

The `sharing` Cargo feature is required. Solor adds `SEND` and
`SEND_MULTIPLE` filters to the selected Activity for these types. With an
app-owned Gradle project, add the corresponding filters to your own
`AndroidManifest.xml`. An Activity that extends `SolorActivity` should call
`super.onNewIntent(intent)` when overriding `onNewIntent`.

Open `incoming_shares()` from a UI task that lives as long as the window.
The reader receives shares in order, including the share that launched the
Activity. `mime_type` is a hint supplied by the sender. Files use read-only
`FileHandle`s backed by Android URI grants. Copy the file into an
app-owned directory to keep it after the grant expires.

```rust,ignore
cx.spawn(|_| async move {
    let mut shares = solor_platform::incoming_shares()?;
    while let Some(share) = shares.next().await {
        match share {
            Ok(share) => import_share(share).await?,
            Err(error) => log::warn!("Unable to receive share: {error:#}"),
        }
    }
    Ok(())
});
```

#### Android deep links

Declare the URLs your app handles in `Cargo.toml`. Solor generates a
separate `VIEW` intent filter for each entry on the configured Activity.

```toml
[[package.metadata.solor.android.deep-links]]
schemes = ["solor-gallery"]
host = "open"

[[package.metadata.solor.android.deep-links]]
schemes = ["http", "https"]
host = "gallery.example.com"
path-prefix = "/gallery/"
auto-verify = true
```

Use `path` for an exact path or `path-prefix` for a prefix. A port or path
requires a host. For verified Android App Links, use `auto-verify = true`
with HTTP and HTTPS and publish a Digital Asset Links file for the
application's package name and signing certificate.
[Digital Asset Links setup](https://developer.android.com/training/app-links/configure-assetlinks)

In an app-owned Gradle project, define the filters in your
`AndroidManifest.xml` and call `super.onNewIntent(intent)` if you override it.

Read requests from a task that lives as long as your window. Android sends
the original URL string, including its query and fragment. The reader also
receives the URL that launched the Activity. Validate and route the URL in
your app before acting on its contents.

```rust,ignore
cx.spawn(|_| async move {
    let mut requests = solor_platform::open_url_requests()?;
    while let Some(url) = requests.next().await {
        route_url(&url)?;
    }
    Ok(())
});
```

#### Android Bluetooth LE

Enable `solor-platform/bluetooth-le` to use BLE from the
`solor_platform::bluetooth` module. Solor-managed builds declare the scan,
connect and location permissions used by Android. Call `authorize_scan()`
from a user action. When your application can assert that its BLE scans
never derive physical location, opt in explicitly:

```toml
[package.metadata.solor.android]
permissions = [
    { name = "android.permission.BLUETOOTH_SCAN", never-for-location = true },
    { name = "android.permission.ACCESS_COARSE_LOCATION", max-sdk = 30 },
    { name = "android.permission.ACCESS_FINE_LOCATION", max-sdk = 30 },
]
```

Android may filter some advertisements with this option. On Android 12 and
newer, `authorize_scan()` checks the installed declaration to determine
whether to request location access. App-owned projects declare the same
permissions and policy in their Manifest.
[Android Bluetooth permissions](https://developer.android.com/develop/connectivity/bluetooth/bt-permissions)

`scan(duration, service_uuid)` returns one result per address when the
caller-specified duration expires. Dropping the scan future stops the scan.
`connect(&address)` connects and discovers services before returning the
connection. Use its characteristic handles to read, write, or enable
notifications. Each connection runs one GATT operation at a time. If a
read or write future is cancelled, Android still reports completion of the
operation before the connection accepts another.

Open a notification reader with `notifications(capacity)` before enabling
the characteristic with `set_notifications(&characteristic, true)`. Choose
the buffer capacity to suit the device's event rate. The reader reports an
overflow after delivering its buffered values. Disable notifications
explicitly or drop the connection to release its subscriptions.

#### Android USB Host

Enable `solor-platform/usb-host` and use the `solor_platform::usb` module.
Solor-managed builds declare USB host hardware as optional. An app-owned
project can set its own hardware requirement and configure which devices
should launch the application when connected.

`devices()` lists attached devices. `observe_devices()` also delivers
snapshots after plug and unplug events. An attachment ID applies to a
single insertion, and disconnecting invalidates its handles. Ask for a
device grant with `UsbDevice::request_permission().await` before opening it.
Android grants access per device. USB cameras can also require the app's
camera permission.
[Android USB Host](https://developer.android.com/develop/connectivity/usb/host)

An open connection supports selecting configurations, claiming interfaces
with alternate settings, and sending bulk or control transfers. Bulk
transfers require a claimed interface. Set `force` when claiming only if
your application intends to detach an existing kernel driver.
Transfers run on I/O workers and take a caller-specified positive timeout.
Cancelling the Rust future does not interrupt a transfer already dispatched
to Android. The connection rejects another operation until that transfer
finishes. On disconnect or drop, Solor closes the native handle after any
in-flight operation ends. A successful transfer may return fewer bytes
than requested.

## Logging

Call `solor_platform::init_logging` before starting the UI to choose a log
level and capture startup records. The same code writes to stderr on desktop,
to DevTools Console on Web, and to Android logcat under the `Solor` tag.

```rust
solor_platform::init_logging(log::LevelFilter::Debug)?;
log::debug!("Starting the application");
```

The initializer returns an error if a logger is already installed and leaves
that logger's filter intact. The Web host installs a default logger on mount
if the application has not installed one. It enables `Debug` and above in
development builds and `Info` and above in release builds. Enable Verbose in
DevTools Console to see debug and trace output.

## Web

Call `solor_platform::run_window` from an ordinary Rust `fn main()` to mount
the same root on desktop and in the browser.

```rust
fn main() -> anyhow::Result<()> {
    let root = solor::component(|_| solor::div());
    solor_platform::run_window(
        solor_platform::WindowOptions::new("My App"),
        solor::Ui::new(),
        root,
    )
}
```

`current_platform()` and its `run_window` method also work on both targets.
Use `SystemPlatform::run_window_with` to construct the root with a
`WindowHandle` on desktop and Web. `WindowOptions` sets the initial title.
Call `handle.set_title("My App — Settings")?` from the root factory or an
event handler to update the desktop window title or browser tab title.
Closing the handle on Web unmounts the view and leaves the tab open.
The browser uses the background from `WindowOptions` and CSS controls the size
of the single canvas. Parented and modal windows require a desktop host.

Enable `solor-platform`'s `gpu` feature to prefer WebGPU in the browser.
The Gallery enables this feature for Web. `run_window` initializes WebGPU
asynchronously, then renders directly into the canvas. If initialization fails
before the canvas is bound, it logs the reason and starts the CPU renderer.
Use `WindowOptions::renderer(Renderer::Cpu)` to select CPU explicitly. If the
GPU device is lost after startup, reload the page to initialize it again.
WebGPU requires a secure context, such as HTTPS or the runner's loopback URL.

For CPU-only Web builds, enable `solor-platform`'s `shader` feature to use WGSL
fills. WebGPU builds also include this CPU support for fallback. The CPU
renderer uses its portable WGSL subset and runs shader sampling on the browser
thread.

For a runner session, `--renderer` selects Web and overrides the application's
renderer preference at startup. The GPU option requires the `solor-platform`
`gpu` feature and falls back to CPU when WebGPU is unavailable or the browser
provides a software-only adapter.
Check DevTools Console for the renderer in use.

```sh
solor run web -p solor-gallery --renderer cpu
solor run web -p solor-gallery --renderer gpu
```

The runner builds the target, generates JavaScript and a page with a
full-viewport canvas, and serves them on `127.0.0.1`. The default port is 8000.
If the preferred port is occupied, the kernel assigns a free one. `--port`
changes the preferred port and `--no-open` keeps the browser closed. The
runner prints the actual URL and cleans up the temporary site on Ctrl+C.
The default Web development build optimizes `solor-render-cpu` at level 3
while retaining the project's development settings for the rest of the
build. Run with `--profile dev` to use the project's development profile as
configured, or `--release` for a release build.

Run `solor doctor web` to check the Rust `wasm32-unknown-unknown` target
and the `wasm-bindgen` CLI version resolved by Cargo. The command prints the
installation command for a missing or incompatible tool. `--wasm-bindgen`
checks or runs a CLI at a specific path. `--offline` uses cached Cargo packages
and `--locked` requires the Cargo lockfile to stay unchanged.

### Web distribution

```sh
solor build web -p solor-gallery --out-dir dist
solor build web -p solor-gallery --example web_canvas
```

Build accepts the same Cargo targets, features, and Web renderer options as
`run web`. It uses Cargo's release profile by default. Use `--profile` to
select another profile. The default output is
`target/solor/dist/<package>/<bin|example>/<target>` under Cargo's target
directory. `--out-dir` sets a path relative to the current directory or an
absolute path. Use a dedicated directory for generated files. Solor accepts
an empty directory or a directory marked by a previous Solor build. A
successful rebuild replaces the entire directory.

Publish the entire output directory to a static web host. It contains the
generated `index.html`, JavaScript bindings, WebAssembly, and any generated
JavaScript snippets. Serve WebAssembly files as `application/wasm` and use
HTTPS when publishing with WebGPU. The generated page uses relative URLs,
so the site can be hosted at the domain root or in a subdirectory.

### Split pages

Mark a synchronous page factory with `#[solor::lazy_page]`. It can return
any `IntoElement` and accept concrete owned arguments, including signals
from the application. Mount the resulting `LazyPage` as an ordinary child.

```rust,ignore
#[solor::lazy_page]
fn settings(title: solor::Signal<solor::SharedString>) -> impl solor::IntoElement {
    solor::div().child(solor::text(title))
}

let view = solor::div().child_when(open, move || settings(title));
```

The function name is the page key. Use `#[solor::lazy_page(settings)]` to
set it explicitly. Choose distinct keys within each application.

```sh
solor build web -p solor-gallery --split-pages --out-dir dist
solor run web -p solor-gallery --split-pages
```

Solor selects the splitting feature on the package's direct Solor
dependency. The command also accepts ordinary Cargo example targets and
uses the same wasm-bindgen CLI as a regular Web build. A Web target that
already enables Solor's `web-split` Cargo feature can omit `--split-pages`.
On desktop and in standard Web builds, the factory runs immediately when
the page mounts.

With splitting enabled, JavaScript and Wasm share a content-addressed
directory so the page modules match the main module's Rust layout. Deploy
the entire output together, including its versioned directory. The first
attachment downloads the page and its shared dependencies. Later visits
reuse loaded modules within that browser document. Solor shows loading and
retry controls and cancels a pending mount when the user leaves the page.
Use `LazyPage::loading` and `LazyPage::on_load_error` for custom content.
Await a `LazyPage` directly to get `anyhow::Result<AnyElement>` for manual
mounting.

### Page navigation

Read the initial page identifier with `WindowHandle::current_route()` and
select an application default when it is absent or unknown. When handling a
page selection, call `push_route("markets")` and update the selected page.
Use `on_route_changed(cx, ...)` to update the selection when the browser
traverses history or the fragment changes. Its callback runs in the UI's
foreground task scope. Desktop hosts have no URL routes and page selection
uses the same application code.

Web routes use a fragment such as `#/markets` and preserve the deployment
path and query string. The fragment supports direct links and refresh on a
static host without rewrite rules. Gallery uses this behavior with or
without deferred Wasm page modules.

## Browser host

`run_window` retains the mounted view for the lifetime of the page. For an existing
web page with its own canvas, use `solor_platform::WebView::mount(canvas, ui,
root)` and keep the returned handle while the view is active. Set the canvas
size through CSS. The host renders at the browser device scale,
forwards mouse, pen and touch events, and responds to canvas resizing. Ready
foreground tasks run on the browser's main thread independently of animation
frames. Changes that require drawing request a frame. The canvas participates
in browser focus and forwards keys to Solor while focused. Tab traverses Solor
controls and returns to normal browser navigation at either end. Wheel and
trackpad scrolling use Solor's scroll containers. The browser retains its
default action for unconsumed scrolls and Control-modified zoom gestures.
Solor cursor styles apply to the
canvas under the mouse and follow the presented content. Leaving the canvas
restores its previous cursor style. Dropping an owned view detaches handlers,
restores the canvas cursor, and cancels frames and redraw timers.

Await `solor_platform::open_url` to open an absolute HTTP or HTTPS URL.
Desktop delegates to the default browser through the Linux desktop portal or
macOS AppKit. On Web, start the task from a click or key handler so that it
can open a new tab during user activation. The method reports malformed URLs
and launch failures, including a browser blocking the new tab.

A default `Ui::new()` uses browser fonts on the Web. Text without an explicit
family inherits the canvas's computed CSS font family when the view mounts.
Use `Fonts::system()`, `Fonts::add_font`, and `Ui::with_fonts` to [mix browser
and embedded fonts](component-api.md#fonts) in the same view. A paragraph that
selects a registered family uses byte-backed shaping, including custom OpenType
features. Its glyph fallbacks come from the byte-backed collection. Paragraphs
that use browser fonts use the browser's font matching and fallbacks.

To make embedded bytes available to both shaping paths, await
`solor_platform::register_font(&mut fonts, bytes)` before creating the UI.
It registers the bytes in the collection and, on Web, loads a regular face
into the document for browser-shaped paragraphs' `.font_fallbacks(...)`.
Load CSS web fonts before mounting the view.

Use `solor_platform::pick_files` and `on_drop_files` to receive the same
file handle type on desktop and Web. Use `solor_platform::pick_directory`
to list and open files relative to a user-selected directory. Use
`pick_file_for_edit`, `pick_directory_for_edit`, or `pick_save_file` when
the application needs a writable selection. See [File I/O](file-io.md).

On Web, `WindowHandle::state` reports whether the document is visible and
focused and whether it has a Fullscreen API element. Subscribe with
`observe_state` to follow changes. Browser window maximization is unavailable.

With Solor's `network` feature, `solor build web` and `solor run web` package
a decoder for remote images. The first remote image starts a Web Worker and
the existing `image(url)` API shares it across requests. The Worker preserves
the enabled image formats, orientation, alpha and animation. The browser
loads the decoder on demand from the exported site. Custom hosts without the
decoder assets and browsers that cannot start the Worker decode on the main
thread.

On a secure page, [the clipboard API](component-api.md#clipboard) supports
plain-text reads and writes initiated by an application. The browser controls
permission and may deny the request. The host also routes browser copy, cut,
and paste events directly to the focused Solor text field. Gallery's Typography
specimen handles typing and selection through its keyboard bindings. A native
browser input anchored to the Solor caret delivers composition updates and
commits to the currently focused editor. The view keeps one input proxy and
clears its composition state when the editor session changes. Accessibility
requires further host support.

The Gallery `web_canvas` example exercises pointer input and an asynchronous
signal update.

## Audio

```sh
cargo solor run web -p solor-gallery --features media
cargo solor run android -p solor-gallery --features media
```

Open **Files → Audio** to choose a local audio file. Web and
`solor run desktop -p solor-gallery --features media` also play HTTP(S) URLs
from the clipboard.

Pass the `FileHandle` returned by `solor_platform::pick_file` directly to
`solor_media::AudioPlayer::open`. Construct the player with
`solor_media_backend::SystemAudioBackend` on each target. The Web backend
keeps the selected file available to the browser decoder for the session's
lifetime. The browser controls supported formats, buffering, and network
requests. Browser audio requests accept HTTP(S) URLs without custom headers.
If automatic playback is blocked, click **Play**. Sample the current position
with `AudioPlayer::timeline`.

On Android, the system decoder opens document handles and app-readable file
paths directly. Playback requires API 26 or newer and pauses when Android
withdraws audio focus. Foreground-only playback also pauses when the Activity
stops. The Activity releases its audio sessions when destroyed.
The Android backend reads title, artist, album, and embedded artwork from
local audio in the background. Supported tags and artwork depend on the
Android media extractor for the file's format.

Use the Gallery speed controls or `AudioPlayer::set_playback_rate` to
change playback speed. Android preserves pitch and applies changes made
while paused on the next play. Each new source opens at normal speed.

Pass encoded PNG or JPEG bytes or an image URL to
`AudioPlayer::open_with_artwork` or `AudioPlayer::set_artwork` to publish a
cover for the selected track.
When loading a cover asynchronously, pass the opening's snapshot to
`set_artwork_if_current` so the cover stays with the selected track.

Enable `solor-media`'s `system-controls` feature and run
`system_controls::publish` for the life of the player. Android publishes a
media session and a playback notification with transport controls. Android
displays title, artist, album, duration and available cover data. Cover images
can be encoded bytes or app-readable `content:` and `file:` URLs. A media
notification does not require the general notification permission. Tap the
notification to reopen the app after the Activity stops. Solor-managed builds
merge the notification receiver only when the compiled host enables the
`system-controls` Cargo feature. An app-owned Android
project using the Solor host declares `dev.solor.android.MediaNotificationReceiver`
as a non-exported receiver.

Enable the `solor-media/background-playback` feature to keep the active
local audio session playing when the Activity goes into the background or
the screen locks. The foreground service uses the published media session
and notification. Pausing, stopping, finishing the track, or closing the
Activity releases the service. A paused notification stays available to
resume the current track. To try it in Gallery, run
`cargo solor run android -p solor-gallery --features background-playback`.
Solor-managed builds add the service and its permissions with the feature.
An app-owned Gradle build declares `dev.solor.android.MediaPlaybackService`
as a non-exported `mediaPlayback` foreground service with the
`android.permission.FOREGROUND_SERVICE` and
`android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK` permissions.

Linux uses MPRIS and Web uses the browser's Media Session API. One Solor media
session can publish per browser document. Web uses the same Symphonia tag
parser as desktop for local audio files, fetching blocks on demand. For M4A it
seeks over media data to locate the movie box. WAV tags are read from RIFF
INFO and ID3 chunks. Pass artwork explicitly for streams.

### Android audio outputs

Enable `solor-platform/audio-routing` to use Android system audio routing
on API 30 or newer. Read the initial output list and subsequent updates
with `observe_audio_outputs()`. Each device reports its current selection
state. Call `request_audio_output(&id)` to ask Android to switch and follow
the updates to confirm the selection or read `failed_output` if it fails.

On Android 12 or newer, Bluetooth routes may require Nearby devices
authorization. Call `authorize_audio_outputs()` from a user action when
`bluetooth_permission_required` is true. Solor-managed builds add
`BLUETOOTH_CONNECT` and `BLUETOOTH_SCAN` through the Cargo feature.
App-owned Gradle projects declare both permissions in their Manifest.

The Gallery's `media` feature includes an audio output selector on Android.

## Video

```sh
cargo solor run web -p solor-gallery --example video --features video
cargo solor run android -p solor-gallery --example video --features video
```

Open a local video from the player toolbar. The player displays a frame while
paused and supports playback, volume and timeline scrubbing. Applications use
the same `VideoPlayer` and `SystemVideoBackend` interfaces as on Linux. Use
`FileHandle` for selected files. Web also supports HTTP(S) URLs. Cross-origin
servers must allow CORS so Solor can read the decoded pixels.

On Android, Media3 ExoPlayer opens local paths and document handles and
plays video and audio on the same clock. Solor-managed builds resolve the
Media3 dependency when the Android video feature is enabled. During playback, opaque
rectangular video views can use an Android compositor surface under the
Solor UI. The decoder writes directly to this surface while Solor paints
controls and captions above it. Rounded, cropped and filtered video views use
the CPU composition path. The compositor can retain the last displayed frame
on pause. Initial previews and paused seeks use the platform frame extractor.
Android video provides playback, seeking, volume and speed
controls. Frame stepping and track selection are available on targets that
implement those commands.

On Web, the browser decodes video and audio on its media clock. Solor retains
browser video frames when WebCodecs is available. WebGPU uploads them without
reading RGBA pixels into Wasm, with browser canvas conversion for YUV frames.
On the CPU renderer, opaque rectangular `VideoPlayer` views can display the
browser's video element behind the Solor canvas. Solor draws controls and
overlays in paint order. Rounded clips, filtered composition and translucent
video use the canvas pixel path, with readback at the displayed size when the
video is scaled down. Frame stepping advances to the next frame
presented to the player. Embedded subtitle and audio track selection are
available through the Linux backend.

With system controls enabled, a local file's embedded cover is used when the
metadata reader exposes one. Automatic artwork falls back to a thumbnail
from the first decoded frame, including for HTTP(S) video on supported targets.
