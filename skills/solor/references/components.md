# Compose controls and connect interactions

## A reusable control with caller-owned state

A named `Render` is useful when the caller supplies state or content. Give it the types it actually consumes. Here the parent owns the Boolean, so a toolbar button, a shortcut and a details panel can all share it. The same instance of the signal reaches both event handlers.

```rust
use solor::keyboard::{Key, KeyBinding};
use solor::{Context, IntoElement, Render, SharedString, Signal, Styled, Ui, div, px, text};

struct ToggleDetails;

struct Disclosure {
    title: SharedString,
    expanded: Signal<bool>,
}

impl Render for Disclosure {
    fn render(self, _: &mut Context<'_>) -> impl IntoElement {
        let expanded = self.expanded;
        div()
            .flex_col()
            .gap(px(6.0))
            .key_context("Disclosure")
            .on_action(move |_: &ToggleDetails, cx| cx.update(expanded, |v| *v = !*v))
            .child(
                div()
                    .focusable()
                    .child(text(self.title))
                    .on_click(move |cx| cx.update(expanded, |v| *v = !*v)),
            )
            .child_when(expanded, || text("Advanced settings"))
    }
}

fn bind_disclosure_keys(ui: &mut Ui) {
    ui.bind_keys([KeyBinding::new(Key::Enter, ToggleDetails).in_context("Disclosure")]);
}
```

Register the binding when setting up the `Ui`. For raw elements declare keyboard actions explicitly. For a conventional control, `solor_widgets::Button::on_press` already unifies the button activation paths. The focused descendant supplies the key context; the ancestor handles the action. Choose key bindings for the control's intended behavior. For reusable slots of heterogeneous children, store `Children` and implement `ParentElement::children_mut`. Reach for `Element` and its `LayoutNode` contract when the primitive needs its own measurement or child placement. [Keyboard dispatch](https://github.com/cradiy/solor/blob/main/crates/solor/tests/key_bindings.rs) · [Focus and navigation](https://github.com/cradiy/solor/blob/main/crates/solor/tests/keyboard_navigation.rs)

When a focused conditional subtree unmounts, `on_blur` can still read the departing component's signals before its scope is released. Write any draft that must survive into a longer-lived owner. Redirect focus to a surviving control. Keep cleanup safe when focus has already moved. [Focus teardown tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/interaction_foundation.rs)

## Editable text

A mutable display label takes `Signal<SharedString>`. An editor needs `Signal<TextInputState>` so selection, caret and IME preedit have an owner. Attach the same signal to the input target and the text leaf. Place it in the parent when an editor may close and reopen with its draft intact.

```rust
use solor::text::TextInputState;
use solor::{IntoElement, Signal, Styled, div, px, text};

fn search_field(draft: Signal<TextInputState>) -> impl IntoElement {
    div()
        .text_input(draft)
        .cursor_text()
        .px(px(8.0))
        .overflow_hidden()
        .child(text(draft))
}
```

Initialize the draft with `cx.signal(TextInputState::new(""))`. In application key handlers, check active preedit before consuming editing shortcuts. Bind application commands at the appropriate focus scope. For selecting a file rather than typing a path, the native file picker returns asynchronously and can update the same application model. [Gallery input field](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/specimens.rs) · [Editing and IME tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/text_input.rs)

For [Android keyboard control](android.md#focus-an-editor-and-control-the-keyboard), focus the editor and request the keyboard separately. Use [an embedded Android View](android.md#embed-an-android-view) when the control must own its native input connection.

## Layout, paint and frame scheduling

| Need | Solor mechanism |
| --- | --- |
| Change spacing, size, font, foreground or other supported style | Use a `Styled` builder. Give a setter the fixed value or compatible signal. Choose `px`, `rem` or `percent` for geometry and [`.text_size(cx.sp(16.0))`](android.md#follow-font-and-motion-preferences) for text that follows system font sizing. |
| Round a surface and clip its children | Use `div().rounded_g2(px(24.)).overflow_hidden()` for continuous curvature or `.rounded(px(24.))` for circular corners. The last radius setter chooses the curve. [Corner styles](https://github.com/cradiy/solor/blob/main/crates/solor/src/style/styled.rs) |
| Animate between supported property values | Declare a transition for the property, then change the bound value. This fits discrete changes such as toggling a panel or changing color. |
| Draw a graph from samples | Keep layout in ordinary elements. Use `.paint(move |cx| ...)` for the plot area and read the sample signal inside it. A read there records the dependency for that drawing. |
| Advance a simulation or sample a clock | Use `.on_frame_when(running, handler)` to update state on host frame ticks while active. Use elapsed time (and `solor::Instant` rather than `std::time::Instant` for monotonic timestamps across desktop, Android and Web) so the motion follows the available refresh rate. |
| Handle touch scrolling or swipe gestures | Start with [built-in scrolling](lists.md#route-scroll-remainders) or [page drags](navigation.md#choose-who-owns-a-drag). Use `.on_touch_pan(handler)` for custom gestures. Ready-made widgets such as `ScrollArea`, `BottomSheet` and `Drawer` already coordinate pans. See [Widgets and design systems](widgets.md). |
| Sample an external paint source on every frame | Choose `RefreshMode::Continuous` on that element. The default `OnDemand` mode already repaints when a tracked input changes. |

Give a custom-painted element a size through layout. Paint receives its allocated logical size and origin; keep application coordinates local and reuse data already owned by the model. For drag gestures, capture the initiating pointer and release local drag state on pointer-up or cancellation. The scrollbar/seek-bar example shows the full interaction. [Live chart](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/markets.rs) · [Pointer capture and seek bar](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/lists.rs) · [Transition declarations](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/transitions.rs) · [Frame behavior](https://github.com/cradiy/solor/blob/main/crates/solor/tests/frame_updates.rs)

A paint callback can return an error. Frame recording discards that element's draw commands and continues recording its children and siblings. A change to a signal read by the paint callback can invalidate it and retry the paint.

## Animate a subtree change

Use a property transition for one animated style and a [navigation stack](navigation.md) for page history. For a palette or custom subtree change, wrap the affected subtree once with `snapshot_transition`. Apply the state change **inside** `start` so the previous recorded frame is available as the source and the updated tree remains live. This example needs `solor` and `solor-effects`.

```rust
use solor::{Render, SnapshotTransition, component, div, snapshot_transition, text};
use solor_effects::WaveReveal;

fn reveal() -> impl Render {
    component(|cx| {
        let expanded = cx.signal(false);
        let transition = SnapshotTransition::new(cx);
        transition.prewarm(WaveReveal::shader());
        let content = div()
            .child("Toggle details")
            .child_when(expanded, || text("Extra details"));
        snapshot_transition(transition.clone(), content).on_click(move |cx| {
            transition.start(cx, WaveReveal::new().into_spec(), move |cx| {
                cx.update(expanded, |open| *open = !*open)
            })
        })
    })
}
```

Register frequently used shaders before mounting the host. Prewarming moves GPU pipeline preparation earlier. The renderer handles eligible snapshot reuse and retains offscreen textures across transitions. Compare first and repeated transitions separately. For a custom GPU shader supply `SnapshotTransitionSpec::with_cpu` if software rendering is required. `WaveReveal::into_spec()` supplies that implementation.

Use a zero duration with `start` for reduced motion. For a drag, call `start_interactive`, update `set_progress` and then `finish` or `revert` with a rollback callback. `cancel` releases the snapshot immediately and leaves application state as committed.

[Controller and lifecycle](https://github.com/cradiy/solor/blob/main/crates/solor/src/snapshot_transition.rs) · [Effect presets](https://github.com/cradiy/solor/blob/main/crates/solor-effects/src/transition.rs) · [Theme switching example](https://github.com/cradiy/solor/blob/main/crates/solor-liquid-glass/examples/showcase.rs)

## Choose the verification boundary

For a GUI development build add `solor-inspector` and pass `InspectorHost::new(content)` as the root where `content` implements `IntoElement`. Keep the wrapper at the root to inspect the whole view. Toggle with F12 or Ctrl+Shift+I. Ctrl+Shift+C picks an element. Inspect bounds, computed styles and signal dependencies before modifying layout or forcing redraws. Use `.on_controller(...)` to integrate application controls or `.on_detach(...)` when the desktop app owns a separate inspector window.

[Inspector API](https://github.com/cradiy/solor/blob/main/crates/solor-inspector/src/lib.rs) · [Inspector integration tests](https://github.com/cradiy/solor/blob/main/crates/solor-inspector/tests/inspector.rs)

| Symptom | First check |
| --- | --- |
| A label only changes after reopening the view | Look for a construction-time `cx.read` or formatted string. Bind the signal or a [derived value](state.md#compute-a-value-without-synchronizing-copies). |
| A row loses its draft after scrolling or sorting | Check the parent owns the editor state and the [row identity](lists.md) survives. |
| A control looks correct but misses pointer input in a headless test | After `ui.record_frame(view)?` split the frame with `into_parts()` and call `ui.accept_pointer_frame(pointer)?` before dispatching pointer samples. |
| A graphic is missing only in a terminal | Verify the [selected output mode](tui.md). Use a glyph, native cells or a supported pixel renderer. |

For a state-driven control, mount it with `Ui::mount`, dispatch the same click or key that an app uses, and call `ui.flush()?` before inspecting subscribed values or reconciled children. For geometry or painted output, supply a viewport with `ui.layout(view, size)?` and then record the frame. Use a native window to verify system focus, IME behavior or compositor presentation. [Composition tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/composition.rs) · [Pointer tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/pointer_input.rs) · [Rendered frame tests](https://github.com/cradiy/solor/blob/main/crates/solor-render-cpu/tests/view_frame.rs)
