# iOS and iPadOS applications

Solor runs on iOS and iPadOS through `solor-ios` (UIKit, Core Animation, and optional Metal via `wgpu`). Use `#[solor_platform::main]` with `run_window` or `run_window_with`. Do not call desktop `current_platform()?.run(...)` on iOS.

## Insets, system bars, and orientation

- `WindowHandle::insets()` reports UIKit safe area insets and software keyboard overlap (`WindowInsets.ime.bottom`). Bind layout padding to `window.observe_insets(...)` for full-bleed views.
- Use `window.set_system_bar_appearance(...)` for status bar contrast (`SystemBarStyle::Light` renders light icons on a dark surface) and `window.set_screen_orientation(...)` to request orientation updates through `UIWindowSceneGeometryPreferencesIOS`.
- `window.display()` returns physical-pixel `DisplayInfo` (`bounds`, safe-area `work_area`, `scale_factor`, and ProMotion `refresh_rate_hz`). `window.accent_color()` and `window.observe_accent_color(...)` follow the view's resolved `tintColor`.

## Input, gestures, and iPad support

- **Touch, IME, and haptics**: Multi-touch and Apple Pencil events forward hardware `UITouch` timestamps. Focused editors drive the software keyboard and CJK marked text through `UITextInput` / `UIKeyInput`. Call `window.perform_haptic_feedback(...)` for selection, impact, and notification haptics.
- **Back gestures**: `solor-ios` attaches `UIScreenEdgePanGestureRecognizer` on the left screen edge only, enabled while `handles_back()` is true. In-content swipe-back is opt-in per `NavigationStack` via `.drag_back(PageDrag::Right)` (or another `PageDrag` direction). Right-edge touches are never intercepted by the system back recognizer and can be handled directly via `Node::on_touch_pan`.
- **iPad hardware keyboard and pointer**: External keyboards route through `pressesBegan:`/`pressesEnded:` with `uses_command_modifier() == true` (`Cmd` for primary shortcuts, `Option` for word movement). Trackpad/mouse hover, two-finger scroll, pinch, `UIPointerInteraction` cursor updates, and `UIDropInteraction` external file drops are active automatically.

## Native `UIView` embedding

Use `solor_platform::ios::{native_view, NativeView}` to mount a native `UIView` (such as `WKWebView` or `MKMapView`) above the Solor surface, anchored and clipped by a Solor element:

```rust
#[cfg(target_os = "ios")]
fn embedded_map(cx: &mut solor::Context<'_>) -> anyhow::Result<solor::Div> {
    use solor::{Styled, div, px};
    use solor_platform::ios::native_view;

    let native = native_view(cx, |mtm| {
        let view = objc2_ui_kit::UIView::init(mtm.alloc());
        Ok(view)
    })?;
    Ok(div().w_full().h(px(280.)).track_anchor(native.anchor()))
}
```

`NativeView::with_view` accesses the child `&UIView` on the main thread while mounted. Unmounting the owning component automatically removes the view from its superview. Solor shaders and sibling stacking do not cross the native view boundary.

## Scene state restoration

Use `solor_platform::ios::{take_saved_state, on_save_state}` to persist small serialized values across UIKit `UIScene` suspension and relaunch (`UISceneSession.stateRestorationActivity` / `stateRestorationActivityForScene:`):

- `take_saved_state(key)` consumes a restored byte slice once. Unclaimed keys survive into the next restoration snapshot.
- `on_save_state(key, |cx| ...)` registers one synchronous main-thread provider per key (duplicate keys return an error) and unregisters when the returned `WindowSubscription` drops or its bound component unmounts.

## Audio, video, and system services

- **Audio and video**: `solor-media-backend` uses `rodio`/`symphonia` for audio and Apple AVFoundation / CoreVideo / CoreMedia for video playback, frame extraction (`open_frame_extractor`), and `buffered_ranges()`. Enabling `solor-platform/gpu` gives zero-copy Metal `IOSurface` video presentation when `player.set_output_window(&window)` is bound inside `run_window_with`.
- **Audio session and lock screen controls**: `AVAudioSession` is activated with `AVAudioSessionCategoryPlayback` on playback open, pauses automatically on interruptions, headphone disconnect, or media-services reset, and pairs with `solor-media`'s `system-controls` (`MPNowPlayingInfoCenter` / `MPRemoteCommandCenter`). Declare `background-modes = ["audio"]` under `[package.metadata.solor.ios]` to keep audio playing in the background.
- **Files, sharing, notifications, and VoiceOver**: File/directory pickers (`UIDocumentPickerViewController`), `export_file`, `share` (`UIActivityViewController`), `open_file_with_system` (`UIDocumentInteractionController`), `open_url` / `open_url_requests`, local notifications (`notifications` feature), `observe_audio_outputs`, and VoiceOver semantic projection are wired on iOS.

## Build, run, and current limits

```sh
solor doctor ios
solor ios devices
solor run ios -p my-app --bin my-app -F gpu --log
solor build ios -p my-app --bin my-app --release --format ipa \
  --sign-identity "Apple Development: ..." \
  --provisioning-profile path/to/profile.mobileprovision
```

- Physical device builds and `.ipa` archives require a macOS host with Xcode, `aarch64-apple-ios` installed, a valid `codesign` identity, and a `.mobileprovision` file.
- When signing with `--provisioning-profile`, `solor` validates `CFBundleIdentifier` against the profile's `application-identifier` pattern and automatically synthesizes concrete Mach-O entitlements (`application-identifier`, `com.apple.developer.team-id`, `get-task-allow`, narrowed `keychain-access-groups`, and `beta-reports-active` when enabled). Pass `--entitlements <path>` to merge additional capabilities (`aps-environment`, app groups, associated domains, iCloud); `$(AppIdentifierPrefix)`, `$(TeamIdentifierPrefix)`, and `$(CFBundleIdentifier)` placeholders are expanded automatically. Verify embedded entitlements with `codesign -d --entitlements - --xml path/to/App.app`.
- Outbound system drags (`UIDragInteraction`), incoming share extensions, CoreBluetooth BLE, and runtime alternate app icons are not currently implemented on iOS.
