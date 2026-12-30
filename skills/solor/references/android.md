# Android views, input and Activity state

Start with [the Android application setup](platforms.md#configure-an-android-application). Use `solor` and `solor-platform` at the [same revision](capabilities.md#choose-the-dependency-source). The Android host supports one Solor window per Activity. Use [a navigation stack](navigation.md) for pages within it.

Use `run_window_with` to obtain a `WindowHandle`. Put Android-only code in a module guarded by `#[cfg(target_os = "android")]`. The `solor_platform::android` module includes the Activity APIs and re-exports `jni`. Saved state and embedded Views require no additional Cargo features.

## Focus an editor and control the keyboard

For a Solor editor, tapping the field already requests the keyboard. Use `cx.focus(handle)?` from a view callback to focus a mounted field programmatically. `window.set_soft_keyboard_visible(true)?` requests the keyboard for the focused editor. Passing `false` dismisses it while preserving logical focus. A successful request does not establish visibility.

This Android search panel uses `solor-widgets`. Pass `search` as the last argument to `run_window_with`. Attach the `FocusHandle` to one editor. A raw [text input](components.md#editable-text) uses `.track_focus(editor)` in place of the widget's `.focus_handle(editor)`.

```rust
use solor::{FocusHandle, Render, Styled, component, div, text, text::TextInputState};
use solor_platform::WindowHandle;
use solor_widgets::{Button, TextInput};

fn search(window: WindowHandle) -> impl Render {
    component(move |cx| {
        let query = cx.signal(TextInputState::new(""));
        let editor = FocusHandle::new();
        let submit = window.clone();
        div()
            .flex_col()
            .child(text("Search").text_size(cx.sp(18.0)))
            .child(
                TextInput::new(query)
                    .focus_handle(editor)
                    .on_submit(move |_, _| {
                        submit.set_soft_keyboard_visible(false)?;
                        Ok(())
                    }),
            )
            .child(Button::new("Edit query").on_press(move |cx| {
                cx.focus(editor)?;
                window.set_soft_keyboard_visible(true)?;
                Ok(())
            }))
    })
}
```

For shared code, keep `cx.focus` on all hosts and gate the keyboard request on Android or handle `ErrorKind::Unsupported`. `on_focus` can fire when a window regains focus. Request the keyboard from the intended user action to avoid reopening it on resume.

### Keep the caret above the IME

- With the default `InsetHandling::Host`, Solor adjusts the layout viewport during the keyboard animation. Put long forms in a bounded `.overflow_y_scroll()` container so the focused caret can scroll into view. Adding `ime.bottom` to that viewport a second time leaves a gap.
- With `InsetHandling::Application`, keep the background edge to edge. Apply `WindowInsets::effective()` once to the content that must stay visible. It takes the larger safe-area or keyboard inset per edge and subtracts what the host already consumed. Follow the reported values directly during the animation.
- Seed from `window.insets().unwrap_or_default()` and retain `window.observe_insets(listener).bind_to(cx)`. The listener receives `WindowInsets` without a `Context`. [The gallery binding](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/lib.rs) coalesces updates and publishes them through a foreground task. Pass the signal to `solor_widgets::provide_window_insets` for inset-aware descendants. A floating keyboard can leave edge insets at zero.

[Window API](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform.rs) · [Android inset animation](https://github.com/cradiy/solor/blob/main/crates/solor-android/android/src/main/kotlin/dev/solor/android/WindowInsetsHost.kt) · [Caret scrolling](https://github.com/cradiy/solor/blob/main/crates/solor/src/pointer/scroll.rs)

## Follow font and motion preferences

Use `.text_size(cx.sp(16.0))` for scalable type. This property follows Android's size-specific SP conversion and updates when the font preference changes. In `search` it scales the heading. The field keeps its widget typography. Hosts without a scaler use logical pixels. Keep `px` for fixed geometry. Let rows grow and test wrapping at large font sizes, especially with explicit line heights.

Use `window.prefers_reduced_motion()` for a yes/no decision. For a duration, read `window.animation_scale()` when creating each animation. The application chooses which timings to scale. To adapt the [library example](navigation.md#keep-a-list-mounted-behind-a-detail-page), pass a `WindowHandle` into `library` and use a `move` component closure. Build the transition with `solor-effects`.

```rust
let nav = cx.navigation_stack_with_transition(Page::Library, move |action| {
    let mut spec = solor_effects::page_slide(action);
    spec.duration = spec.duration.mul_f32(window.animation_scale());
    spec
})
.drag_back(PageDrag::Right);
```

A zero duration skips snapshot capture and animation. For an existing animation that must react immediately, keep `window.observe_animation_scale(listener).bind_to(cx)` and settle at the target when the scale reaches zero. Use elapsed time for gestures and media clocks independently of this preference.

[Scalable type](https://github.com/cradiy/solor/blob/main/crates/solor/src/lib.rs) · [Android settings bridge](https://github.com/cradiy/solor/blob/main/crates/solor-android/android/src/main/kotlin/dev/solor/android/SolorActivity.kt) · [Transition duration](https://github.com/cradiy/solor/blob/main/crates/solor/src/snapshot_transition.rs)

## Restore Activity state

Keep ordinary edits in a [signal owned above transient pages](state.md#ownership-and-lifetime). For a short query that should survive Activity recreation, add this helper beside `search`. It uses `anyhow` and saves only committed text.

```rust
use solor::{Context, Signal};
use solor_platform::android::{on_save_state, take_saved_state};

fn saved_query(cx: &mut Context<'_>) -> anyhow::Result<Signal<TextInputState>> {
    const KEY: &str = "search.query.v1";
    let initial = take_saved_state(KEY)?
        .map(String::from_utf8)
        .transpose()?
        .unwrap_or_default();
    let query = cx.signal(TextInputState::new(initial));
    on_save_state(KEY, move |cx| Ok(cx.read(query)?.text().as_bytes().to_vec()))?
        .bind_to(cx);
    Ok(query)
}
```

Replace the `let query = cx.signal(…)` line in `search`. A component factory returns an element, so handle the fallible initialization there.

```rust
let query = match saved_query(cx) {
    Ok(query) => query,
    Err(error) => return div().child(text(error.to_string())),
};
```

- `take_saved_state` consumes a value once. `None` means absent, while `Some(Vec::new())` is a saved empty value. Unclaimed keys survive another recreation.
- Register one live provider per key. Bind it where the signal lives. Retained pages can coexist, so give independent instances distinct stable keys. The callback reads the current value on the UI thread at save time. `TextInputState::text()` excludes IME preedit.
- The Activity bundle has a shared size budget. Store compact values such as a record ID or a short query. Keep documents and durable drafts in application storage. Recreate handles and subscriptions on mount.
- If a custom `SolorActivity` overrides `onCreate` or `onSaveInstanceState`, pass the original bundle to the corresponding `super` method so Solor can restore or collect the values.
- Verify by backgrounding the app, letting Android reclaim its process and returning to the same task. Check that the process changed and the query returned. Compare with a fresh task. Rotation alone can be handled in place by the managed Activity.

[Save providers](https://github.com/cradiy/solor/blob/main/crates/solor-android/src/saved_state.rs) · [Managed Activity configuration](https://github.com/cradiy/solor/blob/main/crates/solor-android/android/src/main/AndroidManifest.xml)

## Embed an Android View

Use `with_activity` for a one-off platform call. Choose `native_view` for an Android control that needs layout, native touch or its own input connection. Create it once during component attachment on the UI thread. Return an unparented `android.view.View` from the factory and reserve its space in Solor.

```rust
use solor::{Context, Div, Styled, div, px};
use solor_platform::android::{jni::objects::JValue, native_view};

fn native_checkbox(cx: &mut Context<'_>) -> anyhow::Result<Div> {
    let checkbox = native_view(cx, |env, activity| {
        Ok(env.new_object(
            "android/widget/CheckBox",
            "(Landroid/content/Context;)V",
            &[JValue::Object(activity)],
        )?)
    })?;
    checkbox.with_view(|env, view| {
        let label = env.new_string("Show previews")?;
        env.call_method(
            view,
            "setText",
            "(Ljava/lang/CharSequence;)V",
            &[JValue::Object(&label)],
        )?;
        Ok(())
    })?;
    Ok(div().w_full().h(px(56.0)).track_anchor(checkbox.anchor()))
}
```

Call `native_checkbox(cx)` in a component and handle initialization errors there. For later reads or updates, copy the `NativeView` handle into a UI callback and call `with_view` there. JNI local references stay inside the callback. Bind the anchor to one hit-testable element. Its size comes from Solor layout. The native child receives touch directly inside its visible area.

The host uses the last submitted frame's full bounds and rectangular ancestor clips. Scrolling a control partly out of view crops it without shrinking it. Fully clipped children detach and can return with their state while the owning component stays mounted. Unmounting that owner releases the registration.

Native children sit above the Solor surface. Translation and positive axis-aligned scale work. Rotation, rounded masks, Solor shader effects and arbitrary interleaving with Solor siblings require a different rendering approach. Use a Solor widget when an in-view overlay must cover the control.

[NativeView API](https://github.com/cradiy/solor/blob/main/crates/solor-android/src/native_view.rs) · [Submitted anchor geometry](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform/mounted.rs) · [Android placement](https://github.com/cradiy/solor/blob/main/crates/solor-android/android/src/main/kotlin/dev/solor/android/NativeViews.kt)
