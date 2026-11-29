# Build lists around row identity

Choose separately how data is stored and how rows are displayed. A small fixed menu can use `.children(items.into_iter().map(...))`. A million generated indices can use `uniform_list(count, height, build)` with no million-item allocation. A queue of independently editable records can use `SignalVec<T>` with either list layout. [List inputs and builders](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/uniform_list.rs)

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

If a row is removed, release application references or subscriptions that no longer need it. A copied handle does not own the removed item; its storage retires when the final reactive binding detaches. A durable database ID belongs in the model if an item must be recognized across UI sessions. [Collection operations and lifecycle](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/state/signal_vec.rs) · [Reorder, edit and disposal tests](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/tests/signal_vec.rs)

## Apply data from elsewhere

| Incoming change | Application operation |
| --- | --- |
| One row gets a new title or price | Use `cx.set(item, value)?` if the handle is known, or `rows.set(index, value, cx)?` if the update identifies a current position. |
| A field of a non-cloneable row changes | `cx.update_in_place(item, edit)?` edits the stored struct. In a custom row's paint callback, read that item to track it. |
| A row moves while a menu for it is open | Keep the handle in the menu. Call `rows.index_of(item, cx)?` just before moving/removing. `None` means it already left the collection. |
| A page of new rows arrives | Append in one batch: synchronously compute the current length and `rows.splice(end..end, page, cx)?`; in a foreground task call `async_cx.extend(rows, page)?`. |
| A refresh returns all records with stable business IDs | Match records by ID. Edit surviving signals, move changed positions and splice new/removed ranges when retaining row identity matters. Replacing every row via `splice(0..len, ...)` creates new identities. |
| The UI only tracks membership or order | Use `rows.subscribe_order(cx, |handles| ...)?`. The callback receives the final slice once per batch. A row-value subscription receives the item's edits independently. |

For frequent updates identified by domain ID, an application can keep an ID-to-signal map, populated from handles returned by `push` or `insert` and maintained on removal. Reserve `index_of` for operations that need a current position. For a large paged dataset, `cx.signal_vec_with_capacity(initial, expected_total)?` reserves handle slots without creating signals for unloaded rows. [SignalVec implementation and guarantees](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/state/signal_vec.rs)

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

Start the task from the owning list/parent when it should continue after a row scrolls out. Keep the loading flag in that same lifetime. For search results that can change while loading, capture a query generation and compare it on completion before modifying that generation's rows or loading indicator. Drive automatic paging from `.on_visible_range_change(...)`; check the exclusive range end against the loaded length and track exhaustion from the data source. [Async collection operations](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/tasks.rs) · [Visible range callbacks](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/uniform_list.rs)

## Scroll behavior

Attach `ListScrollHandle` with `.scroll_handle(&handle)` when controls outside the list need to seek. Use `scroll_to` for a row and alignment, `scroll_to_offset_px` for a logical pixel offset, or `scroll_to_percent(100.0)` for the end. `position()` becomes available after layout; `with_position_signal(cx)` provides a binding for live scroll indicators. Use `.follow_tail()` for log output and `.anchor_to_item()` for fixed-height feeds where inserting above the viewport should preserve the visible anchor. Variable-height lists already anchor by item. [Scroll API](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor/src/uniform_list/scroll.rs) · [Virtual list and scrollbar example](https://github.com/cradiy/solor/blob/c37558f3de35e6336e5b62ca541c51811b5e93d5/crates/solor-gallery/src/lists.rs)
