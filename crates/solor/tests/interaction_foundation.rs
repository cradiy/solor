//! Interaction foundation tests for Scoped Context, multi-source derived signals, and focus-visible.
use std::cell::Cell;
use std::rc::Rc;

use anyhow::Result;
use solor::{
    IntoElement, Render, Signal, Styled, Ui, ViewId, component, div,
    keyboard::{KeyEvent, KeyState, NamedKey},
    layout::{Origin, Size},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    provide_context, px,
    semantics::SemanticAction,
    style::Property,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct ThemeName(&'static str);

#[derive(Clone, Debug, PartialEq, Eq)]
struct AccentScale(i32);

struct ContextProbe {
    seen_theme: Signal<Option<&'static str>>,
    seen_scale: Signal<Option<i32>>,
    clicked_theme: Option<Signal<Option<&'static str>>>,
}

impl Render for ContextProbe {
    fn render(self, cx: &mut solor::Context<'_>) -> impl IntoElement {
        let theme = cx.use_context::<ThemeName>().map(|t| t.0);
        let scale = cx.use_context::<AccentScale>().map(|s| s.0);
        let _ = cx.set(self.seen_theme, theme);
        let _ = cx.set(self.seen_scale, scale);

        let mut node = div().size(px(10.0));
        if let Some(target) = self.clicked_theme {
            node = node.on_click(move |cx| {
                let current = cx.use_context::<ThemeName>().map(|t| t.0);
                cx.set(target, current)
            });
        }
        node
    }
}

fn pointer_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn tab_down() -> KeyEvent {
    KeyEvent::new(NamedKey::Tab.into(), KeyState::Down)
}

fn accept_layout(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

#[test]
fn scoped_context_shadows_isolates_siblings_and_survives_dynamic_branches_and_callbacks()
-> Result<()> {
    let mut ui = Ui::new();
    let branch_open = ui.context().signal(false);

    let unprovided_theme = ui.context().signal(Some("unset"));
    let unprovided_scale = ui.context().signal(Some(-1));

    let outer_theme = ui.context().signal(None);
    let outer_scale = ui.context().signal(None);

    let shadowed_theme = ui.context().signal(None);
    let shadowed_scale = ui.context().signal(None);
    let shadowed_click = ui.context().signal(None);

    let branch_theme = ui.context().signal(None);
    let branch_scale = ui.context().signal(None);

    let sibling_theme = ui.context().signal(None);
    let sibling_scale = ui.context().signal(None);

    let view = ui.mount(component(move |_| {
        div()
            .child(ContextProbe {
                seen_theme: unprovided_theme,
                seen_scale: unprovided_scale,
                clicked_theme: None,
            })
            .child(provide_context(
                ThemeName("light"),
                provide_context(
                    AccentScale(100),
                    div()
                        .child(ContextProbe {
                            seen_theme: outer_theme,
                            seen_scale: outer_scale,
                            clicked_theme: None,
                        })
                        .child(provide_context(
                            ThemeName("dark"),
                            div()
                                .child(ContextProbe {
                                    seen_theme: shadowed_theme,
                                    seen_scale: shadowed_scale,
                                    clicked_theme: Some(shadowed_click),
                                })
                                .child_when(branch_open, move || ContextProbe {
                                    seen_theme: branch_theme,
                                    seen_scale: branch_scale,
                                    clicked_theme: None,
                                }),
                        ))
                        .child(ContextProbe {
                            seen_theme: sibling_theme,
                            seen_scale: sibling_scale,
                            clicked_theme: None,
                        }),
                ),
            ))
    }))?;

    // Before providing context, ancestor reads return None.
    assert_eq!(*ui.context().read(unprovided_theme)?, None);
    assert_eq!(*ui.context().read(unprovided_scale)?, None);

    // Outer context delivers ThemeName("light") and AccentScale(100).
    assert_eq!(*ui.context().read(outer_theme)?, Some("light"));
    assert_eq!(*ui.context().read(outer_scale)?, Some(100));

    // Inner provider shadows ThemeName("dark") while preserving outer AccentScale(100).
    assert_eq!(*ui.context().read(shadowed_theme)?, Some("dark"));
    assert_eq!(*ui.context().read(shadowed_scale)?, Some(100));

    // Sibling after the inner provider still sees ThemeName("light"), not "dark".
    assert_eq!(*ui.context().read(sibling_theme)?, Some("light"));
    assert_eq!(*ui.context().read(sibling_scale)?, Some(100));

    // Callback execution preserves shadowed context.
    let root = ui.root(view)?;
    let root_children: Vec<_> = ui.children(view, root)?.collect();
    let provided_div = root_children[1];
    let provided_children: Vec<_> = ui.children(view, provided_div)?.collect();
    let shadowed_container = provided_children[1];
    let shadowed_probe = ui
        .children(view, shadowed_container)?
        .next()
        .expect("shadowed probe node");
    assert!(ui.click(view, shadowed_probe)?);
    assert_eq!(*ui.context().read(shadowed_click)?, Some("dark"));

    // Dynamic `child_when` mounted later inherits ancestor + shadowed context.
    assert_eq!(*ui.context().read(branch_theme)?, None);
    ui.context().set(branch_open, true)?;
    ui.flush()?;
    assert_eq!(*ui.context().read(branch_theme)?, Some("dark"));
    assert_eq!(*ui.context().read(branch_scale)?, Some(100));

    Ok(())
}

#[test]
fn derived_combines_signals_and_properties_deduplicates_chains_and_cleans_up_on_unmount()
-> Result<()> {
    let mut ui = Ui::new();
    let root_val = ui.context().signal(2);
    let offset_b = ui.context().signal(5);
    let prop_offset = Property::from_signal(offset_b, |&v| v * 10);
    let use_offset = ui.context().signal(true);

    let sum_evals = Rc::new(Cell::new(0));
    let downstream_notifies = Rc::new(Cell::new(0));

    // App-owned diamond + property derived graph:
    // left = root_val * 2
    // right = root_val + 3
    // sum = left + right  (should evaluate ONCE per root_val change)
    let left = ui
        .context()
        .derived(move |cx| Ok(*cx.read(root_val)? * 2))?;
    let right = ui
        .context()
        .derived(move |cx| Ok(*cx.read(root_val)? + 3))?;
    let sum_evals_ref = Rc::clone(&sum_evals);
    let sum = ui.context().derived(move |cx| {
        sum_evals_ref.set(sum_evals_ref.get() + 1);
        Ok(*cx.read(left)? + *cx.read(right)?)
    })?;

    // Chained derived that collapses sum via integer division (deduplication test).
    let bucket = ui.context().derived(move |cx| Ok(*cx.read(sum)? / 10))?;
    let downstream_ref = Rc::clone(&downstream_notifies);
    let sub = ui.context().subscribe(bucket, move |_| {
        downstream_ref.set(downstream_ref.get() + 1);
    })?;

    // Dynamic dependency switching + Property<T> input:
    // Computes root_val + prop_offset when use_offset=true, else 999.
    let dynamic_prop = ui.context().derived(move |cx| {
        if *cx.read(use_offset)? {
            Ok(*cx.read(root_val)? + cx.read_prop(&prop_offset)?)
        } else {
            Ok(999)
        }
    })?;

    // Initial values: root_val=2 => left=4, right=5, sum=9, bucket=0, dynamic_prop=52.
    assert_eq!(*ui.context().read(sum)?, 9);
    assert_eq!(*ui.context().read(bucket)?, 0);
    assert_eq!(*ui.context().read(dynamic_prop)?, 52);
    assert_eq!(sum_evals.get(), 1);

    // Changing root_val triggers diamond update: left & right run before sum runs ONCE.
    // root_val=3 => left=6, right=6, sum=12, bucket=1.
    ui.context().set(root_val, 3)?;
    ui.flush()?;
    assert_eq!(*ui.context().read(sum)?, 12);
    assert_eq!(*ui.context().read(bucket)?, 1);
    assert_eq!(sum_evals.get(), 2);
    assert_eq!(downstream_notifies.get(), 1);

    // Changing root_val=4 => left=8, right=7, sum=15, bucket stays 1 -> subscriber NOT notified.
    ui.context().set(root_val, 4)?;
    ui.flush()?;
    assert_eq!(*ui.context().read(sum)?, 15);
    assert_eq!(*ui.context().read(bucket)?, 1);
    assert_eq!(sum_evals.get(), 3);
    assert_eq!(downstream_notifies.get(), 1);

    // Updating underlying signal of Property<T> updates derived reading that Property.
    ui.context().set(offset_b, 6)?;
    ui.flush()?;
    assert_eq!(*ui.context().read(dynamic_prop)?, 64);

    // Switching branch stops tracking prop_offset until enabled again.
    ui.context().set(use_offset, false)?;
    ui.flush()?;
    assert_eq!(*ui.context().read(dynamic_prop)?, 999);
    ui.context().set(offset_b, 8)?;
    ui.flush()?;
    assert_eq!(*ui.context().read(dynamic_prop)?, 999);
    ui.context().set(use_offset, true)?;
    ui.flush()?;
    assert_eq!(*ui.context().read(dynamic_prop)?, 84);

    ui.context().unsubscribe(sub)?;

    // Component-owned derived signal is created inside mount and cleaned up on unmount.
    let component_evals = Rc::new(Cell::new(0));
    let component_evals_ref = Rc::clone(&component_evals);
    let baseline_signals = {
        let _ = root_val;
        // Count via removing temporary signal? Read Runtime signal count indirectly via behavior below.
        // We verify cleanup by observing component_evals stops incrementing after unmount.
        component_evals.get()
    };
    assert_eq!(baseline_signals, 0);

    let mounted_value = ui.context().signal(0);
    let view = ui.mount(component(move |cx| {
        let eval_count = Rc::clone(&component_evals_ref);
        let derived = cx
            .derived(move |rcx| {
                eval_count.set(eval_count.get() + 1);
                Ok(*rcx.read(root_val)? * 100)
            })
            .expect("component derived");
        cx.subscribe(derived, move |_| {}).ok();
        let initial = *cx.read(derived).expect("derived value");
        let _ = cx.set(mounted_value, initial);
        div().size(px(10.0))
    }))?;

    assert_eq!(*ui.context().read(mounted_value)?, 400);
    assert_eq!(component_evals.get(), 1);

    ui.context().set(root_val, 5)?;
    ui.flush()?;
    assert_eq!(component_evals.get(), 2);

    ui.unmount(view)?;
    ui.context().set(root_val, 6)?;
    ui.flush()?;
    assert_eq!(
        component_evals.get(),
        2,
        "component-owned derived signal must stop recomputing after unmount"
    );

    Ok(())
}

#[test]
fn on_focus_visible_distinguishes_keyboard_semantic_pointer_and_window_focus() -> Result<()> {
    let mut ui = Ui::new();
    let events: Rc<std::cell::RefCell<Vec<(&'static str, bool)>>> = Default::default();
    let focus_events: Rc<std::cell::RefCell<Vec<&'static str>>> = Default::default();

    let events_a = Rc::clone(&events);
    let events_b = Rc::clone(&events);
    let focus_a = Rc::clone(&focus_events);
    let focus_a_blur = Rc::clone(&focus_events);

    let view = ui.mount(component(move |_| {
        div()
            .child(
                div()
                    .focusable()
                    .size(px(40.0))
                    .on_focus(move |_| {
                        focus_a.borrow_mut().push("focus:A");
                        Ok(())
                    })
                    .on_blur(move |_| {
                        focus_a_blur.borrow_mut().push("blur:A");
                        Ok(())
                    })
                    .on_focus_visible(move |visible, _| {
                        events_a.borrow_mut().push(("A", visible));
                        Ok(())
                    }),
            )
            .child(
                div()
                    .focusable()
                    .size(px(40.0))
                    .on_focus_visible(move |visible, _| {
                        events_b.borrow_mut().push(("B", visible));
                        Ok(())
                    }),
            )
    }))?;

    accept_layout(&mut ui, view, 100.0, 100.0)?;
    let root = ui.root(view)?;
    let children: Vec<_> = ui.children(view, root)?.collect();
    let node_a = children[0];
    let node_b = children[1];

    // 1. Tab focuses A with focus-visible indicator active.
    assert!(ui.dispatch_key(view, &tab_down())?);
    assert_eq!(ui.focused(view)?, Some(node_a));
    assert_eq!(*events.borrow(), vec![("A", true)]);
    assert_eq!(*focus_events.borrow(), vec!["focus:A"]);

    // 2. Pointer click on already keyboard-focused A clears focus_visible without re-firing on_focus.
    let click_a = pointer_sample(1, 10.0, 10.0);
    ui.dispatch_pointer(view, Down(click_a, Primary))?;
    ui.dispatch_pointer(view, Up(click_a, Primary))?;
    assert_eq!(ui.focused(view)?, Some(node_a));
    assert_eq!(*events.borrow(), vec![("A", true), ("A", false)]);
    assert_eq!(*focus_events.borrow(), vec!["focus:A"]);

    // 3. Pointer click on B focuses B without activating focus-visible.
    let click_b = pointer_sample(1, 10.0, 50.0);
    ui.dispatch_pointer(view, Down(click_b, Primary))?;
    ui.dispatch_pointer(view, Up(click_b, Primary))?;
    assert_eq!(ui.focused(view)?, Some(node_b));
    assert_eq!(*events.borrow(), vec![("A", true), ("A", false)]);
    assert_eq!(*focus_events.borrow(), vec!["focus:A", "blur:A"]);

    // 4. Tab wraps from B to A, firing focus_visible(true) on A.
    assert!(ui.dispatch_key(view, &tab_down())?);
    assert_eq!(ui.focused(view)?, Some(node_a));
    assert_eq!(
        *events.borrow(),
        vec![("A", true), ("A", false), ("A", true)]
    );

    // 5. Tab moves from A to B: A gets false, B gets true.
    assert!(ui.dispatch_key(view, &tab_down())?);
    assert_eq!(ui.focused(view)?, Some(node_b));
    assert_eq!(
        *events.borrow(),
        vec![
            ("A", true),
            ("A", false),
            ("A", true),
            ("A", false),
            ("B", true)
        ]
    );

    // 6. Window loses and regains keyboard focus: emits ("B", false) then ("B", true).
    ui.set_window_keyboard_focus(view, false)?;
    assert_eq!(
        *events.borrow(),
        vec![
            ("A", true),
            ("A", false),
            ("A", true),
            ("A", false),
            ("B", true),
            ("B", false)
        ]
    );
    ui.set_window_keyboard_focus(view, true)?;
    assert_eq!(
        *events.borrow(),
        vec![
            ("A", true),
            ("A", false),
            ("A", true),
            ("A", false),
            ("B", true),
            ("B", false),
            ("B", true)
        ]
    );

    // 7. Pointer click on A while B had visible focus turns off B's visible focus without turning on A's.
    ui.dispatch_pointer(view, Down(click_a, Primary))?;
    ui.dispatch_pointer(view, Up(click_a, Primary))?;
    assert_eq!(
        *events.borrow(),
        vec![
            ("A", true),
            ("A", false),
            ("A", true),
            ("A", false),
            ("B", true),
            ("B", false),
            ("B", true),
            ("B", false)
        ]
    );

    // 8. SemanticAction::Focus activates focus-visible on B.
    assert!(ui.dispatch_semantic_action(view, node_b, SemanticAction::Focus)?);
    assert_eq!(
        *events.borrow(),
        vec![
            ("A", true),
            ("A", false),
            ("A", true),
            ("A", false),
            ("B", true),
            ("B", false),
            ("B", true),
            ("B", false),
            ("B", true)
        ]
    );

    Ok(())
}

#[test]
fn unmounting_focused_component_runs_blur_before_releasing_scope_signals() -> Result<()> {
    let mut ui = Ui::new();
    let mounted = ui.context().signal(true);
    let focus_within_events = Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
    let blur_results = Rc::new(std::cell::RefCell::new(Vec::<Result<(), String>>::new()));
    let blur_redirect_target = solor::FocusHandle::new();

    let fw = Rc::clone(&focus_within_events);
    let br = Rc::clone(&blur_results);

    let view = ui.mount(component(move |_| {
        let fw = Rc::clone(&fw);
        let br = Rc::clone(&br);
        div()
            .size(px(120.0))
            .on_focus_within(move |inside, _| {
                fw.borrow_mut().push(inside);
                Ok(())
            })
            .child_when(mounted, move || {
                let br = Rc::clone(&br);
                component(move |cx| {
                    let focus_visible = cx.signal(false);
                    let br = Rc::clone(&br);
                    div()
                        .flex_col()
                        .child(
                            div()
                                .focusable()
                                .size(px(40.0))
                                .on_focus_visible(move |v, cx| cx.set(focus_visible, v))
                                .on_blur(move |cx| {
                                    // Writing to the component-scoped signal must succeed during
                                    // subtree unmount; redirecting to a dying sibling must not
                                    // leave focus dangling on a retired node.
                                    let res = cx.set(focus_visible, false);
                                    br.borrow_mut().push(res.map_err(|e| format!("{e:#}")));
                                    let _ = cx.focus(blur_redirect_target);
                                    Ok(())
                                })
                                .on_click(move |cx| cx.set(mounted, false)),
                        )
                        .child(div().track_focus(blur_redirect_target).size(px(40.0)))
                })
            })
    }))?;

    accept_layout(&mut ui, view, 120.0, 120.0)?;

    // Tab focuses the inner button and triggers focus_within(true) on the surviving parent.
    assert!(ui.dispatch_key(view, &tab_down())?);
    assert!(ui.focused(view)?.is_some());
    assert_eq!(*focus_within_events.borrow(), vec![true]);

    // Clicking the focused button triggers its own conditional unmount.
    let click = pointer_sample(1, 20.0, 20.0);
    ui.dispatch_pointer(view, Down(click, Primary))?;
    ui.dispatch_pointer(view, Up(click, Primary))?;
    ui.flush()?;

    assert_eq!(ui.focused(view)?, None);
    assert_eq!(*blur_results.borrow(), vec![Ok(())]);
    assert_eq!(*focus_within_events.borrow(), vec![true, false]);
    Ok(())
}

#[test]
fn signal_map_projects_by_reference_and_drives_text_style_child_when_and_frame_gate() -> Result<()>
{
    struct NonCloneState {
        zh: bool,
        count: i64,
    }

    let mut ui = Ui::new();
    let state = ui.context().signal(NonCloneState {
        zh: false,
        count: 1,
    });
    let open = ui.context().signal(false);
    let ticks = Rc::new(Cell::new(0usize));
    let ticks_cb = Rc::clone(&ticks);

    let view = ui.mount(component(move |_| {
        let ticks_cb = Rc::clone(&ticks_cb);
        div()
            .w(px(240.0))
            .h(px(120.0))
            .flex_col()
            .child(
                div()
                    .w(state.map(|s| if s.zh { px(160.0) } else { px(80.0) }))
                    .h(px(24.0))
                    .child(solor::text(
                        state.map(|s| if s.zh { "浅色" } else { "Light" }),
                    )),
            )
            .child(solor::text(state.map(|s| format!("Count: {}", s.count))))
            .child_when(open.map(|v| !*v), || solor::text("Fallback"))
            .on_frame_when(open.map(|v| !*v), move |_, _| {
                ticks_cb.set(ticks_cb.get() + 1);
                Ok(())
            })
    }))?;

    accept_layout(&mut ui, view, 240.0, 120.0)?;
    let frame_initial = ui.record_frame(view)?;
    assert!(frame_initial.requests_animation_frame());
    let texts_initial: Vec<String> = frame_initial
        .draws()
        .iter()
        .filter_map(|d| match d {
            solor::Draw::Text { paragraph, .. } => Some(paragraph.text.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(texts_initial, vec!["Light", "Count: 1", "Fallback"]);
    let root = ui.root(view)?;
    let first_child = ui.children(view, root)?.next().expect("first child");
    assert_eq!(
        ui.geometry(view, first_child).unwrap().metrics.size.width,
        px(80.0)
    );

    ui.dispatch_frame(view, std::time::Duration::from_millis(16))?;
    assert_eq!(ticks.get(), 1);

    // Mutate non-Clone state in place & flip `open` -> true (unmounts `child_when` & disables frame gate).
    {
        let mut cx = ui.context();
        cx.update_in_place(state, |s| {
            s.zh = true;
            s.count = 42;
        })?;
        cx.set(open, true)?;
    }
    accept_layout(&mut ui, view, 240.0, 120.0)?;
    let frame_updated = ui.record_frame(view)?;
    assert!(!frame_updated.requests_animation_frame());
    let texts_updated: Vec<String> = frame_updated
        .draws()
        .iter()
        .filter_map(|d| match d {
            solor::Draw::Text { paragraph, .. } => Some(paragraph.text.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(texts_updated, vec!["浅色", "Count: 42"]);
    assert_eq!(
        ui.geometry(view, first_child).unwrap().metrics.size.width,
        px(160.0)
    );

    ui.dispatch_frame(view, std::time::Duration::from_millis(32))?;
    assert_eq!(ticks.get(), 1);
    Ok(())
}

#[test]
fn signal_derived_memoizes_and_deduplicates_updates() -> Result<()> {
    let mut ui = Ui::new();
    let count = ui.context().signal(0_i64);
    let runs = Rc::new(Cell::new(0usize));
    let runs_cb = Rc::clone(&runs);

    let view = ui.mount(component(move |cx| {
        let is_even = count.derived(cx, |n| n % 2 == 0).expect("derived signal");
        let runs_cb = Rc::clone(&runs_cb);
        let label = cx
            .derived(move |r| {
                runs_cb.set(runs_cb.get() + 1);
                Ok(solor::SharedString::from(if *r.read(is_even)? {
                    "even"
                } else {
                    "odd"
                }))
            })
            .expect("label derived");
        div().size(px(80.0)).child(solor::text(label))
    }))?;

    accept_layout(&mut ui, view, 80.0, 80.0)?;
    let initial_runs = runs.get();

    // 0 -> 2 keeps `is_even == true`: downstream derived must NOT rerun.
    {
        let mut cx = ui.context();
        cx.set(count, 2)?;
    }
    ui.flush()?;
    assert_eq!(runs.get(), initial_runs);

    // 2 -> 3 flips `is_even` to `false`: downstream derived runs once.
    {
        let mut cx = ui.context();
        cx.set(count, 3)?;
    }
    ui.flush()?;
    assert_eq!(runs.get(), initial_runs + 1);
    Ok(())
}
