---
name: solor
description: Build Rust applications with Solor. Use to choose crates and Cargo features, compose windows and controls, bind signals, edit or page virtual lists, and integrate images, media, custom drawing or asynchronous work.
---

# Build a Solor UI

When adding Solor to an external application, resolve the upstream default-branch HEAD and pin its full SHA in Cargo.toml. Reuse the application's existing pin when adding another Solor crate. Follow the [dependency setup](references/capabilities.md#pin-the-framework-in-an-external-application).

| When implementing… | Read |
| --- | --- |
| A new application, platform integration, renderer, assets or media playback | [Crates, features and system dependencies](references/capabilities.md) |
| A reusable control, keyboard interaction, editable text or custom painting | [Components and interaction](references/components.md) |
| Shared state, custom data, subscriptions or updates from a task | [Signal ownership and update patterns](references/state.md) |
| An editable, reorderable, paged or very large list | [List identity, editing and paging](references/lists.md) |
| A file-open button, remote artwork or an embedded video player | [Application recipes](references/recipes.md) |

Use `solor` for components, elements and state, and `solor-platform` for a native window. The window takes a `Render` root. Use `component(|cx| ...)` for a closure-based root or implement `Render` for a named component. Helpers that build children can return `impl IntoElement`. Import `Styled` for layout and styling, and give lengths units such as `px(12.0)`.

Think through an interaction in this order:

1. Decide which component owns the data and how long it should survive. Pass a signal handle to children that need to read or edit it.
2. Declare each consumer at mount: a label bound to text, a conditional child, a style property, a list row, or a paint closure that samples the signal.
3. Handle input by changing the model. The native host flushes pending bindings, lays out affected content when needed, and presents the resulting frame. A normal button handler only needs to perform the write.

```rust
use solor::{Styled, Ui, component, div, px, text};
use solor_platform::{WindowOptions, current_platform};

fn main() -> anyhow::Result<()> {
    let settings = component(|cx| {
        let open = cx.signal(false);
        div()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .child(text("Audio settings"))
                    .on_click(move |cx| cx.update(open, |value| *value = !*value)),
            )
            .child_when(open, || text("Output follows the system device."))
    });
    current_platform()?.run_window(WindowOptions::new("Settings"), Ui::new(), settings)
}
```

The factory runs once per attachment. Each mounted settings component owns its own `open`. Its click handler changes the stored value, and `child_when` mounts or removes the detail at the next flush. Use `.when(...)` for a condition already known when building the declaration. Put state that must survive closing a branch in its parent. For state shared by components in the same UI, create it in their common owner or with `ui.context().signal(...)`, then pass the handle down.

For the platform entry point and the component lifecycle, see the [mounted window example](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-platform/examples/mounted_window.rs) and [composition tests](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/tests/composition.rs).

## Choose state by what changes together

| Application need | Representation | How the view consumes it |
| --- | --- | --- |
| A fixed title, spacing or configuration | Plain value | Pass the value to the builder. |
| A changing value or a model always consumed as one snapshot | `Signal<T>` | Bind a compatible property directly, such as `.bg(color)`, `text(title)` for `Signal<SharedString>`, or `.child_when(open, ...)`. |
| A virtual list computed from indices | `usize` or `Signal<usize>` | Pass the count to `uniform_list` or `variable_list`; generate only the requested rows. |
| A sequence of stable keys, with row data owned elsewhere | `Vec<K>` or `Signal<Vec<K>>` | Feed unique keys to the list. A signal suits replacing or reordering the key sequence as a whole. Bind each row to its own data source if its content changes. |
| Rows that are edited independently, inserted, removed or moved | `SignalVec<T>` | Pass the collection to the list. Each row builder receives a stable `Signal<T>`. Equal values can represent different rows. |

A `Signal<T>` is a copyable, typed handle into its owning UI. `T` can be an application struct. A mount-time `cx.read(signal)?` borrows the current value for that operation. To keep a display live, pass the handle to a binding that accepts it. Inside a custom `.paint(...)` closure, `cx.read(signal)?` records a paint dependency. Split two fields into separate signals when they change independently and have different consumers.

| Write | When to use it |
| --- | --- |
| `cx.set(signal, next)?` | You have a replacement value. Requires `PartialEq`; equal values skip notification. |
| `cx.update(signal, edit)?` | A small `Clone + PartialEq` value is convenient to edit. Solor edits a clone and compares the result. |
| `cx.update_in_place(signal, edit)?` | Edit a large buffer or a non-cloneable model by mutable reference. Each call schedules notification, even if the closure leaves the value unchanged. |
| `cx.notify(signal)?` | Data behind the signal was mutated separately, for example through interior mutability. |

Use `cx.subscribe(signal, |latest| ...)?` for a side effect that should observe future changes. Read explicitly if the effect also needs an initial value. A batch delivers the latest borrowed value once. The subscription follows its owning scope; keep the returned ID for early cancellation via `cx.unsubscribe(id)?`. For work that awaits a result, use `cx.spawn(async move |cx| ...)` and update the signal through the supplied `AsyncContext` after the await.

## Edit and reorder a list

This queue lets the user tap a track to move it to the front. Capture the row handle in its event handler and look up its current index when the event arrives. A position captured when building the row can become stale after a reorder.

```rust
use solor::{Render, SharedString, Styled, component, div, px, text, uniform_list};

fn queue() -> impl Render {
    component(|cx| {
        let tracks = cx.signal_vec(["Overture", "Interlude", "Finale"].map(SharedString::from));
        uniform_list(tracks, px(32.0), move |track| {
            div().child(text(track)).on_click(move |cx| {
                if let Some(from) = tracks.index_of(track, cx)? {
                    tracks.move_item(from, 0, cx)?;
                }
                Ok(())
            })
        })
        .h(px(160.0))
    })
}
```

- **Edit one row.** With its handle, `cx.set(track, new_title)?` updates the bound text and keeps row identity. With an index, use `tracks.set(index, new_title, cx)?`. For a large row model use `tracks.update_in_place(index, cx, |row| ...)?`.
- **Change membership.** `push` and `insert` return new row handles. `move_item` preserves a handle; `splice(range, values, cx)?` replaces a half-open range with fresh handles. Use `set` when existing row identity should survive an edit. `index_of` is a linear scan; when editing a known row, use its handle directly.
- **Observe the right change.** `cx.subscribe(track, ...)?` sees edits to that row. `tracks.subscribe_order(cx, ...)?` delivers the final borrowed slice of handles after structural changes. Use `tracks.items(cx)?` for the current order.
- **Choose a viewport.** `uniform_list` takes the fixed row height. `variable_list` measures rows and takes an estimated height. Give either a bounded viewport via `.h(...)` or `.flex_1()` inside a constrained parent. Rows outside the mounted buffer can unmount. Keep persistent edits in the collection or parent. Virtualization limits mounted elements; a `SignalVec` still allocates a signal for every item.
