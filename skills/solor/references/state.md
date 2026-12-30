# Model changes at the consumer's granularity

## Ownership and lifetime

| Where state is created | Who owns it | Typical use |
| --- | --- | --- |
| `component(\|cx\| ...)` or `Render::render` | This attachment | An expanded flag, focus behavior or in-progress gesture for this instance. Remounting constructs fresh state. |
| A parent component | The parent's attachment | An editor draft, selected item or dataset shared by children. A child can disappear while the parent keeps the value. |
| `ui.context()` before mounting | That `Ui` | Application-owned state used by multiple mounted views in the same UI or by logic outside an element callback. |

Copy a handle into callbacks, and use the context supplied at invocation time. The handle grants access through the owning UI; storing it elsewhere does not extend the owner's lifetime. Separate native windows created with separate `Ui` instances need explicit application data or messages between them. [Context and mount ownership](https://github.com/cradiy/solor/blob/main/crates/solor/src/lib.rs) · [Handle identity](https://github.com/cradiy/solor/blob/main/crates/solor/src/state.rs) · [Multiple windows](https://github.com/cradiy/solor/blob/main/crates/solor-platform/examples/multiple_windows.rs)

On Android, Activity recreation can replace the entire `Ui`. [Save the model values needed to rebuild it](android.md#restore-activity-state) and create new signals during mount. A retained page still owns its signals when covered by another page.

## Choose a state representation and write path

Use plain values for fixed declarations. Use `Signal<T>` for data that changes while the view is mounted, keeping fields together when consumers need one consistent snapshot. For list membership and row state, choose among counts, key sequences and `SignalVec<T>` using the [list guide](lists.md).

| Write | When to use it |
| --- | --- |
| `cx.set(signal, next)?` | Replace a `PartialEq` value. Equal values skip notification. |
| `cx.update(signal, edit)?` | Edit a small `Clone + PartialEq` value. Solor edits a copy and compares the result. |
| `cx.update_in_place(signal, edit)?` | Borrow a large or non-cloneable value mutably. Each call schedules notification. |
| `cx.notify(signal)?` | Notify after a change made through interior mutability or another external write path. |

Do not wrap plain `cx.set(signal, next)?` calls in `if *cx.read(signal)? != next` — `cx.set` already compares with `PartialEq` and skips queuing subscribers when equal. Pre-check with `cx.read` only when gating extra side effects (such as invoking an `on_change` callback), when calling `cx.update_in_place` (which always notifies), or when skipping an expensive allocation/computation for `next`.

## Model a custom value

Suppose a download has a changing byte count and total size. A progress bar consumes both together. Keep them in one struct so paint always sees a consistent pair. The type below needs neither cloning nor equality for the chosen update path.

```rust
use solor::layout::{Origin, Size};
use solor::{Context, IntoElement, Signal, Styled, div, px, rgb};

struct Transfer {
    received: u64,
    total: u64,
}

fn record_progress(
    cx: &mut Context<'_>,
    transfer: Signal<Transfer>,
    received: u64,
) -> anyhow::Result<()> {
    if cx.read(transfer)?.received != received {
        cx.update_in_place(transfer, |t| t.received = received)?;
    }
    Ok(())
}

fn progress_bar(transfer: Signal<Transfer>) -> impl IntoElement {
    div().h(px(6.0)).w_full().paint(move |cx| {
        let t = cx.read(transfer)?;
        let fraction = if t.total == 0 {
            0.0
        } else {
            t.received.min(t.total) as f32 / t.total as f32
        };
        let size = Size {
            width: cx.size.width * fraction,
            height: cx.size.height,
        };
        cx.fill_rect(Origin::default(), size, rgb(0x45876b))
    })
}
```

Keep a rarely changing filename in a separate `Signal<SharedString>` and bind it with `text(filename)`. Borrow large values briefly so reads end before writes.

[Property bindings](https://github.com/cradiy/solor/blob/main/crates/solor/tests/property_signals.rs) · [Paint reads](https://github.com/cradiy/solor/blob/main/crates/solor/src/element.rs) · [Mutation operations](https://github.com/cradiy/solor/blob/main/crates/solor/src/lib.rs)

## Compute a value without synchronizing copies

| Need | Expression | Ownership and cost |
| --- | --- | --- |
| One UI binding | `changed.map(\|n\| *n == 0)` | Returns a `Property<bool>` without a context or extra signal slot. The projection borrows the source, so even a large non-cloneable model can drive a small property. |
| Reuse or subscribe to a projection | `changed.derived(cx, \|n\| *n != 0)?` | Returns a scope-owned `Signal<bool>`. Downstream consumers only see changes to the projected value according to `PartialEq`. |
| Read several signals, branch on inputs or propagate errors | `cx.derived(...)?` | The read-only computation tracks the sources it actually reads and recomputes at flush. Create it in the consumers' common owner. |

Keep projections pure. A mapped property can be evaluated by each consumer. Use a derived signal for expensive shared work. Pass a mapped Boolean directly to `child_when` or `on_frame_when`. The former remounts its child each time it opens, while the latter preserves its handler state while disabled.

```rust
use solor::{Context, SharedString, Signal, style::Property};

fn save_status(
    cx: &mut Context<'_>,
    changed: Signal<usize>,
    saving: Signal<bool>,
) -> anyhow::Result<(Signal<SharedString>, Property<bool>)> {
    let label = cx.derived(move |read| {
        if *read.read(saving)? {
            return Ok(SharedString::from("Saving"));
        }
        Ok(SharedString::from(format!(
            "{} unsaved",
            read.read(changed)?
        )))
    })?;
    let disabled = changed.map(|n| *n == 0);
    Ok((label, disabled))
}
```

Bind `text(label)` or use a [reactive widget label](widgets.md#bind-labels-without-changing-identity). Pass the other result to `Button::new("Save").disabled(disabled)`. Here the button is disabled when there are no changes. If the rule only depends on a Boolean signal, pass it directly, as in `.disabled(saving)`. In a `ReadContext` use `read_prop` for an existing property. When code needs the result immediately inside the same write callback, use the new input values directly.

[Computed values and conditional dependencies](https://github.com/cradiy/solor/blob/main/crates/solor/tests/interaction_foundation.rs) · [Property bindings](https://github.com/cradiy/solor/blob/main/crates/solor/src/style/binding.rs)

## Observer or UI binding?

Use the receiving UI API first: `text(title)`, a compatible style setter, `child_when(flag, ...)`, or a paint read. Use a subscription when another piece of application logic needs a notification. The callback receives `&T`; take owned data inside the callback if a consumer needs it later.

```rust
use solor::{SharedString, Ui};
use std::{cell::RefCell, rc::Rc};

fn observe_title() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let title = ui.context().signal(SharedString::from("Draft"));
    let changes = Rc::new(RefCell::new(Vec::new()));
    let output = changes.clone();
    let subscription = ui
        .context()
        .subscribe(title, move |s| output.borrow_mut().push(s.clone()))?;

    ui.context().set(title, "Editing".into())?;
    ui.context().set(title, "Saved".into())?;
    ui.flush()?;
    assert_eq!(changes.borrow().as_slice(), &[SharedString::from("Saved")]);
    ui.context().unsubscribe(subscription)?;
    Ok(())
}
```

The native window host drives flushing. Manual flushing here exposes the batch boundary in a headless example. A subscription sees the latest value once per delivered batch; applications that require every intermediate edit should record those events at the write site. [Subscription behavior](https://github.com/cradiy/solor/blob/main/crates/solor/tests/signal_subscription.rs)

## Foreground and blocking work

`Context::spawn` gives the future an `AsyncContext` on the UI thread and returns a `TaskHandle`. The task stays bound to the spawning owner even when the handle is dropped. Unmounting the owner cancels it. Call `.detach()` when work started from an event handler (such as a closing modal button or menu item) must outlive that element, or `.cancel()` to abort it early. Detaching extends the task lifetime only. Any destination signals must also survive the unmount. Use `AsyncContext` to publish results after an await. `AsyncContext::read(signal, |value| ...)` restricts the borrow to the callback. A blocking file read or decoder can run through `async_cx.spawn_blocking(move || ...).await` on supported native targets. Give the worker owned input and return data to the foreground. A worker that already started can still finish after cancellation. For requests that may overlap, compare a request ID or query generation before applying a late result. [Foreground tasks](https://github.com/cradiy/solor/blob/main/crates/solor/src/tasks.rs) · [Blocking worker](https://github.com/cradiy/solor/blob/main/crates/solor/src/tasks/blocking.rs) · [Paged list example](lists.md)
