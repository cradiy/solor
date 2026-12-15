//! Theme-aware scroll viewports ([`ScrollArea`]) and standalone scrollbars ([`ThemedScrollbar`]).
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, IntoElement, Length, ListScrollHandle, Pixels,
    ReadContext, Render, ScrollAxis, ScrollHandle, Signal, StyleRefinement, Styled, component, div,
    layout::{Origin, Size},
    px,
    style::{Background, Property},
};

use crate::{
    Scrollbar, ScrollbarThumbStyle,
    appearance::{
        ScrollAreaSpec, ScrollAreaStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    horizontal_scrollbar, scrollbar,
    style::ControlSize,
};

type ScrollAreaStyleHook = Rc<dyn Fn(&mut ScrollAreaStyle, &ReadContext<'_>) -> Result<()>>;
type ScrollAreaDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

/// Scrollable axes enabled on a [`ScrollArea`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollAreaAxis {
    /// Scroll vertically only (default).
    #[default]
    Vertical,
    /// Scroll horizontally only.
    Horizontal,
    /// Scroll along both vertical and horizontal axes.
    Both,
}

impl ScrollAreaAxis {
    fn has_vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }

    fn has_horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }
}

/// Visibility policy for scrollbars attached to a [`ScrollArea`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollbarVisibility {
    /// Show the scrollbar whenever content overflows along its axis (default).
    #[default]
    Always,
    /// Hide the thumb until the pointer hovers the scroll area or drags the thumb.
    Hover,
    /// Allow scrolling via pointer/programmatic handles without rendering scrollbar tracks.
    Hidden,
}

/// Layout placement mode for scrollbars inside a [`ScrollArea`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollbarMode {
    /// Float scrollbars above the viewport edges without consuming layout width/height (default).
    #[default]
    Overlay,
    /// Reserve dedicated track gutters beside or below the viewport.
    Gutter,
}

#[derive(Clone)]
struct ScrollStyleResolver {
    runtime: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_hook: Option<ScrollAreaStyleHook>,
}

impl ScrollStyleResolver {
    fn resolve(&self, r: &ReadContext<'_>) -> Result<ScrollAreaStyle> {
        let spec = ScrollAreaSpec {
            variant: self.variant.as_deref(),
            size: self.size,
        };
        let mut style = match self.runtime {
            Some(rt) => r.read(rt.state_signal())?.theme.scroll_area_style(spec),
            None => UnstyledTheme.scroll_area_style(spec),
        };
        if let Some(hook) = &self.style_hook {
            hook(&mut style, r)?;
        }
        style.thumb_width_active = style.thumb_width_active.max(style.thumb_width_rest);
        Ok(style)
    }
}

#[derive(Clone)]
enum ThemedScrollbarSource {
    Vertical(ScrollHandle),
    Horizontal(ScrollHandle),
    List(ListScrollHandle),
}

impl ThemedScrollbarSource {
    fn axis(&self) -> ScrollAxis {
        match self {
            Self::Vertical(_) | Self::List(_) => ScrollAxis::Vertical,
            Self::Horizontal(_) => ScrollAxis::Horizontal,
        }
    }

    fn into_core_scrollbar(self) -> Scrollbar {
        match self {
            Self::Vertical(handle) => scrollbar(&handle),
            Self::Horizontal(handle) => horizontal_scrollbar(&handle),
            Self::List(handle) => scrollbar(&handle),
        }
    }
}

fn build_themed_scrollbar(
    source: ThemedScrollbarSource,
    visual: Signal<ScrollAreaStyle>,
    fallback: ScrollAreaStyle,
    auto_hide: bool,
    reveal: Option<Signal<bool>>,
    track_style: Option<&StyleRefinement>,
) -> Scrollbar {
    let axis = source.axis();
    let mut bar = source
        .into_core_scrollbar()
        .p(Property::from_signal(visual, |v| {
            AbsoluteLength::from(v.track_padding)
        }))
        .auto_hide(auto_hide)
        .thumb_style(ScrollbarThumbStyle {
            fill: fallback.thumb_bg_rest.into(),
            hover_fill: fallback.thumb_bg_hover.into(),
            drag_fill: fallback.thumb_bg_drag.into(),
            idle_width: fallback.thumb_width_rest,
            radius: fallback.thumb_radius,
            min_length: fallback.thumb_min_length,
        });

    bar = match axis {
        ScrollAxis::Vertical => bar.w(Property::from_signal(visual, |v| {
            Length::from(v.track_size)
        })),
        ScrollAxis::Horizontal => bar.h(Property::from_signal(visual, |v| {
            Length::from(v.track_size)
        })),
    };

    if let Some(sig) = reveal {
        bar = bar.reveal_when(sig);
    }

    if let Some(extra) = track_style {
        bar.style().refine(extra);
    }

    bar.paint_with(move |paint_cx, state| {
        let v = paint_cx.read(visual).unwrap_or(&fallback);
        let active = state.hovered || state.dragging;
        let track_fill = if active { v.track_hover_bg } else { v.track_bg };
        if track_fill.alpha > 0 {
            paint_cx.fill_rounded_rect(
                Origin::default(),
                paint_cx.size,
                v.track_radius,
                track_fill,
            )?;
        }

        let target_thickness = if active {
            v.thumb_width_active
        } else {
            v.thumb_width_rest
        };
        let thumb_fill = if state.dragging {
            v.thumb_bg_drag
        } else if active {
            v.thumb_bg_hover
        } else {
            v.thumb_bg_rest
        };

        let (thickness, origin, size) = match state.axis {
            ScrollAxis::Vertical => {
                let thickness = target_thickness.min(paint_cx.size.width);
                let x = ((paint_cx.size.width - thickness) * 0.5).max(px(0.0));
                (
                    thickness,
                    Origin {
                        x,
                        y: state.thumb_start,
                    },
                    Size {
                        width: thickness,
                        height: state.thumb_length,
                    },
                )
            }
            ScrollAxis::Horizontal => {
                let thickness = target_thickness.min(paint_cx.size.height);
                let y = ((paint_cx.size.height - thickness) * 0.5).max(px(0.0));
                (
                    thickness,
                    Origin {
                        x: state.thumb_start,
                        y,
                    },
                    Size {
                        width: state.thumb_length,
                        height: thickness,
                    },
                )
            }
        };

        let radius = (thickness * 0.5).min(v.thumb_radius);
        paint_cx.fill_rounded_rect(origin, size, radius, thumb_fill)
    })
}

/// Standalone theme-aware scrollbar bound to a [`ScrollHandle`] or [`ListScrollHandle`].
pub struct ThemedScrollbar {
    source: ThemedScrollbarSource,
    auto_hide: bool,
    reveal: Option<Signal<bool>>,
    track_style: StyleRefinement,
    theme: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_hook: Option<ScrollAreaStyleHook>,
}

impl ThemedScrollbar {
    fn new(source: ThemedScrollbarSource) -> Self {
        Self {
            source,
            auto_hide: false,
            reveal: None,
            track_style: StyleRefinement::default(),
            theme: None,
            variant: None,
            size: ControlSize::Md,
            style_hook: None,
        }
    }

    /// Creates a vertical themed scrollbar bound to a [`ScrollHandle`].
    pub fn vertical(handle: &ScrollHandle) -> Self {
        Self::new(ThemedScrollbarSource::Vertical(handle.clone()))
    }

    /// Creates a horizontal themed scrollbar bound to a [`ScrollHandle`].
    pub fn horizontal(handle: &ScrollHandle) -> Self {
        Self::new(ThemedScrollbarSource::Horizontal(handle.clone()))
    }

    /// Creates a vertical themed scrollbar bound to a [`ListScrollHandle`].
    pub fn for_list(handle: &ListScrollHandle) -> Self {
        Self::new(ThemedScrollbarSource::List(handle.clone()))
    }

    /// Hides the resting thumb until the track is hovered, dragged, or revealed via [`Self::reveal_when`].
    pub fn auto_hide(mut self, enabled: bool) -> Self {
        self.auto_hide = enabled;
        self
    }

    /// Reveals an auto-hidden scrollbar whenever `visible` is true.
    pub fn reveal_when(mut self, visible: Signal<bool>) -> Self {
        self.reveal = Some(visible);
        self
    }

    /// Refines the underlying [`Scrollbar`] track layout styling (for example positioning or sizing).
    pub fn track_style(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.track_style = f(self.track_style);
        self
    }

    /// Positions a vertical scrollbar as an overlay pinned to the trailing edge of a `.relative()` container.
    pub fn overlay_vertical(self, top: Pixels, bottom: Pixels, right: Pixels) -> Self {
        self.track_style(|s| s.absolute().top(top).bottom(bottom).right(right))
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Selects a named variant (`"default"`, `"thin"`, `"classic"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Applies a semantic control size (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Customizes the resolved [`ScrollAreaStyle`].
    pub fn style_with(mut self, f: impl Fn(&mut ScrollAreaStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`ScrollAreaStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ScrollAreaStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }
}

impl Styled for ThemedScrollbar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.track_style
    }
}

impl Render for ThemedScrollbar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let resolver = ScrollStyleResolver {
            runtime,
            variant: self.variant,
            size: self.size,
            style_hook: self.style_hook,
        };

        let visual = cx
            .derived(move |r| resolver.resolve(r))
            .expect("scrollbar visual");
        let initial = cx.read(visual).expect("scrollbar visual").clone();

        build_themed_scrollbar(
            self.source,
            visual,
            initial,
            self.auto_hide,
            self.reveal,
            Some(&self.track_style),
        )
    }
}

/// Scrollable viewport container with themed overlay or gutter scrollbars.
pub struct ScrollArea {
    content: AnyElement,
    axis: ScrollAreaAxis,
    visibility: ScrollbarVisibility,
    mode: ScrollbarMode,
    handle: Option<ScrollHandle>,
    touch_fling: Option<Property<solor::TouchFlingConfig>>,
    touch_fling_friction: Option<Property<f32>>,
    outer_style: StyleRefinement,
    theme: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_hook: Option<ScrollAreaStyleHook>,
    decorator: Option<ScrollAreaDecorator>,
}

impl ScrollArea {
    /// Creates a vertically scrolling container using gutter scrollbars by default.
    pub fn new(content: impl IntoElement) -> Self {
        Self {
            content: content.into_element(),
            axis: ScrollAreaAxis::Vertical,
            visibility: ScrollbarVisibility::Always,
            mode: ScrollbarMode::Gutter,
            handle: None,
            touch_fling: None,
            touch_fling_friction: None,
            outer_style: StyleRefinement::default(),
            theme: None,
            variant: None,
            size: ControlSize::Md,
            style_hook: None,
            decorator: None,
        }
    }

    /// Configures which scroll axes are enabled.
    pub fn axis(mut self, axis: ScrollAreaAxis) -> Self {
        self.axis = axis;
        self
    }

    /// Enables vertical-only scrolling.
    pub fn vertical(self) -> Self {
        self.axis(ScrollAreaAxis::Vertical)
    }

    /// Enables horizontal-only scrolling.
    pub fn horizontal(self) -> Self {
        self.axis(ScrollAreaAxis::Horizontal)
    }

    /// Enables scrolling on both vertical and horizontal axes.
    pub fn both(self) -> Self {
        self.axis(ScrollAreaAxis::Both)
    }

    /// Sets when scrollbars are shown (`Always`, `Hover`, or `Hidden`).
    pub fn visibility(mut self, visibility: ScrollbarVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// Chooses whether scrollbars float over content (`Overlay`) or reserve layout space (`Gutter`).
    pub fn mode(mut self, mode: ScrollbarMode) -> Self {
        self.mode = mode;
        self
    }

    /// Binds an external [`ScrollHandle`] for programmatic scrolling and offset observation.
    pub fn scroll_handle(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// Overrides touch-fling momentum configuration for this scroll area.
    pub fn touch_fling(mut self, config: impl Into<Property<solor::TouchFlingConfig>>) -> Self {
        self.touch_fling = Some(config.into());
        self.touch_fling_friction = None;
        self
    }

    /// Overrides the touch-fling damping constant (`1 / s`) for this scroll area.
    pub fn touch_fling_friction(mut self, friction_per_sec: impl Into<Property<f32>>) -> Self {
        self.touch_fling_friction = Some(friction_per_sec.into());
        self
    }

    /// Limits the outer scroll area height.
    pub fn max_height(mut self, value: impl Into<Length>) -> Self {
        self.outer_style = self.outer_style.max_h(value);
        self
    }

    /// Limits the outer scroll area width.
    pub fn max_width(mut self, value: impl Into<Length>) -> Self {
        self.outer_style = self.outer_style.max_w(value);
        self
    }

    /// Refines the outer container [`StyleRefinement`] (for layout, sizing, positioning, or clipping).
    pub fn container_style(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.outer_style = f(self.outer_style);
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Selects a named variant (`"default"`, `"thin"`, `"classic"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Applies a semantic control size (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Customizes the resolved [`ScrollAreaStyle`].
    pub fn style_with(mut self, f: impl Fn(&mut ScrollAreaStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`ScrollAreaStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ScrollAreaStyle, &ReadContext<'_>) -> Result<()> + 'static,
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

impl Styled for ScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.outer_style
    }
}

impl Render for ScrollArea {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let resolver = ScrollStyleResolver {
            runtime,
            variant: self.variant,
            size: self.size,
            style_hook: self.style_hook,
        };

        let handle = self.handle.unwrap_or_default();
        let touch_fling = self.touch_fling;
        let touch_fling_friction = self.touch_fling_friction;
        let axis = self.axis;
        let visibility = self.visibility;
        let mode = self.mode;
        let outer_style = self.outer_style;
        let content = self.content;
        let mut decorator_cell = self.decorator;

        // Move `content` into the mounted inner viewport once on initial component mount.
        let mut cell = Some(content);
        component(move |cx| {
            let visual = cx
                .derived({
                    let resolver = resolver.clone();
                    move |r| resolver.resolve(r)
                })
                .expect("scroll_area visual");
            let initial = cx.read(visual).expect("scroll_area visual").clone();
            let container_hovered = cx.signal(false);

            let mut viewport = div()
                .flex()
                .flex_col()
                .items_stretch()
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .pt(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.viewport_padding.top)
                }))
                .pr(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.viewport_padding.right)
                }))
                .pb(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.viewport_padding.bottom)
                }))
                .pl(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.viewport_padding.left)
                }))
                .track_scroll(&handle);
            viewport = match axis {
                ScrollAreaAxis::Vertical => viewport.overflow_y_scroll(),
                ScrollAreaAxis::Horizontal => viewport.overflow_x_scroll(),
                ScrollAreaAxis::Both => viewport.overflow_scroll(),
            };
            if let Some(config) = touch_fling {
                viewport = viewport.touch_fling(config);
            }
            if let Some(friction) = touch_fling_friction {
                viewport = viewport.touch_fling_friction(friction);
            }
            if let Some(child) = cell.take() {
                viewport = viewport.child(child);
            }

            let auto_hide = visibility == ScrollbarVisibility::Hover;
            let reveal = auto_hide.then_some(container_hovered);
            let show_bars = visibility != ScrollbarVisibility::Hidden;

            let mut shell = div()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .items_stretch()
                .bind_base_style(visual, true, |v, s| {
                    s.bg(Background::Fixed(v.shell_bg.clone()))
                        .border(v.shell_border_width)
                        .border_style(v.shell_border_style)
                        .border_color(v.shell_border_color)
                        .rounded(v.shell_radius)
                });
            if mode == ScrollbarMode::Overlay {
                shell = shell.relative();
            }
            shell.style().refine(&outer_style);
            if auto_hide {
                shell = shell.on_hover(move |entered, cx| cx.set(container_hovered, entered));
            }

            let shell = match mode {
                ScrollbarMode::Overlay => {
                    shell = shell.child(viewport);
                    if show_bars {
                        if axis.has_vertical() {
                            let v_bar = build_themed_scrollbar(
                                ThemedScrollbarSource::Vertical(handle.clone()),
                                visual,
                                initial.clone(),
                                auto_hide,
                                reveal,
                                None,
                            )
                            .absolute()
                            .top(px(2.0))
                            .right(px(2.0))
                            .bottom(if axis.has_horizontal() {
                                Property::from_signal(visual, |v| {
                                    Length::from(px(v.track_size.get() + 2.0))
                                })
                            } else {
                                Length::from(px(2.0)).into()
                            });
                            shell = shell.child(v_bar);
                        }
                        if axis.has_horizontal() {
                            let h_bar = build_themed_scrollbar(
                                ThemedScrollbarSource::Horizontal(handle.clone()),
                                visual,
                                initial,
                                auto_hide,
                                reveal,
                                None,
                            )
                            .absolute()
                            .left(px(2.0))
                            .bottom(px(2.0))
                            .right(if axis.has_vertical() {
                                Property::from_signal(visual, |v| {
                                    Length::from(px(v.track_size.get() + 2.0))
                                })
                            } else {
                                Length::from(px(2.0)).into()
                            });
                            shell = shell.child(h_bar);
                        }
                    }
                    shell
                }
                ScrollbarMode::Gutter => {
                    let mut top_row = div()
                        .flex()
                        .flex_row()
                        .items_stretch()
                        .flex_1()
                        .min_w(px(0.0))
                        .min_h(px(0.0))
                        .child(viewport);

                    if show_bars && axis.has_vertical() {
                        top_row = top_row.child(build_themed_scrollbar(
                            ThemedScrollbarSource::Vertical(handle.clone()),
                            visual,
                            initial.clone(),
                            auto_hide,
                            reveal,
                            None,
                        ));
                    }
                    shell = shell.child(top_row);

                    if show_bars && axis.has_horizontal() {
                        let mut bottom_row = div()
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .flex_shrink(0.0)
                            .child(
                                build_themed_scrollbar(
                                    ThemedScrollbarSource::Horizontal(handle.clone()),
                                    visual,
                                    initial,
                                    auto_hide,
                                    reveal,
                                    None,
                                )
                                .flex_1(),
                            );
                        if axis.has_vertical() {
                            bottom_row = bottom_row.child(
                                div()
                                    .w(Property::from_signal(visual, |v| {
                                        Length::from(v.track_size)
                                    }))
                                    .h(Property::from_signal(visual, |v| {
                                        Length::from(v.track_size)
                                    }))
                                    .bg(Property::from_signal(visual, |v| {
                                        Background::Fixed(v.corner_bg.into())
                                    }))
                                    .flex_shrink(0.0),
                            );
                        }
                        shell = shell.child(bottom_row);
                    }
                    shell
                }
            };

            if let Some(decorator) = decorator_cell.take() {
                return decorator(shell, cx).unwrap_or_else(|_| div().w(px(0.0)).into_element());
            }
            shell.into_element()
        })
    }
}
