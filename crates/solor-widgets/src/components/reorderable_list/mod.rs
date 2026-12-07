//! Scrollable vertical reorderable list with smooth displacement animations, variable row
//! heights, drag handles ([`ReorderHandle`]), edge autoscroll, and keyboard reordering.
pub mod state;

use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, FocusHandle, IntoElement, ListItems, Pixels,
    ReadContext, Render, Rgba, SharedString, Signal, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    layout::Origin,
    px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, Property, Transform},
};
use state::ReorderSetup;
pub use state::{ReorderEvent, ReorderState, apply_reorder};

use super::{
    ScrollArea, ScrollAreaAxis,
    shared::{
        PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
        read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_background,
        resolved_border_fill, resolved_color, resolved_px, resolved_shadows,
        validate_component_style,
    },
};
use crate::{
    style::{MaterialMode, Part, StylePatch, WidgetStyled},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

const REORDER_PARTS: &[&str] = &["viewport", "row", "handle", "indicator"];

/// Sub-part selectors exposed by [`ReorderableList`] via [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReorderableListPart {
    /// Scrollable outer list viewport.
    Viewport,
    /// Individual row wrapper container.
    Row,
    /// Interactive drag grip target ([`ReorderHandle`]).
    Handle,
    /// Insertion accent indicator token slot.
    Indicator,
}

impl Part for ReorderableListPart {
    fn name(&self) -> &str {
        match self {
            Self::Viewport => "viewport",
            Self::Row => "row",
            Self::Handle => "handle",
            Self::Indicator => "indicator",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ReorderVisual {
    viewport_padding: Pixels,
    viewport_gap: Pixels,
    viewport_radius: Pixels,
    viewport_bg: Fill,
    row_radius: Pixels,
    row_bg: Fill,
    row_border_width: Pixels,
    row_border_style: BorderStyle,
    row_border_fill: Fill,
    row_shadows: Rc<[BoxShadow]>,
    row_outline_style: BorderStyle,
    row_outline_width: AbsoluteLength,
    row_outline_offset: AbsoluteLength,
    row_outline_color: Rgba,
    handle_padding: Pixels,
    handle_radius: Pixels,
    handle_bg: Fill,
    handle_fg: Rgba,
}

impl ReorderVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            viewport_padding: px(4.0),
            viewport_gap: px(8.0),
            viewport_radius: px(10.0),
            viewport_bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            row_radius: px(10.0),
            row_bg: Fill::Solid(rgb(0xffffff)),
            row_border_width: px(1.0),
            row_border_style: BorderStyle::Solid,
            row_border_fill: Fill::Solid(err),
            row_shadows: Rc::from([]),
            row_outline_style: BorderStyle::None,
            row_outline_width: px(0.0).into(),
            row_outline_offset: px(0.0).into(),
            row_outline_color: Rgba::new(0, 0, 0, 0),
            handle_padding: px(6.0),
            handle_radius: px(6.0),
            handle_bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            handle_fg: err,
        }
    }
}

#[derive(Clone)]
struct ReorderConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

impl ReorderConfig {
    fn compute(
        &self,
        r: &ReadContext<'_>,
        row_selected: bool,
        row_focus_visible: bool,
        handle_hovered: bool,
    ) -> Result<ReorderVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<ReorderVisual, StyleError> {
            let recipe = state.styles.recipe("reorderable_list")?;
            if recipe
                .parts
                .iter()
                .any(|part| !REORDER_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "reorderable_list.parts",
                    "unsupported reorderable_list part",
                ));
            }
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                REORDER_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, REORDER_PARTS)?;
            }
            let resolve = |part: Option<&str>, selected: bool, fv: bool, hovered: bool| {
                let states = build_state_selector(false, hovered, false, fv, selected, false);
                resolve_with_layers(
                    recipe,
                    self.variant.as_deref(),
                    material_mode,
                    None,
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    &states,
                    part,
                )
            };

            let vp = resolve(Some("viewport"), false, false, false)?;
            let row = resolve(Some("row"), row_selected, row_focus_visible, false)?;
            let handle = resolve(Some("handle"), false, false, handle_hovered)?;
            let (row_outline_style, row_outline_width, row_outline_offset, row_outline_color) =
                focus_ring(row_focus_visible, false, &row.focus_ring_color);
            let transparent = Rgba::new(0, 0, 0, 0);

            Ok(ReorderVisual {
                viewport_padding: resolved_px(&vp.padding_left, 4.0),
                viewport_gap: resolved_px(&vp.gap, 8.0),
                viewport_radius: resolved_px(&vp.radius, 10.0),
                viewport_bg: resolved_background(&vp, transparent),
                row_radius: resolved_px(&row.radius, 10.0),
                row_bg: resolved_background(&row, rgb(0xffffff)),
                row_border_width: resolved_px(&row.border_width, 1.0),
                row_border_style: row.border_style.unwrap_or(BorderStyle::Solid),
                row_border_fill: resolved_border_fill(&row, rgb(0xd9d9d9)),
                row_shadows: resolved_shadows(&row.shadows),
                row_outline_style,
                row_outline_width,
                row_outline_offset,
                row_outline_color,
                handle_padding: resolved_px(&handle.padding_left, 6.0),
                handle_radius: resolved_px(&handle.radius, 6.0),
                handle_bg: resolved_background(&handle, transparent),
                handle_fg: resolved_color(&handle.foreground, rgb(0x6b7280)),
            })
        };

        Ok(build().unwrap_or_else(|_| ReorderVisual::error_fallback()))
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
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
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
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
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

    /// Overrides the active material mode.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a dynamic material mode signal.
    pub fn material_mode_signal(mut self, mode: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(mode);
        self
    }

    /// Attaches a theme scope layer to this widget.
    pub fn scope(mut self, scope: impl Into<ThemeScope>) -> Self {
        self.scopes.push(scope.into());
        self
    }

    /// Pins this widget to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Binds a reactive [`StylePatch`] override signal.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates variant, part overrides, and scopes against `ctx` and `styles`.
    pub fn validate(
        &self,
        ctx: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            ctx,
            styles,
            "reorderable_list",
            REORDER_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for ReorderableList {
    type Part = ReorderableListPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for ReorderableList {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));

        let cfg = ReorderConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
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
                let cfg = cfg.clone();
                move |r| cfg.compute(r, false, false, false)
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
                let cfg = cfg.clone();
                let render_row = Rc::clone(&render_row);
                move |key: SharedString| {
                    let state = state.clone();
                    let cfg = cfg.clone();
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
                                let cfg = cfg.clone();
                                move |r| {
                                    cfg.compute(
                                        r,
                                        *r.read(is_dragging)?,
                                        *r.read(focus_visible)?,
                                        *r.read(handle_hovered)?,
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
                            .border_style(Property::from_signal(row_visual, |v| v.row_border_style))
                            .border_fill(Property::from_signal(row_visual, |v| {
                                v.row_border_fill.clone()
                            }))
                            .shadow(Property::from_signal(row_visual, |v| v.row_shadows.clone()))
                            .child(inner_content);

                        // Unbordered/unpadded outer shell keeps `paint_cx.view_bounds()` identical
                        // to Taffy's layout box so border insets never accumulate across rows.
                        let mut row_node =
                            div()
                                .w_full()
                                .flex_shrink(0.0)
                                .outline_style(Property::from_signal(row_visual, |v| {
                                    v.row_outline_style
                                }))
                                .outline_width(Property::from_signal(row_visual, |v| {
                                    v.row_outline_width
                                }))
                                .outline_offset(Property::from_signal(row_visual, |v| {
                                    v.row_outline_offset
                                }))
                                .outline_color(Property::from_signal(row_visual, |v| {
                                    v.row_outline_color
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
        div()
            .w_full()
            .h_full()
            .rounded(Property::from_signal(base_visual, |v| {
                AbsoluteLength::from(v.viewport_radius)
            }))
            .bg(Property::from_signal(base_visual, |v| {
                Background::Fixed(v.viewport_bg.clone())
            }))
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
            .child(
                ScrollArea::new(track)
                    .scroll_handle(&scroll_handle)
                    .axis(ScrollAreaAxis::Vertical)
                    .w_full()
                    .h_full(),
            )
    }
}
