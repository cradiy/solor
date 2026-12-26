# Build lists around row identity

Choose data ownership and viewport layout separately. A small fixed menu can use `.children(items.into_iter().map(...))`. Give a virtual list a bounded height or a flexible slot in a constrained parent. Use `uniform_list` for fixed row height and `variable_list` for measured rows with an estimate.

| List data | Input |
| --- | --- |
| Generate rows from indices | Pass a `usize` or `Signal<usize>`. The builder constructs visible rows and its mounted buffer without allocating a handle for each index. |
| Reorder a sequence of stable keys with data owned elsewhere | Pass a `Vec<K>` or `Signal<Vec<K>>` of unique keys and bind each row to its associated data. |
| Own rows that are independently editable, inserted, removed or moved | Use `SignalVec<T>`. The builder receives each row's stable `Signal<T>`. The collection allocates a signal for each loaded row. |

For a small snapshot replaced as a unit, `Signal<Vec<T>>` can be sufficient. Passing that vector as a keyed list treats its values as keys. Editing a key can remount the row. For a large read-only dataset, virtualizing by count avoids allocating one signal per record. For a mutable dataset prefer stable handles when edits are independent. A virtual viewport bounds mounted rows, while the loaded collection still owns its data.

See the [list inputs and builders](https://github.com/cradiy/solor/blob/main/crates/solor/src/uniform_list.rs).

## Preserve an editor while the row moves

Each draft below owns its text, selection and IME state in a collection created by the parent. The row builder receives a handle to that state. The editor can unmount on scroll and mount again against the same draft. Sorting or moving the draft keeps its handle. A new draft may have exactly the same initial text as another.

```rust
use solor::text::TextInputState;
use solor::{Render, Styled, component, div, px, text, uniform_list};

fn drafts() -> impl Render {
    component(|cx| {
        let drafts = cx.signal_vec(["Introduction", "Notes"].map(TextInputState::new));
        div()
            .flex_col()
            .child(div().child("Add draft").on_click(move |cx| {
                drafts.push(TextInputState::new(""), cx)?;
                Ok(())
            }))
            .child(
                uniform_list(drafts, px(36.0), move |draft| {
                    div()
                        .flex_row()
                        .items_center()
                        .child(div().flex_1().text_input(draft).child(text(draft)))
                        .child(div().child("Move up").on_click(move |cx| {
                            if let Some(index) = drafts.index_of(draft, cx)? {
                                if index > 0 {
                                    drafts.move_item(index, index - 1, cx)?;
                                }
                            }
                            Ok(())
                        }))
                })
                .h(px(220.0)),
            )
    })
}
```

If a row is removed, release application references or subscriptions that no longer need it. A copied handle does not own the removed item; its storage retires when the final reactive binding detaches. A durable database ID belongs in the model if an item must be recognized across UI sessions. [Collection operations and lifecycle](https://github.com/cradiy/solor/blob/main/crates/solor/src/state/signal_vec.rs) · [Reorder, edit and disposal tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/signal_vec.rs)

## Apply data from elsewhere

| Incoming change | Application operation |
| --- | --- |
| One row gets a new title or price | Use `cx.set(item, value)?` if the handle is known, or `rows.set(index, value, cx)?` if the update identifies a current position. |
| A field of a non-cloneable row changes | `cx.update_in_place(item, edit)?` edits the stored struct. In a custom row's paint callback, read that item to track it. |
| A row moves while a menu for it is open | Keep the handle in the menu. Call `rows.index_of(item, cx)?` just before moving/removing. `None` means it already left the collection. |
| A page of new rows arrives | For a synchronous append compute `let end = rows.items(cx)?.len()` and call `rows.splice(end..end, page, cx)?`. In a foreground task call `async_cx.extend(rows, page)?`. |
| A refresh returns all records with stable business IDs | Match records by ID. Edit surviving signals, move changed positions and splice new/removed ranges when retaining row identity matters. Replacing every row via `splice(0..len, ...)` creates new identities. |
| The UI only tracks membership or order | Use `rows.subscribe_order(cx, |handles| ...)?`. The callback receives the final slice once per batch. A row-value subscription receives the item's edits independently. |

For frequent updates identified by domain ID, an application can keep an ID-to-signal map, populated from handles returned by `push` or `insert` and maintained on removal. Reserve `index_of` for operations that need a current position. For a large paged dataset, `cx.signal_vec_with_capacity(initial, expected_total)?` reserves handle slots without creating signals for unloaded rows. [SignalVec implementation and guarantees](https://github.com/cradiy/solor/blob/main/crates/solor/src/state/signal_vec.rs)

### Observe the right change

For a badge showing the row count, initialize it from `rows.items(cx)?.len()` and update it on structural changes. For an external index or persistence callback use `rows.subscribe_order` for handle order and `cx.subscribe(item, ...)` for values. An edit through `rows.set` preserves the handle and does not change order. The observer receives a borrowed value without a mutable UI context. To update another UI signal, prefer a binding or update both at the write site. Keep each returned `BindingId` if the subscription needs to stop before unmount.

[Collection operations and subscription contract](https://github.com/cradiy/solor/blob/main/crates/solor/src/state/signal_vec.rs)

## Append a page after a background read

The following helper is for an append-only feed. The caller supplies the page reader and owns the loading flag. A repeated click while a page is loading shares the existing request. The UI task appends one batch, clears the flag on either outcome and propagates the error to the task host. An app with a visible retry affordance can also set an error-label signal here.

```rust
use solor::{Context, SharedString, Signal, SignalVec};

fn load_more(
    cx: &mut Context<'_>,
    rows: SignalVec<SharedString>,
    loading: Signal<bool>,
    read_page: impl FnOnce(usize) -> anyhow::Result<Vec<String>> + Send + 'static,
) -> anyhow::Result<()> {
    if *cx.read(loading)? {
        return Ok(());
    }
    let offset = rows.items(cx)?.len();
    cx.set(loading, true)?;
    cx.spawn(async move |task| {
        let page = task.spawn_blocking(move || read_page(offset)).await;
        task.set(loading, false)?;
        task.extend(rows, page?.into_iter().map(SharedString::from))
    });
    Ok(())
}
```

Start the task from the owning list/parent when it should continue after a row scrolls out. Keep the loading flag in that same lifetime. For search results that can change while loading, capture a query generation and compare it on completion before modifying that generation's rows or loading indicator. Drive automatic paging from `.on_visible_range_change(...)`; check the exclusive range end against the loaded length and track exhaustion from the data source. [Async collection operations](https://github.com/cradiy/solor/blob/main/crates/solor/src/tasks.rs) · [Visible range callbacks](https://github.com/cradiy/solor/blob/main/crates/solor/src/uniform_list.rs)

## Scroll behavior

Attach `ListScrollHandle` with `.scroll_handle(&handle)` when controls outside the list need to seek. Use `scroll_to` for a row and alignment, `scroll_to_offset_px` for a logical pixel offset, or `scroll_to_percent(100.0)` for the end. `position()` becomes available after layout; `with_position_signal(cx)` provides a binding for live scroll indicators. Use `.follow_tail()` for log output and `.anchor_to_item()` for fixed-height feeds where inserting above the viewport should preserve the visible anchor. Variable-height lists already anchor by item. [Scroll API](https://github.com/cradiy/solor/blob/main/crates/solor/src/uniform_list/scroll.rs) · [Virtual list and scrollbar example](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/lists.rs)

## Route scroll remainders

For a normal container use `.overflow_y_scroll().track_scroll(&handle)` with `solor::ScrollHandle`. For a virtual list use `.scroll_handle(&handle)` with `solor::ListScrollHandle`. To observe the actual position, keep the returned `Rc` from `handle.observe_position(ScrollAxis::Vertical, cx)` or `list_handle.observe_position(cx)` alive. Input deltas can exceed the distance the viewport can move.

| Decision | Hook |
| --- | --- |
| Inspect or reduce incoming motion | `.on_scroll(...)` runs before the built-in viewport. A scrollable node continues by default. A listener without a viewport consumes by default. Call `cx.propagate()` to pass the available delta or `cx.propagate_remaining(part)?` to pass a signed subset on each axis. |
| Keep excess inside this container | Call `cx.stop_propagation()` to prevent ancestor scrolling. Use `.on_scroll_remainder(...)` for decisions that depend on what is left after local scrolling. With no intervention, excess goes to the parent. |
| Send excess to a sibling | Call `cx.forward_to(&target)?` in the remainder callback. It stops automatic propagation. Multiple calls consume the remainder in order. A custom `solor::pointer::ScrollTarget` returns the signed distance **used** by the target. |

This two-pane example isolates wheel and finger drags. Only excess motion after release reaches the second pane. The framework drives each fling step.

```rust
use solor::{
    ListScrollHandle, Render, Styled, component, div, pointer::ScrollPhase, px, text,
    uniform_list,
};

fn panes() -> impl Render {
    component(|_| {
        let target = ListScrollHandle::new();
        let rows = |label: &'static str| {
            uniform_list(100usize, px(40.), move |i| {
                div().h(px(40.)).child(text(format!("{label} {i}")))
            })
            .flex_1()
        };
        let right = rows("Notes").scroll_handle(&target);
        let left = rows("Chapters").on_scroll_remainder(move |_, cx| {
            if let ScrollPhase::Fling { .. } = cx.phase() {
                cx.forward_to(&target)?;
            } else {
                cx.stop_propagation();
            }
            Ok(())
        });
        div()
            .flex_row()
            .items_stretch()
            .w_full()
            .h(px(320.))
            .child(left)
            .child(right)
    })
}
```

The target needs layout metrics to consume motion. `ScrollPhase::Fling { velocity }` reports logical pixels per second. Forward the available distance directly instead of multiplying velocity into a second fling. For competing drag directions see [gesture ownership](navigation.md#choose-who-owns-a-drag).

Use `ui.set_touch_fling(config)?` for the application default. Override a subtree or list with `.touch_fling(TouchFlingConfig::disabled())` to keep direct dragging without momentum. To change damping alone, `.touch_fling_friction(value)` accepts a finite positive value or signal. Higher friction stops the fling sooner.

[ScrollContext and phases](https://github.com/cradiy/solor/blob/main/crates/solor/src/pointer/mod.rs) · [Viewport handle](https://github.com/cradiy/solor/blob/main/crates/solor/src/pointer/scroll.rs) · [Handoff tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/pointer_input.rs)
