# Page navigation and gestures

## Keep a list mounted behind a detail page

Create the stack once in a component above the pages. Use `cx.navigation_stack(root)` for immediate changes. For animated navigation, add `solor-effects` at the [same revision](capabilities.md#choose-the-dependency-source) and pass `page_slide` or an action-to-spec closure. The preset supplies CPU and GPU implementations. Mount one animated host and give it a bounded viewport.

This root needs only `solor` and `solor-effects`. Pass `library()` to the application's window runner.

```rust
use solor::{
    IntoElement, PageDrag, Render, Styled, component, div, px, text, uniform_list,
};

#[derive(Clone, Copy)]
enum Page {
    Library,
    Book(usize),
}

fn library() -> impl Render {
    component(|cx| {
        let nav = cx
            .navigation_stack_with_transition(Page::Library, |action| {
                solor_effects::page_slide_with_radius(action, px(24.))
            })
            .drag_back(PageDrag::Right);

        nav.host(move |page| match *page {
            Page::Library => uniform_list(10_000usize, px(48.), move |id| {
                div()
                    .h(px(48.))
                    .child(text(format!("Book {id}")))
                    .on_click(move |cx| nav.push(Page::Book(id), cx))
            })
            .flex_1()
            .into_element(),
            Page::Book(id) => div()
                .flex_1()
                .child(div().child(text("Back")).on_click(move |cx| nav.pop(cx)))
                .child(text(format!("Reading book {id}")))
                .into_element(),
        })
        .w_full()
        .h_full()
    })
}
```

- `push` creates a distinct page even for an equal route. `pop` reveals the same previous attachment, including its list position. `replace` discards the top page's local state. `pop_to_root` removes all but the original root. At the root, `pop` does nothing.
- The builder receives a borrowed route. Copy an ID or clone owned data for callbacks. Use stable record IDs if items can move. Keep shared data above the stack and page-local signals inside a page component. Hidden pages stay mounted, so unmount-driven task cancellation happens on removal. A virtual list may still recycle its rows.
- Use `nav.can_pop()` to bind a Back control's availability. The host already handles Back. A second handler that also pops can interfere with previews. For reduced motion, return a spec with zero duration or choose the plain stack. To [follow the system duration scale](android.md#follow-font-and-motion-preferences), read it inside the transition closure for each action.

[Navigation API](https://github.com/cradiy/solor/blob/main/crates/solor/src/element/navigation.rs) · [Orbit with five routes, shared state and safe areas](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/orbit/main.rs) · [List restoration and input tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/navigation.rs)

## Choose who owns a drag

System Back and a one-finger drag inside a page are separate inputs. Page drags are opt-in on the stack. `PageDrag::Right` means the finger initially moves **to the right**, including from the middle of eligible content. `BackEdge::Right` identifies the **screen edge** reported by the system.

| Interaction | Choice |
| --- | --- |
| Browse a vertical list and swipe back | Start with `.drag_back(PageDrag::Right)`. A tap can still open a row. Once the swipe wins, it cancels the pending row click and the page can follow both axes. |
| Change the allowed starting direction | Choose `Left`, `Up`, `Down`, `Horizontal`, `Vertical` or `Free` explicitly. Nested scrollers reserve their own axes. A horizontal carousel reserves horizontal motion even at its boundary. |
| Protect a drawing surface or slider | Put `.touch_pan_exclude(true)` on its subtree to exclude ancestor pan interception. Focusable inputs, text selection and context-menu targets already restrict page drags. |
| Share a custom pan with navigation | In `.on_touch_pan(...)`, return `TouchPanResponse::Pending` while deciding, `Claim` when taking ownership or `Ignore` to yield. Release transient state on `End` and `Cancel`. For residual scroll distance use [scroll handoff](lists.md#route-scroll-remainders). |

[Swipe arbitration](https://github.com/cradiy/solor/blob/main/crates/solor/src/pointer/routing/swipe.rs) · [Touch handlers](https://github.com/cradiy/solor/blob/main/crates/solor/src/pointer/mod.rs)

## Preview and commit Back

- Read `nav.back_gesture()` as a `Signal<Option<BackGesture>>`. Bind it with `.map(...)` for changing chrome. During a preview, `nav.current(cx)?` is the outgoing route and `nav.previous(cx)?` is the optional destination. `progress` can reverse. `offset` is signed logical displacement for a page drag and can be absent for system Back. The signal clears on release or cancellation, even while the animation settles.
- The built-in slide previews the left edge with horizontal motion. The right edge scales toward the center and fades on completion. Use `.follow_back_gesture(BackEdge::Right, false)` to wait for commit on that edge while still observing gesture progress. For custom motion, match `NavigationAction::Pop { edge, interactive }` alongside `Push` and `Replace`. `page_slide_with_radius` sets the moving page's G2 radius independently of [element corners](components.md#layout-paint-and-frame-scheduling).
- Allow the stack to settle after cancellation. It can resume an interrupted push and re-grab a returning page. It retains one interrupted composition. Repeated changes during an already interrupted animation can start from the live page instead of the last blended frame.
- For an application-owned router or a temporary mode, attach `.on_back(enabled, handler)`. Preview on `Started` and `Progress`, restore on `Cancelled`, and change history exactly once on `Committed`. A button can send `Committed` alone. The top overlay gets priority, then the most recently mounted visible, interactive, enabled handler. Disable it when the host should handle Back. Custom hosts can use `ui.handles_back(view)?` and `ui.dispatch_back(view, event)?`.

[Back routing](https://github.com/cradiy/solor/blob/main/crates/solor/src/back.rs) · [Page effects](https://github.com/cradiy/solor/blob/main/crates/solor-effects/src/transition/page_slide.rs) · [Android integration](platforms.md#configure-an-android-application)
