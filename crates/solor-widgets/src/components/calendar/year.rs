//! 12-month [`YearCalendar`] overview sharing [`super::CalendarState`] with [`super::Calendar`].
use std::{cell::Cell, rc::Rc};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Element, Fill, FocusHandle, IntoElement,
    PaintContext, Pixels, ReadContext, Render, Rgba, SemanticContext, SharedString, Signal,
    StyleRefinement, Styled, SyntheticNode, div, element,
    layout::{
        LayoutContext, LayoutNode, LayoutOutput, MeasureContext, Metrics, Origin, Query,
        Result as LayoutResult, Size,
    },
    platform::SurfaceRect,
    px,
    semantics::{Role, SemanticAction, SemanticActionKind},
    state::SignalId,
    style::{Background, BorderPaint, Corners, Cursor, Property, TextAttributes, Typography},
    text,
    text::Paragraph,
};

use super::{
    CalendarChangeCallback, CalendarConstraints, CalendarDate, CalendarLocale, CalendarSelection,
    CalendarSelectionMode, CalendarState, DatePredicate, DateRange, IntoSelectionMode, Weekday,
    YearMonth, apply_focus_outline, date, state::SelectionModeSource,
};
use crate::{
    appearance::{
        FocusRingStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, YearCalendarSpec,
        YearCalendarStyle, color_with_alpha, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
};

type DayDotProvider = Rc<dyn Fn(CalendarDate) -> Option<Rgba>>;
type MonthClickCallback = Rc<dyn Fn(YearMonth, &mut Context<'_>) -> Result<()>>;
type YearCalendarStyleHook = Rc<dyn Fn(&mut YearCalendarStyle, &ReadContext<'_>) -> Result<()>>;
type YearCalendarDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);
const WEEKDAY_H: f32 = 18.0;
const WEEKDAY_GAP: f32 = 2.0;

#[derive(Clone, PartialEq)]
struct YearNavVisual {
    size: Pixels,
    radius: Pixels,
    bg: Fill,
    fg: Rgba,
    focus_ring: FocusRingStyle,
    focused: bool,
}

#[derive(Clone, PartialEq)]
struct YearTodayVisual {
    radius: Pixels,
    bg: Fill,
    focus_ring: FocusRingStyle,
    focused: bool,
}

#[derive(Clone, PartialEq)]
struct MonthCardVisual {
    padding: solor::Edges<Pixels>,
    radius: Pixels,
    border_width: Pixels,
    border_style: solor::style::BorderStyle,
    border_color: Rgba,
    bg: Fill,
}

#[derive(Clone, PartialEq)]
struct MonthHeaderVisual {
    focus_ring: FocusRingStyle,
    focused: bool,
}

/// Full-year 12-month calendar overview sharing [`CalendarState`] with [`super::Calendar`].
///
/// Renders all 12 months of the active year in a configurable 1–4 column grid, supporting
/// cross-month range selection with hover preview, optional event dot indicators per day,
/// year navigation, and month title click callbacks for drill-down into a single-month view.
pub struct YearCalendar {
    state: CalendarState,
    columns: usize,
    show_header: bool,
    show_today_button: bool,
    selection_mode: SelectionModeSource,
    today: CalendarDate,
    locale: CalendarLocale,
    first_weekday: Option<Weekday>,
    min_date: Option<CalendarDate>,
    max_date: Option<CalendarDate>,
    date_enabled: Option<DatePredicate>,
    day_dot: Option<DayDotProvider>,
    on_change: Option<CalendarChangeCallback>,
    on_month_click: Option<MonthClickCallback>,
    accessible_label: Property<SharedString>,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<YearCalendarStyleHook>,
    decorator: Option<YearCalendarDecorator>,
}

impl YearCalendar {
    /// Creates a 12-month [`YearCalendar`] driven by retained [`CalendarState`].
    pub fn new(state: CalendarState) -> Self {
        Self {
            state,
            columns: 3,
            show_header: true,
            show_today_button: true,
            selection_mode: SelectionModeSource::Fixed(CalendarSelectionMode::Single),
            today: CalendarDate::today(),
            locale: CalendarLocale::default(),
            first_weekday: None,
            min_date: None,
            max_date: None,
            date_enabled: None,
            day_dot: None,
            on_change: None,
            on_month_click: None,
            accessible_label: Property::from(SharedString::from("Year calendar")),
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Sets the number of month columns per row (clamped to `1..=4`, default `3`).
    pub fn columns(mut self, columns: usize) -> Self {
        self.columns = columns.clamp(1, 4);
        self
    }

    /// Controls visibility of the top year-navigation bar (default `true`).
    pub fn show_header(mut self, show: bool) -> Self {
        self.show_header = show;
        self
    }

    /// Shows a `"Today"` jump button in the year header (default `true`).
    pub fn show_today_button(mut self, show: bool) -> Self {
        self.show_today_button = show;
        self
    }

    /// Configures static or reactive [`CalendarSelectionMode`] (`Single` or `Range`).
    pub fn selection_mode(mut self, mode: impl IntoSelectionMode) -> Self {
        self.selection_mode = mode.into_selection_mode().0;
        self
    }

    /// Overrides the date highlighted as "today" (defaults to local [`CalendarDate::today()`]).
    pub fn today(mut self, today: impl Into<CalendarDate>) -> Self {
        self.today = today.into();
        self
    }

    /// Customizes localized month names, weekday headers, and action labels.
    pub fn locale(mut self, locale: CalendarLocale) -> Self {
        self.locale = locale;
        self
    }

    /// Overrides the starting weekday for each mini-month grid.
    pub fn first_weekday(mut self, first_weekday: Weekday) -> Self {
        self.first_weekday = Some(first_weekday);
        self
    }

    /// Disables all dates strictly before `min_date`.
    pub fn min_date(mut self, min_date: impl Into<CalendarDate>) -> Self {
        self.min_date = Some(min_date.into());
        self
    }

    /// Disables all dates strictly after `max_date`.
    pub fn max_date(mut self, max_date: impl Into<CalendarDate>) -> Self {
        self.max_date = Some(max_date.into());
        self
    }

    /// Provides a custom enablement predicate applied on top of `min_date`/`max_date`.
    pub fn date_enabled(mut self, predicate: impl Fn(CalendarDate) -> bool + 'static) -> Self {
        self.date_enabled = Some(Rc::new(predicate));
        self
    }

    /// Attaches an optional colored indicator dot to matching dates and up to 3 summary dots per month card.
    pub fn day_dot(mut self, provider: impl Fn(CalendarDate) -> Option<Rgba> + 'static) -> Self {
        self.day_dot = Some(Rc::new(provider));
        self
    }

    /// Registers a callback fired whenever user interaction updates the selection.
    pub fn on_change(
        mut self,
        callback: impl Fn(CalendarSelection, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Registers a callback fired when the user clicks any month title button.
    pub fn on_month_click(
        mut self,
        callback: impl Fn(YearMonth, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_month_click = Some(Rc::new(callback));
        self
    }

    /// Sets the accessible label on the year calendar region.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Selects a named variant (`"default"`, `"plain"`, `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides [`WidgetThemeRuntime`] instead of reading ancestor `provide_widget_theme`.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`YearCalendarStyle`] for this calendar instance (Layer 3).
    pub fn style_with(mut self, f: impl Fn(&mut YearCalendarStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`YearCalendarStyle`] with access to reactive signals (Layer 3).
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut YearCalendarStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or transforms the root year calendar element after styling (Layer 4).
    pub fn decorate(
        mut self,
        decorator: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorator));
        self
    }
}

impl Styled for YearCalendar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

fn typography_with_weight(size: Pixels, weight: u16) -> Typography {
    let attrs = TextAttributes {
        font_weight: Some(weight),
        ..Default::default()
    };
    Typography {
        attributes: Some(Rc::new(attrs)),
        size,
        line_height: px((size.get() * 1.25).round().max(1.0)),
        ..Typography::default()
    }
}

fn hit_slot(pos: Origin, size: Size, cell_h: f32, gap: f32) -> Option<usize> {
    let w = size.width.get();
    if w <= 0.0 {
        return None;
    }
    let col_w = ((w - 6.0 * gap).max(7.0)) / 7.0;
    let x = pos.x.get();
    let y = pos.y.get();
    let grid_top = WEEKDAY_H + WEEKDAY_GAP;
    if x < 0.0 || y < grid_top {
        return None;
    }
    let step_x = col_w + gap;
    let col = (x / step_x).floor() as isize;
    if !(0..7).contains(&col) {
        return None;
    }
    if x - (col as f32) * step_x > col_w {
        return None;
    }
    let rel_y = y - grid_top;
    let step_y = cell_h + gap;
    let row = (rel_y / step_y).floor() as isize;
    if !(0..6).contains(&row) {
        return None;
    }
    if rel_y - (row as f32) * step_y > cell_h {
        return None;
    }
    Some((row as usize) * 7 + (col as usize))
}

fn classify_selection(
    sel: CalendarSelection,
    mode: CalendarSelectionMode,
    preview_end: Option<CalendarDate>,
    date: CalendarDate,
) -> (bool, bool) {
    match sel {
        CalendarSelection::None => (false, false),
        CalendarSelection::Single(d) => (d == date, false),
        CalendarSelection::Range {
            start,
            end: Some(end),
        } => {
            let ordered = DateRange::ordered(start, end);
            let endpoint = date == ordered.start || date == ordered.end;
            (endpoint, !endpoint && ordered.contains(date))
        }
        CalendarSelection::Range { start, end: None } => {
            if date == start {
                (true, false)
            } else if mode == CalendarSelectionMode::Range
                && let Some(end_date) = preview_end
            {
                let ordered = DateRange::ordered(start, end_date);
                (false, date != start && ordered.contains(date))
            } else {
                (false, false)
            }
        }
    }
}

/// Custom retained [`Element`] painting a month's 7-column weekday header and 6×7 mini day grid
/// directly in a single node while exposing per-day [`SyntheticNode`] button semantics.
struct MonthDaysGrid {
    month_num: u8,
    grid_start_sig: Signal<CalendarDate>,
    sel_sig: Signal<CalendarSelection>,
    selection_mode_sig: Signal<CalendarSelectionMode>,
    hovered_date: Signal<Option<CalendarDate>>,
    local_hover_slot: Signal<Option<usize>>,
    style_sig: Signal<YearCalendarStyle>,
    metrics: Rc<Cell<(f32, f32)>>,
    constraints: CalendarConstraints,
    day_dot: Option<DayDotProvider>,
    weekday_glyphs: Rc<[Rc<Paragraph>; 7]>,
    day_glyphs: Rc<[Rc<Paragraph>; 31]>,
}

impl LayoutNode for MonthDaysGrid {
    fn measure(&mut self, _cx: &mut MeasureContext<'_, '_>, query: Query) -> LayoutResult<Metrics> {
        let (cell_h, gap) = self.metrics.get();
        let height = WEEKDAY_H + WEEKDAY_GAP + 6.0 * cell_h + 5.0 * gap;
        let width = match query {
            Query::Exact(w) | Query::AtMost(w) => w,
            Query::Natural => px(182.0),
        };
        Ok(Metrics {
            size: Size {
                width,
                height: px(height),
            },
            baseline: None,
        })
    }

    fn layout(
        &mut self,
        _cx: &mut LayoutContext<'_, '_>,
        assigned: Size,
    ) -> LayoutResult<LayoutOutput> {
        Ok(LayoutOutput {
            baseline: None,
            content: assigned,
        })
    }
}

impl Element for MonthDaysGrid {
    fn layout_sources(&self, sources: &mut Vec<SignalId>) {
        sources.push(self.style_sig.id());
    }

    fn has_semantics(&self) -> bool {
        true
    }

    fn semantic_sources(&self, sources: &mut Vec<SignalId>) {
        sources.push(self.grid_start_sig.id());
        sources.push(self.sel_sig.id());
        sources.push(self.style_sig.id());
    }

    fn semantics(&self, cx: &mut SemanticContext<'_>) -> Result<()> {
        let Some(size) = cx.content_size() else {
            return Ok(());
        };
        let origin = cx.content_origin();
        let grid_start = *cx.read(self.grid_start_sig)?;
        let sel = *cx.read(self.sel_sig)?;
        let (cell_h, gap) = self.metrics.get();
        let col_w = ((size.width.get() - 6.0 * gap).max(7.0)) / 7.0;
        let grid_top = WEEKDAY_H + WEEKDAY_GAP;

        for slot in 0..42_usize {
            let date = grid_start.add_days(slot as i64);
            if date.month() != self.month_num {
                continue;
            }
            let row = slot / 7;
            let col = slot % 7;
            let x = origin.x.get() + (col as f32) * (col_w + gap);
            let y = origin.y.get() + grid_top + (row as f32) * (cell_h + gap);
            let rect = SurfaceRect {
                origin: Origin { x: px(x), y: px(y) },
                size: Size {
                    width: px(col_w),
                    height: px(cell_h),
                },
            };
            let disabled = !self.constraints.is_enabled(date);
            let (selected, _) = classify_selection(sel, CalendarSelectionMode::Single, None, date);
            let mut node = SyntheticNode::new(slot as u64, Role::Button)
                .label(SharedString::from(date.format_iso()))
                .bounds(rect)
                .selected(selected)
                .disabled(disabled);
            if !disabled {
                node = node.actions([SemanticActionKind::Click]);
            }
            cx.push_child(node);
        }
        Ok(())
    }

    fn paint(&self, cx: &mut PaintContext) -> Result<()> {
        let grid_start = *cx.read(self.grid_start_sig)?;
        let sel = *cx.read(self.sel_sig)?;
        let mode = *cx.read(self.selection_mode_sig)?;
        let preview_end = if matches!(sel, CalendarSelection::Range { end: None, .. })
            && mode == CalendarSelectionMode::Range
        {
            *cx.read(self.hovered_date)?
        } else {
            None
        };
        let local_hover = *cx.read(self.local_hover_slot)?;
        let st = cx.read(self.style_sig)?;

        let has_dots = self.day_dot.is_some();
        let cell_h = if has_dots {
            st.cell_height_with_dots.get()
        } else {
            st.cell_height.get()
        };
        let gap = st.cell_gap.get();
        let col_w = ((cx.size.width.get() - 6.0 * gap).max(7.0)) / 7.0;
        let grid_top = WEEKDAY_H + WEEKDAY_GAP;

        // 1. Paint weekday header letters.
        for col in 0..7_usize {
            let para = &self.weekday_glyphs[col];
            let x = (col as f32) * (col_w + gap);
            let tx = x + ((col_w - para.content.width.get()) * 0.5).max(0.0);
            let ty = ((WEEKDAY_H - para.content.height.get()) * 0.5).max(0.0);
            cx.with_offset(
                Origin {
                    x: px(tx),
                    y: px(ty),
                },
                |cx| {
                    cx.draw_paragraph(para.clone(), para.content, st.weekday_fg);
                    Ok(())
                },
            )?;
        }

        // 2. Paint 6x7 day cells for in-month dates.
        let dot_r = st.event_dot_size.get() * 0.5;
        let radius = st.cell_radius;
        for slot in 0..42_usize {
            let date = grid_start.add_days(slot as i64);
            if date.month() != self.month_num {
                continue;
            }
            let row = slot / 7;
            let col = slot % 7;
            let x = (col as f32) * (col_w + gap);
            let y = grid_top + (row as f32) * (cell_h + gap);
            let disabled = !self.constraints.is_enabled(date);
            let (selected, in_range) = classify_selection(sel, mode, preview_end, date);
            let is_today = date == self.constraints.today;
            let is_hovered = !disabled && local_hover == Some(slot);

            let mut bg = if selected {
                st.cell_selected_bg
            } else if in_range {
                st.cell_range_bg
            } else if is_hovered {
                st.cell_hover_bg
            } else {
                st.cell_bg
            };
            let mut fg = if selected {
                st.cell_selected_fg
            } else if disabled {
                st.cell_disabled_fg
            } else if in_range {
                st.cell_range_fg
            } else {
                st.cell_fg
            };

            if disabled {
                bg = color_with_alpha(bg, st.cell_disabled_opacity);
                fg = color_with_alpha(fg, st.cell_disabled_opacity);
            }

            let cell_origin = Origin { x: px(x), y: px(y) };
            let cell_size = Size {
                width: px(col_w),
                height: px(cell_h),
            };

            if bg.alpha > 0 {
                cx.fill_rounded_rect(cell_origin, cell_size, radius, Fill::Solid(bg))?;
            }

            if is_today && !selected && st.cell_today_border_width.get() > 0.0 {
                let ring_color = if disabled {
                    color_with_alpha(st.cell_today_ring, st.cell_disabled_opacity)
                } else {
                    st.cell_today_ring
                };
                let mut border = BorderPaint::solid(st.cell_today_border_width, ring_color);
                border.radii = Corners::all(radius).fit_to(cell_size);
                cx.stroke_rect(cell_origin, cell_size, border)?;
            }

            let para = &self.day_glyphs[(date.day() - 1) as usize];
            let tx = x + ((col_w - para.content.width.get()) * 0.5).max(0.0);
            let ty = if has_dots {
                let text_area_h = (cell_h - st.event_dot_size.get() - 3.0).max(1.0);
                y + ((text_area_h - para.content.height.get()) * 0.5).max(0.0) + 1.0
            } else {
                y + ((cell_h - para.content.height.get()) * 0.5).max(0.0)
            };
            cx.with_offset(
                Origin {
                    x: px(tx),
                    y: px(ty),
                },
                |cx| {
                    cx.draw_paragraph(para.clone(), para.content, fg);
                    Ok(())
                },
            )?;

            if let Some(provider) = &self.day_dot
                && let Some(custom_dot) = provider(date)
            {
                let mut dot_color = if selected {
                    st.cell_selected_fg
                } else {
                    custom_dot
                };
                if disabled {
                    dot_color = color_with_alpha(dot_color, st.cell_disabled_opacity);
                }
                if dot_color.alpha > 0 && dot_r > 0.0 {
                    cx.fill_circle(
                        Origin {
                            x: px(x + col_w * 0.5),
                            y: px(y + cell_h - dot_r - 2.0),
                        },
                        px(dot_r),
                        Fill::Solid(dot_color),
                    )?;
                }
            }
        }

        Ok(())
    }
}

impl Render for YearCalendar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_rt = resolve_widget_theme(cx, self.theme);
        let icons = resolve_icons(cx, &WidgetIcons::default());

        let has_dots = self.day_dot.is_some();
        let grid_metrics = Rc::new(Cell::new((
            if has_dots { 26.0_f32 } else { 22.0_f32 },
            1.0_f32,
        )));

        let variant = self.variant;
        let style_hook = self.style_hook;
        let style_sig = cx
            .derived({
                let grid_metrics = Rc::clone(&grid_metrics);
                move |r| {
                    let spec = YearCalendarSpec {
                        variant: variant.as_deref(),
                    };
                    let mut st = match theme_rt {
                        Some(rt) => r.read(rt.state_signal())?.theme.year_calendar_style(spec),
                        None => UnstyledTheme.year_calendar_style(spec),
                    };
                    if let Some(hook) = &style_hook {
                        hook(&mut st, r)?;
                    }
                    let cell_h = if has_dots {
                        st.cell_height_with_dots.get()
                    } else {
                        st.cell_height.get()
                    };
                    grid_metrics.set((cell_h, st.cell_gap.get()));
                    Ok(st)
                }
            })
            .expect("year calendar style");

        let state = self.state;
        let locale = self.locale;
        let first_weekday = self.first_weekday.unwrap_or(locale.first_weekday);
        let selection_mode_src = self.selection_mode;
        let selection_mode_sig = cx
            .derived(move |r| {
                Ok(match selection_mode_src {
                    SelectionModeSource::Fixed(m) => m,
                    SelectionModeSource::Signal(s) => *r.read(s)?,
                })
            })
            .expect("year calendar selection mode");

        let constraints = CalendarConstraints {
            today: self.today,
            min_date: self.min_date,
            max_date: self.max_date,
            date_enabled: self.date_enabled,
        };
        let day_dot = self.day_dot;
        let on_change = self.on_change;
        let on_month_click = self.on_month_click;
        let hovered_date: Signal<Option<CalendarDate>> = cx.signal(None);

        let month_sig = state.displayed_month_signal();
        let year_sig = cx
            .derived(move |r| Ok(r.read(month_sig)?.year))
            .expect("year calendar active year");

        // Pre-shape 7 weekday headers and 31 day numbers ONCE for all 12 months.
        let initial_style = cx.read(style_sig).expect("initial year style").clone();
        let wd_typo = typography_with_weight(
            initial_style.weekday_font_size,
            initial_style.weekday_font_weight,
        );
        let day_typo =
            typography_with_weight(initial_style.cell_font_size, initial_style.cell_font_weight);

        let weekday_glyphs: Rc<[Rc<Paragraph>; 7]> = Rc::new(std::array::from_fn(|col| {
            let wd =
                Weekday::from_days_from_monday(first_weekday.num_days_from_monday() + col as u8);
            let full = &locale.weekday_short_names[wd.num_days_from_monday() as usize];
            let letter = full
                .as_str()
                .chars()
                .next()
                .map(|c| SharedString::from(c.to_string()))
                .unwrap_or_else(|| full.clone());
            cx.shape_text(letter, &wd_typo, Query::Natural)
                .expect("shape weekday glyph")
        }));

        let day_glyphs: Rc<[Rc<Paragraph>; 31]> = Rc::new(std::array::from_fn(|idx| {
            cx.shape_text(
                date::day_number_str((idx + 1) as u8),
                &day_typo,
                Query::Natural,
            )
            .expect("shape day glyph")
        }));

        let mut root = div()
            .w_full()
            .flex()
            .flex_col()
            .text_color(Property::from_signal(style_sig, |st| st.text_color))
            .role(Role::Region)
            .label(self.accessible_label)
            .focusable()
            .tab_stop(false)
            .on_focus_within({
                let state = state.clone();
                let on_change = on_change.clone();
                move |inside, cx| {
                    if !inside {
                        cx.set(hovered_date, None)?;
                        if state.cancel_incomplete_selection(cx)?
                            && let Some(cb) = &on_change
                        {
                            cb(CalendarSelection::None, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .bind_base_style(style_sig, true, |st, s| {
                s.pt(st.padding.top)
                    .pr(st.padding.right)
                    .pb(st.padding.bottom)
                    .pl(st.padding.left)
                    .gap(st.gap)
                    .rounded(st.radius)
                    .border(st.border_width)
                    .border_style(st.border_style)
                    .border_color(st.border_color)
                    .bg(Background::Fixed(st.bg.clone()))
            });

        if self.show_header {
            let year_label = cx
                .derived(move |r| Ok(SharedString::from(r.read(year_sig)?.to_string())))
                .expect("year title");

            let mut left_controls = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(Property::from_signal(style_sig, |st| {
                    AbsoluteLength::from(st.header_gap)
                }))
                .child(year_nav_button(
                    BuiltinIcon::ChevronLeft,
                    SharedString::from("Previous year"),
                    icons.clone(),
                    style_sig,
                    {
                        let state = state.clone();
                        move |cx| {
                            let cur = state.displayed_month(cx)?;
                            if let Some(prev) = YearMonth::new(cur.year - 1, cur.month) {
                                state.set_month(cx, prev)?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(
                    text(year_label)
                        .text_size(Property::from_signal(style_sig, |st| {
                            AbsoluteLength::from(st.header_font_size)
                        }))
                        .font_weight(Property::from_signal(style_sig, |st| st.header_font_weight))
                        .text_color(Property::from_signal(style_sig, |st| st.header_fg)),
                )
                .child(year_nav_button(
                    BuiltinIcon::ChevronRight,
                    SharedString::from("Next year"),
                    icons.clone(),
                    style_sig,
                    {
                        let state = state.clone();
                        move |cx| {
                            let cur = state.displayed_month(cx)?;
                            if let Some(next) = YearMonth::new(cur.year + 1, cur.month) {
                                state.set_month(cx, next)?;
                            }
                            Ok(())
                        }
                    },
                ));

            let mut header_row = div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between();

            if self.show_today_button {
                let state = state.clone();
                let on_change = on_change.clone();
                let constraints = constraints.clone();
                let today_date = self.today;
                let today_btn =
                    year_today_button(locale.today_label.clone(), style_sig, move |cx| {
                        state.go_to_today(cx, today_date)?;
                        if *cx.read(selection_mode_sig)? == CalendarSelectionMode::Single
                            && constraints.is_enabled(today_date)
                        {
                            let next =
                                state.select_date(cx, today_date, CalendarSelectionMode::Single)?;
                            if let Some(cb) = &on_change {
                                cb(next, cx)?;
                            }
                        }
                        Ok(())
                    });
                header_row = header_row.child(left_controls).child(today_btn);
            } else {
                left_controls = left_controls.flex_shrink(0.0);
                header_row = header_row.child(left_controls);
            }

            root = root.child(header_row);
        }

        let cols = self.columns;
        let rows = 12_usize.div_ceil(cols);
        let mut grid = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(Property::from_signal(style_sig, |st| {
                AbsoluteLength::from(st.gap)
            }))
            .on_hover(move |entered, cx| {
                if !entered {
                    cx.set(hovered_date, None)?;
                }
                Ok(())
            });

        for row_idx in 0..rows {
            let mut row_div = div()
                .w_full()
                .flex()
                .flex_row()
                .gap(Property::from_signal(style_sig, |st| {
                    AbsoluteLength::from(st.gap)
                }));
            for col_idx in 0..cols {
                let month_idx = row_idx * cols + col_idx;
                if month_idx >= 12 {
                    row_div = row_div.child(div().flex_1());
                    continue;
                }
                let month_num = (month_idx + 1) as u8;
                let month_name = locale.month_names[month_idx].clone();
                row_div = row_div.child(build_month_card(
                    month_num,
                    month_name,
                    first_weekday,
                    year_sig,
                    state.clone(),
                    selection_mode_sig,
                    constraints.clone(),
                    day_dot.clone(),
                    hovered_date,
                    style_sig,
                    Rc::clone(&grid_metrics),
                    Rc::clone(&weekday_glyphs),
                    Rc::clone(&day_glyphs),
                    on_change.clone(),
                    on_month_click.clone(),
                ));
            }
            grid = grid.child(row_div);
        }

        root = root.child(grid);
        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            match decorator(root, cx) {
                Ok(el) => el,
                Err(_) => div().into_element(),
            }
        } else {
            root.into_element()
        }
    }
}

fn year_nav_button(
    icon: BuiltinIcon,
    label: SharedString,
    icons: WidgetIcons,
    style_sig: Signal<YearCalendarStyle>,
    on_press: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
    solor::component(move |cx| {
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);

        let nav_vis = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                let is_pressed = *r.read(pressed)?;
                let is_hovered = *r.read(hovered)?;
                Ok(YearNavVisual {
                    size: st.nav_size,
                    radius: st.nav_radius,
                    bg: if is_pressed {
                        st.nav_pressed_bg.clone()
                    } else if is_hovered {
                        st.nav_hover_bg.clone()
                    } else {
                        st.nav_bg.clone()
                    },
                    fg: if is_pressed || is_hovered {
                        st.nav_hover_fg
                    } else {
                        st.nav_fg
                    },
                    focus_ring: st.focus_ring,
                    focused: *r.read(focus_visible)?,
                })
            })
            .expect("year nav visual");

        let fg_sig = cx
            .derived(move |r| Ok(r.read(nav_vis)?.fg))
            .expect("year nav fg");

        div()
            .flex()
            .items_center()
            .justify_center()
            .cursor(Cursor::Pointer)
            .role(Role::Button)
            .label(label)
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
            .on_hover(move |entered, cx| {
                cx.set(hovered, entered)?;
                if !entered {
                    cx.set(pressed, false)?;
                }
                Ok(())
            })
            .on_pointer_down(move |_, cx| cx.set(pressed, true))
            .on_pointer_up(move |_, cx| cx.set(pressed, false))
            .on_pointer_cancel(move |_, cx| cx.set(pressed, false))
            .on_click(move |cx| on_press(cx))
            .bind_base_style(nav_vis, true, |v, s| {
                let s = s
                    .w(v.size)
                    .h(v.size)
                    .rounded(v.radius)
                    .bg(Background::Fixed(v.bg.clone()));
                apply_focus_outline(s, v.focus_ring, v.focused)
            })
            .child(icons.resolve(icon).render(
                &IconContext {
                    size: Property::from(px(14.0)),
                    color: fg_sig,
                },
                cx,
            ))
            .into_element()
    })
    .into_element()
}

fn year_today_button(
    label: SharedString,
    style_sig: Signal<YearCalendarStyle>,
    on_press: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
    solor::component(move |cx| {
        let hovered = cx.signal(false);
        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);

        let btn_vis = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                Ok(YearTodayVisual {
                    radius: st.nav_radius,
                    bg: if *r.read(hovered)? {
                        st.nav_hover_bg.clone()
                    } else {
                        Fill::from(TRANSPARENT)
                    },
                    focus_ring: st.focus_ring,
                    focused: *r.read(focus_visible)?,
                })
            })
            .expect("year today visual");

        div()
            .h(px(28.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(Cursor::Pointer)
            .role(Role::Button)
            .label(label.clone())
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_click(move |cx| on_press(cx))
            .bind_base_style(btn_vis, false, |v, s| {
                let s = s.rounded(v.radius).bg(Background::Fixed(v.bg.clone()));
                apply_focus_outline(s, v.focus_ring, v.focused)
            })
            .child(
                text(label)
                    .text_size(px(12.0))
                    .font_weight(500_u16)
                    .text_color(Property::from_signal(style_sig, |st| st.cell_today_ring)),
            )
            .into_element()
    })
    .into_element()
}

#[allow(clippy::too_many_arguments)]
fn build_month_card(
    month_num: u8,
    month_name: SharedString,
    first_weekday: Weekday,
    year_sig: Signal<i32>,
    state: CalendarState,
    selection_mode_sig: Signal<CalendarSelectionMode>,
    constraints: CalendarConstraints,
    day_dot: Option<DayDotProvider>,
    hovered_date: Signal<Option<CalendarDate>>,
    style_sig: Signal<YearCalendarStyle>,
    grid_metrics: Rc<Cell<(f32, f32)>>,
    weekday_glyphs: Rc<[Rc<Paragraph>; 7]>,
    day_glyphs: Rc<[Rc<Paragraph>; 31]>,
    on_change: Option<CalendarChangeCallback>,
    on_month_click: Option<MonthClickCallback>,
) -> AnyElement {
    solor::component(move |cx| {
        let card_hovered = cx.signal(false);
        let hdr_hovered = cx.signal(false);
        let hdr_focus = FocusHandle::new();
        let hdr_focus_visible = cx.signal(false);
        let local_hover_slot: Signal<Option<usize>> = cx.signal(None);
        let pressed_slot: Rc<Cell<Option<usize>>> = Rc::new(Cell::new(None));

        let ym_sig = cx
            .derived(move |r| {
                let year = *r.read(year_sig)?;
                Ok(YearMonth::new(year, month_num).expect("valid month 1..=12"))
            })
            .expect("month card YearMonth");

        let grid_start_sig = cx
            .derived(move |r| Ok(r.read(ym_sig)?.month_grid_start(first_weekday)))
            .expect("month card grid start");

        let hdr_fg = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                Ok(if *r.read(hdr_hovered)? {
                    st.month_header_hover_fg
                } else {
                    st.month_header_fg
                })
            })
            .expect("month header fg");

        let hdr_vis = cx
            .derived(move |r| {
                Ok(MonthHeaderVisual {
                    focus_ring: r.read(style_sig)?.focus_ring,
                    focused: *r.read(hdr_focus_visible)?,
                })
            })
            .expect("month header visual");

        let card_vis = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                let is_hovered = *r.read(card_hovered)?;
                Ok(MonthCardVisual {
                    padding: st.card_padding,
                    radius: st.card_radius,
                    border_width: st.card_border_width,
                    border_style: st.card_border_style,
                    border_color: if is_hovered {
                        st.card_hover_border_color
                    } else {
                        st.card_border_color
                    },
                    bg: if is_hovered {
                        st.card_hover_bg.clone()
                    } else {
                        st.card_bg.clone()
                    },
                })
            })
            .expect("month card visual");

        let mut month_header_row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .mb(px(6.0))
            .child(
                div()
                    .flex_shrink(0.0)
                    .whitespace_nowrap()
                    .px(px(4.0))
                    .py(px(2.0))
                    .rounded(px(6.0))
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label(month_name.clone())
                    .tab_stop(true)
                    .track_focus(hdr_focus)
                    .on_focus_visible(move |vis, cx| cx.set(hdr_focus_visible, vis))
                    .on_hover(move |entered, cx| cx.set(hdr_hovered, entered))
                    .on_click({
                        let state = state.clone();
                        let on_month_click = on_month_click.clone();
                        move |cx| {
                            let ym = *cx.read(ym_sig)?;
                            state.set_month(cx, ym)?;
                            if let Some(cb) = &on_month_click {
                                cb(ym, cx)?;
                            }
                            Ok(())
                        }
                    })
                    .bind_base_style(hdr_vis, false, |v, s| {
                        apply_focus_outline(s, v.focus_ring, v.focused)
                    })
                    .child(
                        text(month_name.clone())
                            .whitespace_nowrap()
                            .text_size(Property::from_signal(style_sig, |st| {
                                AbsoluteLength::from(st.month_header_font_size)
                            }))
                            .font_weight(Property::from_signal(style_sig, |st| {
                                st.month_header_font_weight
                            }))
                            .text_color(Property::from_signal(hdr_fg, |&c| c)),
                    ),
            );

        if let Some(provider) = &day_dot {
            let summary_dots = cx
                .derived({
                    let provider = provider.clone();
                    move |r| {
                        let ym = *r.read(ym_sig)?;
                        let mut out: [Option<Rgba>; 3] = [None; 3];
                        let mut len = 0_usize;
                        for day in 1..=ym.days_in_month() {
                            if let Some(date) = CalendarDate::from_ymd(ym.year, ym.month, day)
                                && let Some(color) = provider(date)
                                && !out[..len].contains(&Some(color))
                            {
                                out[len] = Some(color);
                                len += 1;
                                if len == 3 {
                                    break;
                                }
                            }
                        }
                        Ok(out)
                    }
                })
                .expect("month summary dots");

            let dots_badge = div().w(px(24.0)).h(px(8.0)).paint(move |pcx| {
                let dots = *pcx.read(summary_dots)?;
                for (count, dot) in dots.into_iter().flatten().enumerate() {
                    let cx_pos = pcx.size.width.get() - 3.0 - (count as f32) * 8.0;
                    pcx.fill_circle(
                        Origin {
                            x: px(cx_pos),
                            y: px(4.0),
                        },
                        px(2.5),
                        Fill::Solid(dot),
                    )?;
                }
                Ok(())
            });
            month_header_row = month_header_row.child(dots_badge);
        }

        let sel_sig = state.selection_signal();
        let days_grid = element(MonthDaysGrid {
            month_num,
            grid_start_sig,
            sel_sig,
            selection_mode_sig,
            hovered_date,
            local_hover_slot,
            style_sig,
            metrics: Rc::clone(&grid_metrics),
            constraints: constraints.clone(),
            day_dot: day_dot.clone(),
            weekday_glyphs: Rc::clone(&weekday_glyphs),
            day_glyphs: Rc::clone(&day_glyphs),
        })
        .w_full()
        .role(Role::Group)
        .cursor(Property::from_signal(local_hover_slot, |s| {
            if s.is_some() {
                Cursor::Pointer
            } else {
                Cursor::Default
            }
        }))
        .on_hover_position({
            let constraints = constraints.clone();
            let grid_metrics = Rc::clone(&grid_metrics);
            move |pos, cx| {
                let Some(hp) = pos else {
                    cx.set(local_hover_slot, None)?;
                    return Ok(());
                };
                let (cell_h, gap) = grid_metrics.get();
                let Some(slot) = hit_slot(hp.position, hp.size, cell_h, gap) else {
                    cx.set(local_hover_slot, None)?;
                    return Ok(());
                };
                let date = cx.read(grid_start_sig)?.add_days(slot as i64);
                if date.month() == month_num && constraints.is_enabled(date) {
                    cx.set(local_hover_slot, Some(slot))?;
                    cx.set(hovered_date, Some(date))?;
                } else {
                    cx.set(local_hover_slot, None)?;
                }
                Ok(())
            }
        })
        .on_pointer_down({
            let constraints = constraints.clone();
            let grid_metrics = Rc::clone(&grid_metrics);
            let pressed_slot = Rc::clone(&pressed_slot);
            move |event, cx| {
                if !event.is_primary_action() {
                    return Ok(());
                }
                let (cell_h, gap) = grid_metrics.get();
                let hit = hit_slot(event.content_position(), event.content_size(), cell_h, gap)
                    .filter(|&slot| {
                        cx.read(grid_start_sig).ok().is_some_and(|start| {
                            let d = start.add_days(slot as i64);
                            d.month() == month_num && constraints.is_enabled(d)
                        })
                    });
                pressed_slot.set(hit);
                Ok(())
            }
        })
        .on_pointer_up({
            let state = state.clone();
            let constraints = constraints.clone();
            let grid_metrics = Rc::clone(&grid_metrics);
            let pressed_slot = Rc::clone(&pressed_slot);
            let on_change = on_change.clone();
            move |event, cx| {
                let down_slot = pressed_slot.take();
                if !event.is_primary_action() {
                    return Ok(());
                }
                let Some(down_slot) = down_slot else {
                    return Ok(());
                };
                let (cell_h, gap) = grid_metrics.get();
                let up_slot = hit_slot(event.content_position(), event.content_size(), cell_h, gap);
                if up_slot != Some(down_slot) {
                    return Ok(());
                }
                let date = cx.read(grid_start_sig)?.add_days(down_slot as i64);
                if date.month() != month_num || !constraints.is_enabled(date) {
                    return Ok(());
                }
                let mode = *cx.read(selection_mode_sig)?;
                let next = state.select_date(cx, date, mode)?;
                if next.is_complete() {
                    cx.set(hovered_date, None)?;
                }
                if let Some(cb) = &on_change {
                    cb(next, cx)?;
                }
                Ok(())
            }
        })
        .on_pointer_cancel({
            let pressed_slot = Rc::clone(&pressed_slot);
            move |_, _| {
                pressed_slot.set(None);
                Ok(())
            }
        })
        .on_synthetic_semantic_action({
            let state = state.clone();
            let constraints = constraints.clone();
            let on_change = on_change.clone();
            move |key, action, cx| {
                if !matches!(action, SemanticAction::Click) {
                    return Ok(false);
                }
                let Ok(slot) = usize::try_from(key) else {
                    return Ok(false);
                };
                if slot >= 42 {
                    return Ok(false);
                }
                let date = cx.read(grid_start_sig)?.add_days(slot as i64);
                if date.month() != month_num || !constraints.is_enabled(date) {
                    return Ok(false);
                }
                let mode = *cx.read(selection_mode_sig)?;
                let next = state.select_date(cx, date, mode)?;
                if next.is_complete() {
                    cx.set(hovered_date, None)?;
                }
                if let Some(cb) = &on_change {
                    cb(next, cx)?;
                }
                Ok(true)
            }
        });

        div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .on_hover(move |entered, cx| cx.set(card_hovered, entered))
            .bind_base_style(card_vis, true, |v, s| {
                s.pt(v.padding.top)
                    .pr(v.padding.right)
                    .pb(v.padding.bottom)
                    .pl(v.padding.left)
                    .rounded(v.radius)
                    .border(v.border_width)
                    .border_style(v.border_style)
                    .border_color(v.border_color)
                    .bg(Background::Fixed(v.bg.clone()))
            })
            .child(month_header_row)
            .child(days_grid)
            .into_element()
    })
    .into_element()
}
