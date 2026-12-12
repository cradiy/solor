//! Scrollable vertical reorderable list with smooth displacement animations, variable row
//! heights, drag handles ([`ReorderHandle`]), edge autoscroll, and keyboard reordering.
pub mod state;

use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, FocusHandle, IntoElement, ListItems, Pixels,
    ReadContext, Render, Rgba, SharedString, Signal, StyleRefinement, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    layout::Origin,
    px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property, Transform},
};
use state::ReorderSetup;
pub use state::{ReorderEvent, ReorderState, apply_reorder};

use super::{ScrollArea, ScrollAreaAxis};
use crate::appearance::{
    ReorderRowState, ReorderableListSpec, ReorderableListStyle, UnstyledTheme, WidgetTheme,
    WidgetThemeRuntime, resolve_widget_theme,
};

type ReorderableListStyleHook =
    Rc<dyn Fn(&mut ReorderableListStyle, ReorderRowState, &ReadContext<'_>) -> Result<()>>;
type ReorderableListDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

#[derive(Clone)]
struct ReorderResolver {
    runtime: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    style_hook: Option<ReorderableListStyleHook>,
}

impl ReorderResolver {
    fn resolve(&self, r: &ReadContext<'_>, state: ReorderRowState) -> Result<ReorderableListStyle> {
        let spec = ReorderableListSpec {
            variant: self.variant.as_deref(),
        };
        let mut style = match self.runtime {
            Some(rt) => r
                .read(rt.state_signal())?
                .theme
                .reorderable_list_style(spec, state),
            None => UnstyledTheme.reorderable_list_style(spec, state),
        };
        if let Some(hook) = &self.style_hook {
            hook(&mut style, state, r)?;
        }
        Ok(style)
    }
}

/// Interactive drag grip target for a row inside [`ReorderableList`].
///
/// Captures the pointer on press and starts an immediate drag on `id`.
pub struct ReorderHandle {
    state: ReorderState,
    id: SharedString,
    content: AnyElement,
    accessible_label: Option<Property<SharedString>>,
}

impl ReorderHandle {
    /// Creates a drag handle bound to `state` and row `id`, wrapping `content`.
    pub fn new(
        state: ReorderState,
        id: impl Into<SharedString>,
        content: impl IntoElement,
    ) -> Self {
        Self {
            state,
            id: id.into(),
            content: content.into_element(),
            accessible_label: None,
        }
    }

    /// Sets the accessibility label reported on this handle.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }
}

impl Render for ReorderHandle {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let state = self.state;
        let id = self.id;
        let dragged_sig = state.dragged_item_signal();
        let is_grabbed = cx
            .derived({
                let id = id.clone();
                move |r| Ok(r.read(dragged_sig)?.as_ref() == Some(&id))
            })
            .expect("reorder handle grabbed");

        let mut node = div()
            .flex_shrink(0.0)
            .flex()
            .items_center()
            .justify_center()
            .cursor(Property::from_signal(is_grabbed, |&g| {
                if g { Cursor::Grabbing } else { Cursor::Grab }
            }))
            .role(Role::Button);
        if let Some(label) = self.accessible_label {
            node = node.label(label);
        }

        node.on_pointer_down({
            let state = state.clone();
            let id = id.clone();
            move |event, cx| {
                if !event.is_primary_action() {
                    return Ok(());
                }
                if state.begin_drag(
                    &id,
                    event.pointer_id(),
                    event.sample.position.y.get(),
                    true,
                    cx,
                )? {
                    cx.capture_pointer();
                }
                Ok(())
            }
        })
        .on_pointer_move({
            let state = state.clone();
            move |event, cx| {
                let _ = state.move_drag(event.pointer_id(), event.sample.position.y.get(), cx)?;
                Ok(())
            }
        })
        .on_pointer_up({
            let state = state.clone();
            move |event, cx| {
                if event.is_primary_action() {
                    state.end_drag(event.pointer_id(), event.sample.position.y.get(), cx)?;
                }
                Ok(())
            }
        })
        .on_pointer_cancel({
            let state = state.clone();
            move |pointer_id, cx| state.cancel_for_pointer(pointer_id, cx)
        })
        .on_blur(move |cx| state.cancel(cx))
        .child(self.content)
    }
}

/// Per-row context passed into [`ReorderableList`] row builders.
#[derive(Clone)]
pub struct ReorderRowContext {
    state: ReorderState,
    id: SharedString,
    index: Signal<usize>,
    is_dragging: Signal<bool>,
    handle_padding: Signal<Pixels>,
    handle_radius: Signal<Pixels>,
    handle_bg: Signal<Fill>,
    handle_fg: Signal<Rgba>,
    handle_hovered: Signal<bool>,
}

impl ReorderRowContext {
    /// Returns this row's stable identifier.
    pub fn id(&self) -> &SharedString {
        &self.id
    }

    /// Returns a reactive signal carrying this row's current 0-based order index.
    pub fn index_signal(&self) -> Signal<usize> {
        self.index
    }

    /// Returns a signal that is `true` while this row is actively being dragged.
    pub fn is_dragging(&self) -> Signal<bool> {
        self.is_dragging
    }

    /// Wraps custom content as an immediate drag [`ReorderHandle`] for this row.
    pub fn handle(&self, content: impl IntoElement + 'static) -> ReorderHandle {
        ReorderHandle::new(self.state.clone(), self.id.clone(), content)
    }

    /// Builds a themed 6-dot vertical grip [`ReorderHandle`] for this row.
    pub fn default_handle(&self) -> ReorderHandle {
        let hovered = self.handle_hovered;
        let fg = self.handle_fg;
        let grip = div()
            .p(Property::from_signal(self.handle_padding, |&p| {
                AbsoluteLength::from(p)
            }))
            .rounded(Property::from_signal(self.handle_radius, |&r| {
                AbsoluteLength::from(r)
            }))
            .bg(Property::from_signal(self.handle_bg, |b| {
                Background::Fixed(b.clone())
            }))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .child(div().w(px(14.0)).h(px(18.0)).paint(move |paint_cx| {
                let dot_color = *paint_cx.read(fg)?;
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                let cx0 = w * 0.5 - 3.0;
                let cx1 = w * 0.5 + 3.0;
                let mid = h * 0.5;
                for dy in [-4.5_f32, 0.0, 4.5] {
                    paint_cx.fill_circle(
                        Origin {
                            x: px(cx0),
                            y: px(mid + dy),
                        },
                        px(1.35),
                        Fill::Solid(dot_color),
                    )?;
                    paint_cx.fill_circle(
                        Origin {
                            x: px(cx1),
                            y: px(mid + dy),
                        },
                        px(1.35),
                        Fill::Solid(dot_color),
                    )?;
                }
                Ok(())
            }));
        ReorderHandle::new(self.state.clone(), self.id.clone(), grip)
    }
}

type RowBuilder = Rc<dyn Fn(&SharedString, ReorderRowContext) -> AnyElement>;

/// Scrollable vertical list whose rows reorder smoothly by pointer drag or `Alt+ArrowUp`/`Alt+ArrowDown`.
pub struct ReorderableList {
    state: ReorderState,
    items: Signal<Vec<SharedString>>,
    render_row: RowBuilder,
    gap: Option<Pixels>,
    enabled: Property<bool>,
    handle_only: Property<bool>,
    transition_duration: Duration,
    accessible_label: Property<SharedString>,
    on_reorder: Option<state::ReorderCallback>,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<ReorderableListStyleHook>,
    decorator: Option<ReorderableListDecorator>,
}

impl ReorderableList {
    /// Creates a [`ReorderableList`] driven by `state` and an ordered `items` key signal.
    pub fn new<E: IntoElement + 'static>(
        state: ReorderState,
        items: Signal<Vec<SharedString>>,
        render_row: impl Fn(&SharedString, ReorderRowContext) -> E + 'static,
    ) -> Self {
        Self {
            state,
            items,
            render_row: Rc::new(move |id, ctx| render_row(id, ctx).into_element()),
            gap: None,
            enabled: Property::from(true),
            handle_only: Property::from(false),
            transition_duration: Duration::from_millis(180),
            accessible_label: Property::from(SharedString::from("Reorderable list")),
            on_reorder: None,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Overrides the vertical gap between rows.
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = Some(gap);
        self
    }

    /// Enables or disables reordering while keeping normal scrolling and row interaction active.
    pub fn enabled(mut self, enabled: impl Into<Property<bool>>) -> Self {
        self.enabled = enabled.into();
        self
    }

    /// When `true`, only explicit [`ReorderHandle`] targets initiate dragging; row bodies scroll normally.
    pub fn handle_only(mut self, handle_only: impl Into<Property<bool>>) -> Self {
        self.handle_only = handle_only.into();
        self
    }

    /// Sets the sibling displacement settle duration (`Duration::ZERO` disables animations).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Sets the accessible list label.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Registers a callback invoked when a drag or keyboard move proposes a reorder.
    pub fn on_reorder(
        mut self,
        handler: impl Fn(ReorderEvent, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_reorder = Some(Rc::new(handler));
        self
    }

    /// Selects a styled variant (`"default"` or `"plain"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Pins this widget to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`ReorderableListStyle`] before rendering.
    pub fn style_with(
        mut self,
        f: impl Fn(&mut ReorderableListStyle, ReorderRowState) + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`ReorderableListStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ReorderableListStyle, ReorderRowState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for ReorderableList {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for ReorderableList {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let explicit_theme = self.theme;
        let runtime = resolve_widget_theme(cx, explicit_theme);

        let resolver = ReorderResolver {
            runtime,
            variant: self.variant,
            style_hook: self.style_hook,
        };

        let enabled_prop = self.enabled;
        let is_enabled = cx
            .derived(move |r| Ok(r.read_prop(&enabled_prop)?))
            .expect("reorderable list enabled");

        let handle_only_prop = self.handle_only;
        let is_handle_only = cx
            .derived(move |r| Ok(r.read_prop(&handle_only_prop)?))
            .expect("reorderable list handle_only");

        let base_visual = cx
            .derived({
                let resolver = resolver.clone();
                move |r| resolver.resolve(r, ReorderRowState::default())
            })
            .expect("reorderable list base visual");

        let items = self.items;
        let state = self.state;
        let gap_override = self.gap;
        let transition_duration = self.transition_duration;
        let on_reorder = self.on_reorder;

        let sync_watch = cx
            .derived({
                let on_reorder = on_reorder.clone();
                move |r| {
                    let keys = r.read(items)?.clone();
                    let enabled = *r.read(is_enabled)?;
                    let handle_only = *r.read(is_handle_only)?;
                    let gap = gap_override.unwrap_or(r.read(base_visual)?.viewport_gap);
                    Ok((keys, enabled, handle_only, gap, on_reorder.is_some()))
                }
            })
            .expect("reorderable list sync");

        // Synchronize item order and gap synchronously inside a lightweight derived consumer.
        let gap_sig = cx
            .derived({
                let state = state.clone();
                let on_reorder = on_reorder.clone();
                move |r| {
                    let (keys, enabled, handle_only, gap, _) = r.read(sync_watch)?.clone();
                    state.sync_derived(
                        keys,
                        gap,
                        enabled,
                        handle_only,
                        transition_duration,
                        on_reorder.clone(),
                    );
                    Ok(gap)
                }
            })
            .expect("reorderable list gap");

        // Keep row index signals synchronized whenever item order updates.
        let ordered_keys = cx.read(items).cloned().unwrap_or_default();
        let init_gap = gap_override.unwrap_or_else(|| {
            cx.read(base_visual)
                .map(|v| v.viewport_gap)
                .unwrap_or(px(8.0))
        });
        let _ = state.configure(
            ReorderSetup {
                items_signal: items,
                keys: ordered_keys,
                gap: init_gap,
                enabled: *cx.read(is_enabled).unwrap_or(&true),
                handle_only: *cx.read(is_handle_only).unwrap_or(&false),
                transition_duration,
                on_reorder: on_reorder.clone(),
            },
            cx,
        );

        let animating = state.animating_signal();
        let dragged_sig = state.dragged_item_signal();
        let elevated_sig = state.elevated_item_signal();
        let render_row = self.render_row;

        let track = div()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .p(Property::from_signal(base_visual, |v| {
                AbsoluteLength::from(v.viewport_padding)
            }))
            .gap(Property::from_signal(gap_sig, |&g| AbsoluteLength::from(g)))
            .keyed_children(ListItems::from(items), {
                let state = state.clone();
                let resolver = resolver.clone();
                let render_row = Rc::clone(&render_row);
                move |key: SharedString| {
                    let state = state.clone();
                    let resolver = resolver.clone();
                    let render_row = Rc::clone(&render_row);

                    solor::component(move |cx| {
                        let focus = FocusHandle::new();
                        let focus_visible = cx.signal(false);
                        let handle_hovered = cx.signal(false);

                        let is_dragging = cx
                            .derived({
                                let key = key.clone();
                                move |r| Ok(r.read(dragged_sig)?.as_ref() == Some(&key))
                            })
                            .expect("reorder row dragging");

                        let is_elevated = cx
                            .derived({
                                let key = key.clone();
                                move |r| Ok(r.read(elevated_sig)?.as_ref() == Some(&key))
                            })
                            .expect("reorder row elevated");

                        let row_visual = cx
                            .derived({
                                let resolver = resolver.clone();
                                move |r| {
                                    resolver.resolve(
                                        r,
                                        ReorderRowState {
                                            dragging: *r.read(is_dragging)?,
                                            focused: *r.read(focus_visible)?,
                                            handle_hovered: *r.read(handle_hovered)?,
                                        },
                                    )
                                }
                            })
                            .expect("reorder row visual");

                        let index_sig = cx
                            .derived({
                                let key = key.clone();
                                move |r| {
                                    Ok(r.read(items)?.iter().position(|k| *k == key).unwrap_or(0))
                                }
                            })
                            .expect("reorder row index");

                        let offset_y = state.row_offset_signal(&key, cx);
                        let transform_sig = cx
                            .derived(move |r| {
                                let dy = *r.read(offset_y)?;
                                if dy == 0.0 {
                                    Ok(Rc::from([]))
                                } else {
                                    Ok(Rc::from([Transform::Translate(
                                        px(0.0).into(),
                                        px(dy).into(),
                                    )]))
                                }
                            })
                            .expect("reorder row transform");

                        let handle_padding = cx
                            .derived(move |r| Ok(r.read(row_visual)?.handle_padding))
                            .expect("handle padding");
                        let handle_radius = cx
                            .derived(move |r| Ok(r.read(row_visual)?.handle_radius))
                            .expect("handle radius");
                        let handle_bg = cx
                            .derived(move |r| Ok(r.read(row_visual)?.handle_bg.clone()))
                            .expect("handle bg");
                        let handle_fg = cx
                            .derived(move |r| Ok(r.read(row_visual)?.handle_fg))
                            .expect("handle fg");

                        let row_ctx = ReorderRowContext {
                            state: state.clone(),
                            id: key.clone(),
                            index: index_sig,
                            is_dragging,
                            handle_padding,
                            handle_radius,
                            handle_bg,
                            handle_fg,
                            handle_hovered,
                        };
                        let inner_content = render_row(&key, row_ctx);

                        let row_card = div()
                            .w_full()
                            .rounded(Property::from_signal(row_visual, |v| {
                                AbsoluteLength::from(v.row_radius)
                            }))
                            .bg(Property::from_signal(row_visual, |v| {
                                Background::Fixed(v.row_bg.clone())
                            }))
                            .border(Property::from_signal(row_visual, |v| {
                                AbsoluteLength::from(v.row_border_width)
                            }))
                            .border_style(Property::from_signal(row_visual, |v| {
                                if v.row_border_width.get() > 0.0 {
                                    v.row_border_style
                                } else {
                                    BorderStyle::None
                                }
                            }))
                            .border_color(Property::from_signal(row_visual, |v| v.row_border_color))
                            .shadow(Property::from_signal(row_visual, |v| v.row_shadows.clone()))
                            .child(inner_content);

                        // Unbordered/unpadded outer shell keeps `paint_cx.view_bounds()` identical
                        // to Taffy's layout box so border insets never accumulate across rows.
                        let mut row_node =
                            div()
                                .w_full()
                                .flex_shrink(0.0)
                                .outline_style(Property::from_signal(row_visual, |v| {
                                    v.row_focus_ring.style
                                }))
                                .outline_width(Property::from_signal(row_visual, |v| {
                                    AbsoluteLength::from(v.row_focus_ring.width)
                                }))
                                .outline_offset(Property::from_signal(row_visual, |v| {
                                    AbsoluteLength::from(v.row_focus_ring.offset)
                                }))
                                .outline_color(Property::from_signal(row_visual, |v| {
                                    v.row_focus_ring.color
                                }))
                                .transform(Property::from_signal(transform_sig, Clone::clone))
                                .z_index(Property::from_signal(is_elevated, |&e| {
                                    if e { 100 } else { 0 }
                                }))
                                .role(Role::ListItem)
                                .tab_stop(true)
                                .track_focus(focus)
                                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                                .paint({
                                    let state = state.clone();
                                    let key = key.clone();
                                    move |paint_cx| {
                                        state.record_row(&key, paint_cx.view_bounds());
                                        Ok(())
                                    }
                                })
                                .on_key_down({
                                    let state = state.clone();
                                    let key = key.clone();
                                    move |event, cx| {
                                        if event.state != KeyState::Down {
                                            return Ok(());
                                        }
                                        if event.key == Key::Named(NamedKey::Escape) {
                                            state.cancel(cx)?;
                                            return Ok(());
                                        }
                                        if event.modifiers.alt {
                                            let delta = if event.key == Key::ArrowUp
                                                || event.key == Key::Named(NamedKey::ArrowUp)
                                            {
                                                Some(-1_isize)
                                            } else if event.key == Key::ArrowDown
                                                || event.key == Key::Named(NamedKey::ArrowDown)
                                            {
                                                Some(1_isize)
                                            } else {
                                                None
                                            };
                                            if let Some(d) = delta
                                                && state.move_by_step(&key, d, cx)?
                                            {
                                                cx.prevent_default();
                                            }
                                        }
                                        Ok(())
                                    }
                                })
                                .on_pointer_down({
                                    let state = state.clone();
                                    let key = key.clone();
                                    move |event, cx| {
                                        if !event.is_primary_action() || state.handle_only() {
                                            return Ok(());
                                        }
                                        if state.begin_drag(
                                            &key,
                                            event.pointer_id(),
                                            event.sample.position.y.get(),
                                            false,
                                            cx,
                                        )? {
                                            cx.capture_pointer();
                                        }
                                        Ok(())
                                    }
                                })
                                .on_pointer_move({
                                    let state = state.clone();
                                    move |event, cx| {
                                        let _ = state.move_drag(
                                            event.pointer_id(),
                                            event.sample.position.y.get(),
                                            cx,
                                        )?;
                                        Ok(())
                                    }
                                })
                                .on_pointer_up({
                                    let state = state.clone();
                                    move |event, cx| {
                                        if event.is_primary_action() {
                                            state.end_drag(
                                                event.pointer_id(),
                                                event.sample.position.y.get(),
                                                cx,
                                            )?;
                                        }
                                        Ok(())
                                    }
                                })
                                .on_pointer_cancel({
                                    let state = state.clone();
                                    move |pointer_id, cx| state.cancel_for_pointer(pointer_id, cx)
                                })
                                .on_blur({
                                    let state = state.clone();
                                    move |cx| state.cancel(cx)
                                });

                        row_node = row_node.child(row_card);
                        row_node
                    })
                }
            });

        let scroll_handle = state.scroll_handle();
        let mut scroll_area = ScrollArea::new(track)
            .scroll_handle(&scroll_handle)
            .axis(ScrollAreaAxis::Vertical)
            .w_full()
            .h_full();
        if let Some(rt) = explicit_theme {
            scroll_area = scroll_area.theme(rt);
        }

        let mut root = div()
            .bind_base_style(base_visual, true, |v, s| {
                s.w_full()
                    .h_full()
                    .rounded(v.viewport_radius)
                    .bg(Background::Fixed(v.viewport_bg.clone()))
            })
            .role(Role::List)
            .label(self.accessible_label)
            .paint({
                let state = state.clone();
                move |paint_cx| {
                    state.record_viewport(paint_cx.view_bounds());
                    Ok(())
                }
            })
            .on_frame_when(animating, {
                let state = state.clone();
                move |dt, cx| state.tick(dt, cx)
            })
            .on_key_down(move |event, cx| {
                if event.state == KeyState::Down && event.key == Key::Named(NamedKey::Escape) {
                    state.cancel(cx)?;
                }
                Ok(())
            })
            .child(scroll_area);

        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            return decorator(root, cx).unwrap_or_else(|_| div().into_element());
        }
        root.into_element()
    }
}
