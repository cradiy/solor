//! Resolves local and inherited style inputs for retained element bodies.
use super::*;
use crate::{Ink, style::Property};

pub(super) struct PreparedStyle {
    pub scroll_axes: crate::pointer::ScrollAxes,
    pub shadows: Option<Box<shadow::Shadows>>,
    pub outline: Option<Box<outline::MountedOutline>>,
    pub border: Option<Rc<crate::style::BorderPaint>>,
    pub background: Option<Box<MountedBackground>>,
    pub style: Style,
    pub text: InheritedText,
    pub fixed: bool,
    pub visible: bool,
    pub opacity: f32,
    pub backdrop_blur: Pixels,
    pub transform: Option<Box<TransformSpec>>,
}

pub(super) fn prepare<E: Element>(
    node: &mut Node<E>,
    inherited: &InheritedText,
    cx: &mut Context<'_>,
    units: UnitResolver,
) -> Result<PreparedStyle> {
    let base = node.body.base_style();
    let animated_color = bind_text_color(node, inherited, &base, cx)?;
    node.style.bind_transition_background(&base);
    node.style.bindings = node.style.bindings.without_fixed_overrides(&node.style);
    let inherited_bindings = inherited.bindings.unshadowed(&node.style);
    let mut child_bindings = inherited_bindings.clone();
    child_bindings.extend(&node.style.bindings.inherited());

    let mut layout_sources = Vec::new();
    node.body.layout_sources(&mut layout_sources);
    let mut sources: Vec<_> = inherited_bindings
        .sources()
        .chain(node.style.bindings.sources())
        .chain(layout_sources.into_iter().map(|id| (id, true)))
        .collect();
    let fixed = sources.is_empty();
    let bound_visibility = node.style.bindings.contains("appearance_mut.visibility")
        || node.style.bindings.contains("layout_mut.display")
        || node.style.bindings.has_batches();
    let (style, fixed_text) = if fixed {
        let mut style = base;
        let fixed = style.refine(&node.style, &inherited.fixed, units);
        (style, fixed)
    } else {
        let fixed = inherited.fixed.overlay(&node.style.text);
        let recipe = StyleRecipe {
            base,
            local: std::mem::take(&mut node.style),
            inherited: InheritedText {
                bindings: inherited_bindings,
                ..inherited.clone()
            },
        };
        let style = recipe.resolve(cx.state, units)?;
        let initial = local_visibility(&style);
        let initial_visible = match initial {
            Some(Visibility::Hidden) => false,
            Some(Visibility::When(source)) => *cx.read(source)?,
            _ => true,
        };
        node.watches.push(Box::new(move |cx, target, id, path, _| {
            let key = (ViewId(cx.scope), id);
            let visibility = bound_visibility.then(|| VisibilityObserver {
                key,
                target,
                path: path.into(),
                updates: cx.visibility.clone(),
                nested: Default::default(),
                last_visible: Rc::new(std::cell::Cell::new(Some(initial_visible))),
            });
            if let Some(observer) = &visibility {
                observer.sync_nested(cx.state, initial)?;
            }
            let apply: crate::Restyle = Rc::new(move |instance, id, state, layout| {
                let style = recipe.resolve(state, instance.units)?;
                let value = local_visibility(&style);
                instance.update_style::<E>(id, style, layout)?;
                if let Some(observer) = &visibility {
                    observer.set(state, value)?;
                }
                Ok(())
            });
            while let Some((signal, mut layout)) = sources.pop() {
                sources.retain(|&(id, needs_layout)| {
                    if id == signal {
                        layout |= needs_layout;
                    }
                    id != signal
                });
                let updates = cx.styles.clone();
                let apply = apply.clone();
                cx.state.observe(signal, target, move || {
                    let mut updates = updates.borrow_mut();
                    let (_, needs_layout) = updates
                        .entry(key)
                        .or_default()
                        .restyle
                        .get_or_insert_with(|| (apply.clone(), false));
                    *needs_layout |= layout;
                })?;
            }
            Ok(())
        }));
        (style, fixed)
    };
    let text = InheritedText {
        animated_color,
        fixed: fixed_text,
        bindings: child_bindings,
    };

    let local_visible = match local_visibility(&style) {
        Some(Visibility::Hidden) => false,
        Some(Visibility::When(source)) => {
            let initial = *cx.read(source)?;
            if !bound_visibility {
                node.watches.push(Box::new(move |cx, target, id, path, _| {
                    let updates = Rc::clone(cx.visibility);
                    let view = ViewId(cx.scope);
                    let path: Rc<[usize]> = path.into();
                    cx.state.bind(source, target, move |visible, _| {
                        updates
                            .borrow_mut()
                            .entry(view)
                            .or_default()
                            .insert(Rc::clone(&path), (id, *visible));
                    })?;
                    Ok(())
                }));
            }
            initial
        }
        _ => true,
    };
    Ok(PreparedStyle {
        scroll_axes: crate::pointer::ScrollAxes::from_layout(style.layout.as_deref(), units)?,
        border: style.border_paint(style.border_widths(units)?),
        shadows: shadow::Shadows::resolve(&style, units)?,
        outline: outline::MountedOutline::resolve(&style, units)?,
        opacity: opacity(&style)?,
        backdrop_blur: backdrop_blur(&style, units)?,
        transform: transform_spec(&style, units)?,
        background: MountedBackground::resolve(&style, units)?,
        style,
        text,
        fixed,
        visible: local_visible,
    })
}

fn bind_text_color<E: Element>(
    node: &mut Node<E>,
    inherited: &InheritedText,
    base: &Style,
    cx: &mut Context<'_>,
) -> Result<bool> {
    if node.style.text.color.is_none() && inherited.animated_color {
        return Ok(true);
    }
    // Batch style bindings (`bind_base_style` / `bind_style`) may supply `text.color`
    // dynamically at resolve time; avoid clobbering them with an inherited color override.
    // Solid batch-resolved text colors animate through `TransitionProperty::COLORS` in
    // `update_style`.
    if node.style.text.color.is_none() && node.style.bindings.has_batches() {
        return Ok(false);
    }
    let property = crate::TransitionProperty::TextColor;
    let timing = |style: &Option<Rc<crate::style::TransitionRules>>| {
        style.as_deref().and_then(|rules| property.timing(rules))
    };
    let Some(timing) = timing(&node.style.transitions).or_else(|| timing(&base.transitions)) else {
        return Ok(false);
    };
    let color = node
        .style
        .text
        .color
        .as_ref()
        .or(inherited.fixed.color.as_ref())
        .unwrap_or(&base.text.color);
    let displayed = match color {
        Foreground::Bound(source) => {
            watch_text_color(source.clone(), timing, &mut node.watches, cx)?
        }
        Foreground::Ink(source) => {
            watch_text_color::<Ink>((*source).into(), timing, &mut node.watches, cx)?
        }
        _ => return Ok(false),
    };
    node.style.text.color = Some(displayed.into());
    Ok(true)
}

fn watch_text_color<T: Clone + Into<Ink> + 'static>(
    source: Property<T>,
    timing: crate::Transition,
    watches: &mut Vec<Watch>,
    cx: &mut Context<'_>,
) -> Result<Signal<Ink>> {
    let initial = source.read(cx.state)?.into();
    let displayed = cx.signal(initial);
    watches.push(Box::new(move |cx, binding, node, _, _| {
        let updates = cx.styles.clone();
        let key = (ViewId(cx.scope), node);
        source.observe_value(cx.state, binding, move |value| {
            updates.borrow_mut().entry(key).or_default().foreground =
                Some(crate::TextColorTarget {
                    ink: value.into(),
                    displayed,
                    timing,
                });
        })?;
        Ok(())
    }));
    Ok(displayed)
}

fn local_visibility(style: &Style) -> Option<Visibility> {
    if style.display_none() {
        Some(Visibility::Hidden)
    } else {
        style.appearance.as_deref().and_then(|a| a.visibility)
    }
}

pub(super) fn gradient_map(style: &Style) -> Option<crate::GradientMap> {
    style
        .appearance
        .as_ref()?
        .gradient_map
        .as_ref()
        .filter(|map| map.strength() > 0.0)
        .cloned()
}

fn backdrop_blur(style: &Style, units: UnitResolver) -> Result<Pixels> {
    let radius = style
        .appearance
        .as_deref()
        .and_then(|a| a.backdrop_blur)
        .map_or(px(0.), |radius| units.absolute(radius));
    anyhow::ensure!(radius.is_extent(), "invalid backdrop blur radius");
    Ok(radius)
}

fn opacity(style: &Style) -> Result<f32> {
    let value = style
        .appearance
        .as_deref()
        .and_then(|a| a.opacity)
        .unwrap_or(1.0);
    normalized_opacity(value)
}

fn transform_spec(style: &Style, units: UnitResolver) -> Result<Option<Box<TransformSpec>>> {
    let Some(appearance) = style.appearance.as_deref() else {
        return Ok(None);
    };
    let Some(ops) = appearance.transform.as_ref().filter(|ops| !ops.is_empty()) else {
        return Ok(None);
    };
    let ops = ops
        .iter()
        .map(|&op| crate::transform::Operation::resolve(op, units))
        .collect::<Result<_>>()?;
    let origin_x = appearance.transform_origin_x.unwrap_or(crate::Length::Auto);
    let origin_y = appearance.transform_origin_y.unwrap_or(crate::Length::Auto);
    for len in [origin_x, origin_y] {
        if let crate::Length::Percent(p) = len {
            anyhow::ensure!(p.is_finite(), "transform origin percentage must be finite");
        }
    }
    Ok(Some(Box::new(TransformSpec {
        ops,
        origin_x,
        origin_y,
    })))
}

fn transition_transform(
    tracks: &mut crate::transition::Tracks<crate::transform::Operations>,
    id: NodeId,
    current: Option<&TransformSpec>,
    mut target: Option<Box<TransformSpec>>,
    timing: Option<crate::Transition>,
) -> Option<Box<TransformSpec>> {
    let from = current.map(|s| s.ops.as_slice()).unwrap_or_default();
    let to = target
        .as_ref()
        .map(|s| s.ops.as_slice())
        .unwrap_or_default();
    if timing.is_none_or(crate::Transition::is_immediate)
        || from == to
        || from
            .iter()
            .zip(to)
            .any(|(a, b)| std::mem::discriminant(a) != std::mem::discriminant(b))
    {
        tracks.remove(id);
        return target;
    }
    let to = target
        .as_mut()
        .map(|s| std::mem::take(&mut s.ops))
        .unwrap_or_default();
    let mut displayed = target.or_else(|| current.cloned().map(Box::new))?;
    displayed.ops = tracks.retarget(id, from.into(), to, timing);
    Some(displayed)
}

struct VisibilityObserver {
    key: (ViewId, NodeId),
    target: NodeId,
    path: Rc<[usize]>,
    updates: crate::VisibilityUpdates,
    nested: std::cell::Cell<Option<(Signal<bool>, crate::state::BindingId)>>,
    last_visible: Rc<std::cell::Cell<Option<bool>>>,
}

impl VisibilityObserver {
    fn sync_nested(&self, state: &mut Runtime<()>, value: Option<Visibility>) -> Result<bool> {
        let source = match value {
            Some(Visibility::When(source)) => Some(source),
            _ => None,
        };
        let visible = match source {
            Some(signal) => *state.read(signal)?,
            None => value != Some(Visibility::Hidden),
        };
        let (view, id) = self.key;
        if self.nested.get().map(|(signal, _)| signal) != source {
            let next = if let Some(signal) = source {
                let path = self.path.clone();
                let updates = self.updates.clone();
                let last_visible = Rc::clone(&self.last_visible);
                let binding = state.bind(signal, self.target, move |visible, _| {
                    if last_visible.replace(Some(*visible)) != Some(*visible) {
                        updates
                            .borrow_mut()
                            .entry(view)
                            .or_default()
                            .insert(path.clone(), (id, *visible));
                    }
                })?;
                Some((signal, binding))
            } else {
                None
            };
            if let Some((_, binding)) = self.nested.replace(next) {
                let _ = state.unbind(binding);
            }
        }
        Ok(visible)
    }

    fn set(&self, state: &mut Runtime<()>, value: Option<Visibility>) -> Result<()> {
        let visible = self.sync_nested(state, value)?;
        if self.last_visible.replace(Some(visible)) != Some(visible) {
            let (view, id) = self.key;
            self.updates
                .borrow_mut()
                .entry(view)
                .or_default()
                .insert(self.path.clone(), (id, visible));
        }
        Ok(())
    }
}

struct StyleRecipe {
    base: Style,
    local: StyleRefinement,
    inherited: InheritedText,
}

impl StyleRecipe {
    fn resolve(&self, state: &Runtime<()>, units: UnitResolver) -> Result<Style> {
        let inherited = if self.inherited.bindings.has_property_bindings() {
            let mut resolved = StyleRefinement::default();
            self.inherited
                .bindings
                .resolve_properties(state, &mut resolved)?;
            resolved.text = resolved.text.overlay(&self.inherited.fixed);
            resolved.text
        } else {
            self.inherited.fixed.clone()
        };
        let mut local = if self.local.bindings.has_base_or_property_bindings() {
            let mut resolved = StyleRefinement::default();
            self.local
                .bindings
                .resolve_base_batches(state, &mut resolved)?;
            self.local
                .bindings
                .resolve_properties(state, &mut resolved)?;
            resolved.overlay_fixed(&self.local);
            resolved
        } else {
            let mut resolved = self.local.clone();
            resolved.bindings = crate::style::Bindings::default();
            resolved
        };
        self.local.bindings.resolve_batches(state, &mut local)?;
        let mut style = self.base.clone();
        style.refine(&local, &inherited, units);
        Ok(style)
    }
}

pub(super) fn item_style<E: Element>(
    style: &Style,
    gutter: Size,
    units: UnitResolver,
) -> Result<crate::layout::FlexItemStyle> {
    if !style.text.letter_spacing.get().is_finite()
        || [
            style.corner_radii.top_left,
            style.corner_radii.top_right,
            style.corner_radii.bottom_left,
            style.corner_radii.bottom_right,
            style.column_gap,
            style.row_gap,
            style.text.size,
            style.text.line_height,
        ]
        .iter()
        .any(|v| !v.is_extent())
    {
        return Err(crate::layout::LayoutError::InvalidSize.into());
    }
    let grow = style
        .layout
        .as_ref()
        .and_then(|layout| layout.flex_grow)
        .unwrap_or_default();
    let shrink = style
        .layout
        .as_ref()
        .and_then(|layout| layout.flex_shrink)
        .unwrap_or_default();
    if [grow, shrink].iter().any(|f| !f.is_finite() || *f < 0.0) {
        return Err(crate::layout::LayoutError::InvalidSize.into());
    }
    let align_self = style
        .layout
        .as_ref()
        .and_then(|layout| layout.align_self)
        .unwrap_or(Align::Auto);
    Ok(crate::layout::FlexItemStyle {
        flex_container: std::any::TypeId::of::<E>() == std::any::TypeId::of::<FlexLayout>(),
        display_none: style.display_none(),
        overflow_clip: OverflowClip::from_layout(style.layout.as_deref(), gutter),
        grow,
        shrink,
        align_self,
        preferred: crate::layout::PreferredSize {
            width: units.dimension(style.width)?,
            height: units.dimension(style.height)?,
        },
    })
}

impl Scene {
    pub(crate) fn set_flex_gap(&mut self, id: NodeId, gap: Pixels) -> Result<()> {
        if self.body::<StyledBody<FlexLayout>>(id)?.content.gap != gap {
            self.edit_layout::<StyledBody<FlexLayout>>(id, |body| body.content.gap = gap)?;
        }
        Ok(())
    }
}

impl crate::Instance {
    fn update_style<E: Element>(&mut self, id: NodeId, style: Style, layout: bool) -> Result<()> {
        let opacity = opacity(&style)?;
        let blur = backdrop_blur(&style, self.units)?;
        let next_transform = transform_spec(&style, self.units)?;
        let scroll_axes =
            crate::pointer::ScrollAxes::from_layout(style.layout.as_deref(), self.units)?;
        let mut item = item_style::<E>(&style, scroll_axes.gutter, self.units)?;
        let node = self.bodies.get_mut(&id).expect("mounted style target");
        let rules = style.transitions.as_deref().filter(|_| node.visible);
        let timing =
            |property: crate::TransitionProperty| rules.and_then(|rules| property.timing(rules));
        let shadows = shadow::Shadows::resolve(&style, self.units)?;
        let mut outline = outline::MountedOutline::resolve(&style, self.units)?;
        let mut background = MountedBackground::resolve(&style, self.units)?;
        // Custom content can use any declared property to determine its metrics.
        let builtin = item.flex_container
            || std::any::TypeId::of::<E>() == std::any::TypeId::of::<Text>()
            || std::any::TypeId::of::<E>() == std::any::TypeId::of::<super::image::ImageBody>();
        let gap_timing = timing(crate::TransitionProperty::Gap);
        let mut prepare_content = |content: &mut E| -> Result<()> {
            if let Some(timing) = gap_timing
                && let Some(flex) = (content as &mut dyn std::any::Any).downcast_mut::<FlexLayout>()
            {
                let current = flex.gap;
                flex.prepare_content(&style)?;
                flex.gap = self
                    .transitions
                    .gaps
                    .retarget(id, current, flex.gap, Some(timing));
                Ok(())
            } else {
                content.prepare_content(&style)
            }
        };
        let clip = item.overflow_clip;
        if layout
            || !builtin
            || clip != node.overflow_clip
            || scroll_axes.gutter != node.scroll_axes.gutter
            || item.display_none != self.scene.is_display_none(id)?
        {
            let mut bounds =
                crate::styled_body::BoxModel::resolve(&style, self.units, scroll_axes.gutter)?;
            if let Some(timing) = timing(crate::TransitionProperty::Margin) {
                let target = bounds.margin_lengths();
                let current = self
                    .scene
                    .body::<StyledBody<E>>(id)?
                    .bounds
                    .margin_lengths();
                let start = current.zip_map(target, |from, to| {
                    if from.is_some() && to.is_some() {
                        from
                    } else {
                        to
                    }
                });
                let displayed = self.transitions.margins.retarget_with_data(
                    id,
                    start,
                    target,
                    Some(timing),
                    crate::styled_body::apply_margin::<E>,
                );
                if displayed != target {
                    bounds.set_margin_lengths(displayed);
                }
            }
            let mut insets_changing = false;
            for kind in crate::styled_body::BoxEdges::ALL {
                let Some(timing) = timing(kind.property()) else {
                    continue;
                };
                let current = self.scene.body::<StyledBody<E>>(id)?.bounds.edges(kind);
                let target = bounds.edges(kind);
                let displayed = self.transitions.box_edges.retarget_with_data(
                    (id, kind),
                    current,
                    target,
                    Some(timing),
                    crate::styled_body::apply_box_edges::<E>,
                );
                if displayed != target {
                    bounds.set_edges(kind, displayed)?;
                    insets_changing = true;
                }
            }
            let shrinking_to_zero = item.shrink == 0.0
                && timing(crate::TransitionProperty::FlexShrink).is_some()
                && self
                    .scene
                    .flex_factor(id, crate::layout::FlexFactor::Shrink)?
                    > 0.0;
            let mut sizing = bounds.item_sizing(
                &style,
                self.units,
                shrinking_to_zero || (insets_changing && item.shrink > 0.0),
            )?;
            if let Some(rules) = rules {
                for (&property, &timing) in rules {
                    if let Some(factor) = property.flex_factor() {
                        let slot = factor.slot(&mut item);
                        *slot = self.transitions.flex_factors.retarget(
                            (id, factor),
                            self.scene.flex_factor(id, factor)?,
                            *slot,
                            Some(timing),
                        );
                        continue;
                    }
                    let Some(dimension) = property.dimension() else {
                        continue;
                    };
                    let key = (id, dimension);
                    let target = dimension.value_mut(&mut item.preferred, sizing.as_mut());
                    if let (Some(current), Some(target)) =
                        (self.scene.dimension(id, dimension)?, target)
                    {
                        *target = self.transitions.dimensions.retarget(
                            key,
                            current,
                            *target,
                            Some(timing),
                        );
                    } else {
                        self.transitions.dimensions.remove(key);
                    }
                }
            }
            let padding = bounds.content_insets();
            let mut prepared = Ok(());
            self.scene.edit_layout::<StyledBody<E>>(id, |body| {
                prepared = prepare_content(&mut body.content);
                if prepared.is_ok() {
                    body.bounds = bounds;
                }
            })?;
            prepared?;
            let display_none = item.display_none;
            self.scene.set_item_style(id, item, sizing)?;
            if id == self.content_root {
                self.scene.edit_layout::<crate::overlay::ViewportHost>(
                    self.scene.root(),
                    |host| {
                        host.content_visible = !display_none;
                    },
                )?;
            }
            if let Some(handlers) = node.handlers.as_mut()
                && handlers.padding != padding
            {
                handlers.padding = padding;
                self.pointer.invalidate_geometry();
            }
        } else {
            prepare_content(&mut self.scene.body_mut::<StyledBody<E>>(id)?.content)?;
        }
        let appearance = style.appearance.as_deref();
        let z_index = appearance.and_then(|a| a.z_index).unwrap_or_default();
        let cursor = appearance.and_then(|a| a.cursor);
        let hit_testable = appearance.and_then(|a| a.pointer_events) != Some(PointerEvents::None);
        let routing_changed = (z_index, &clip, scroll_axes, cursor, hit_testable)
            != (
                node.z_index,
                &node.overflow_clip,
                node.scroll_axes,
                node.cursor,
                node.hit_testable,
            );
        if scroll_axes != node.scroll_axes {
            if let Some(offset) = self.pointer.scroll_offsets.get_mut(&id)
                && let Some(geometry) = self.scene.geometry(id)
                && !scroll_axes.clamp_offset(offset, geometry)
            {
                self.pointer.scroll_offsets.remove(&id);
            }
            self.semantic_state.mark_structure_dirty();
        }
        node.scroll_axes = scroll_axes;
        let was_group = node.is_group();
        let next_transform = transition_transform(
            &mut self.transitions.transforms,
            id,
            node.transform.as_deref(),
            next_transform,
            timing(crate::TransitionProperty::Transform),
        );
        let transform_changed = node.transform != next_transform;
        node.blend_mode = appearance.and_then(|a| a.blend_mode).unwrap_or_default();
        node.gradient_map = gradient_map(&style);
        if node.transform.is_some() != next_transform.is_some() {
            self.repaints.borrow_mut().recheck_clips();
        }
        node.transform = next_transform;
        if transform_changed {
            self.semantic_state.mark_structure_dirty();
        }
        let radius_timing = timing(crate::TransitionProperty::BorderRadius);
        let radii = if radius_timing.is_none_or(crate::Transition::is_immediate) {
            self.transitions.radii.remove_with_data(id);
            style.corner_radii
        } else {
            let fitted = self
                .scene
                .geometry(id)
                .map(|g| g.metrics.size)
                .filter(|s| s.width.get() > 0.0 && s.height.get() > 0.0);
            let (from_radii, to_radii) = match fitted {
                Some(size) => (
                    node.corner_radii.fit_to(size),
                    style.corner_radii.fit_to(size),
                ),
                None => (node.corner_radii, style.corner_radii),
            };
            if from_radii == to_radii {
                self.transitions.radii.remove_with_data(id);
                style.corner_radii
            } else {
                self.transitions.radii.retarget_with_data(
                    id,
                    from_radii,
                    to_radii,
                    radius_timing,
                    style.corner_radii,
                )
            }
        };
        node.opacity = self.transitions.opacity.retarget(
            id,
            node.opacity,
            opacity,
            timing(crate::TransitionProperty::Opacity),
        );
        if was_group != node.is_group() || transform_changed {
            self.pointer.invalidate_geometry();
        }
        node.z_index = z_index;
        node.overflow_clip = clip;
        node.cursor = cursor;
        node.hit_testable = hit_testable;
        let border = style.border_paint(self.scene.body::<StyledBody<E>>(id)?.bounds.border);
        let property = crate::TransitionProperty::BackdropBlur;
        node.backdrop_blur = self.transitions.lengths.retarget(
            (id, property),
            node.backdrop_blur,
            blur,
            timing(property),
        );
        let color_timing = timing(crate::TransitionProperty::BackgroundColor);
        if let (Some(Background::GradientColor(current)), Some(Background::GradientColor(target))) = (
            node.background.as_ref().map(|paint| &paint.source),
            background.as_mut().map(|paint| &mut paint.source),
        ) && current.palette == target.palette
        {
            target.position = self.transitions.palette_position.retarget(
                id,
                current.position,
                target.position,
                color_timing,
            );
        } else {
            self.transitions.palette_position.remove(id);
        }
        let colors = crate::TransitionProperty::COLORS.map(|property| {
            timing(property).map(|timing| (property, timing, node.transition_color(property)))
        });
        for property in crate::TransitionProperty::OUTLINE_LENGTHS {
            let Some(timing) = timing(property) else {
                continue;
            };
            let key = (id, property);
            let current = node
                .outline
                .as_ref()
                .and_then(|outline| outline.length(property));
            if let (Some(current), Some(next)) = (current, outline.as_deref_mut()) {
                let target = next.length(property).expect("outline length property");
                let value = self
                    .transitions
                    .lengths
                    .retarget(key, current, target, Some(timing));
                next.set_length(property, value);
            } else {
                self.transitions.lengths.remove(key);
            }
        }
        let old_border_widths = node.border_widths();
        node.background = background;
        node.border = border;
        node.outline = outline;
        node.text_color = style.text.color;
        let rounded_clip_changed = (clip.x || clip.y)
            && (old_border_widths != node.border_widths()
                || (clip.x
                    && clip.y
                    && (node.corner_radii != radii || node.corner_curve != style.corner_curve)));
        node.corner_curve = style.corner_curve;
        node.corner_radii = style.corner_radii;
        node.set_corner_radii(radii);
        for (property, timing, current) in colors.into_iter().flatten() {
            let key = (id, property);
            if let (Some(current), Some(target)) = (current, node.transition_color(property)) {
                let value = self
                    .transitions
                    .colors
                    .retarget(key, current, target, Some(timing));
                node.set_transition_color(property, value);
            } else {
                self.transitions.colors.remove(key);
            }
        }
        let shadow_timing = timing(crate::TransitionProperty::BoxShadow);
        let current_shadows: crate::transition::ShadowLayers = node
            .shadows
            .as_deref()
            .map(|s| s.layers().iter().copied().collect())
            .unwrap_or_default();
        let target_shadows: crate::transition::ShadowLayers = shadows
            .as_deref()
            .map(|s| s.layers().iter().copied().collect())
            .unwrap_or_default();
        let displayed_shadows =
            self.transitions
                .shadows
                .retarget(id, current_shadows, target_shadows, shadow_timing);
        node.shadows = super::shadow::Shadows::from_layers(displayed_shadows);
        if routing_changed || rounded_clip_changed {
            self.invalidate_geometry();
        }
        self.repaints.borrow_mut().invalidate(id);
        Ok(())
    }
}
