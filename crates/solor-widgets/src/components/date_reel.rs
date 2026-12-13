//! Cylindrical 3D drum date and time wheel picker.
use std::{cell::RefCell, f32::consts::PI, rc::Rc, time::Instant};

use anyhow::Result;
use solor::{
    Context, IntoElement, Render, SharedString, Signal, StyleRefinement, Styled, div,
    keyboard::Key,
    pointer::PointerId,
    px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Overflow, PointerEvents, Property, Transform},
    text,
};

use super::{
    CalendarLocale,
    shared::{FrameClock, SpringState, rubber_band},
};
use crate::appearance::{
    DateReelSpec, DateReelStyle, WidgetThemeRuntime, color_with_alpha, resolve_widget_theme,
};

type ChangeCallback = Rc<dyn Fn(DateReelValue, &mut Context<'_>) -> Result<()>>;

const ANGLE_RAD: f32 = (20.0 * PI) / 180.0;
const DRUM_RADIUS_ROWS: f32 = 3.36;
const DRUM_DEPTH: f32 = 4.0;
const FADE_POW: f32 = 1.5;
const DRAG_PX_PER_ROW: f32 = 42.0;
const FRICTION: f32 = 3.0;
const SPRING_SETTLE: (f32, f32) = (17.5, 1.04);
const SPRING_EXTERNAL: (f32, f32) = (12.75, 1.04);
const STRETCH_LIMIT: f32 = 3.0;
const STRETCH_RESIST: f32 = 0.5;
const WHEEL_PX_PER_ROW: f32 = 60.0;
const VISIBLE_SLOT_DELTA: [i32; 7] = [-3, -2, -1, 0, 1, 2, 3];

/// Localizable display & accessibility labels for [`DateReel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateReelLabels {
    /// Month names for January (`0`) through December (`11`).
    pub month_names: [SharedString; 12],
    /// 12-hour period labels `[AM, PM]`.
    pub meridiem: [SharedString; 2],
    /// Accessible column label for months.
    pub month_label: SharedString,
    /// Accessible column label for days.
    pub day_label: SharedString,
    /// Accessible column label for years.
    pub year_label: SharedString,
    /// Accessible column label for hours.
    pub hour_label: SharedString,
    /// Accessible column label for minutes.
    pub minute_label: SharedString,
    /// Accessible column label for the AM/PM period column.
    pub meridiem_label: SharedString,
}

impl Default for DateReelLabels {
    fn default() -> Self {
        Self {
            month_names: CalendarLocale::default().month_short_names,
            meridiem: [SharedString::from("AM"), SharedString::from("PM")],
            month_label: SharedString::from("Month"),
            day_label: SharedString::from("Day"),
            year_label: SharedString::from("Year"),
            hour_label: SharedString::from("Hour"),
            minute_label: SharedString::from("Minute"),
            meridiem_label: SharedString::from("Period"),
        }
    }
}

impl DateReelLabels {
    /// Applies short month names from a [`CalendarLocale`], keeping other defaults intact.
    pub fn with_calendar_locale(mut self, locale: &CalendarLocale) -> Self {
        self.month_names = locale.month_short_names.clone();
        self
    }
}

/// Display configuration of a [`DateReel`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateReelMode {
    /// Month, day, year, hour, minute (and meridiem in 12h mode).
    #[default]
    DateTime,
    /// Month, day, and year wheels only.
    Date,
    /// Hour, minute (and meridiem in 12h mode) wheels only.
    Time,
}

/// Calendar and clock value edited by [`DateReel`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateReelValue {
    /// Full Gregorian year (e.g. `2026`).
    pub year: i32,
    /// Month in `1..=12`.
    pub month: u8,
    /// Day of month in `1..=days_in_month(year, month)`.
    pub day: u8,
    /// 24-hour clock hour in `0..=23`.
    pub hour: u8,
    /// Minute in `0..=59`.
    pub minute: u8,
}

impl Default for DateReelValue {
    fn default() -> Self {
        Self::new(2026, 12, 13, 15, 30)
    }
}

impl DateReelValue {
    /// Builds a normalized [`DateReelValue`], clamping month/day/hour/minute to calendar bounds.
    pub fn new(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Self {
        let month = month.clamp(1, 12);
        let max_day = Self::days_in_month(year, month);
        Self {
            year,
            month,
            day: day.clamp(1, max_day),
            hour: hour.min(23),
            minute: minute.min(59),
        }
    }

    /// Returns the number of days in `(year, month)` accounting for Gregorian leap years.
    pub fn days_in_month(year: i32, month: u8) -> u8 {
        match month.clamp(1, 12) {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
                if leap { 29 } else { 28 }
            }
            _ => 31,
        }
    }

    /// Formats this value as ISO-8601 text according to `mode`.
    pub fn format_iso(self, mode: DateReelMode) -> String {
        let v = Self::new(self.year, self.month, self.day, self.hour, self.minute);
        match mode {
            DateReelMode::DateTime => format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}",
                v.year, v.month, v.day, v.hour, v.minute
            ),
            DateReelMode::Date => format!("{:04}-{:02}-{:02}", v.year, v.month, v.day),
            DateReelMode::Time => format!("{:02}:{:02}", v.hour, v.minute),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReelKind {
    Month,
    Day,
    Year,
    Hour,
    Minute,
    DayPeriod,
}

#[derive(Clone, Copy, Debug)]
struct ColumnSpec {
    kind: ReelKind,
    width: f32,
    min: i32,
    count: i32,
    step: i32,
    cyclic: bool,
    hour_24: bool,
}

impl ColumnSpec {
    fn index_for(self, value: DateReelValue) -> i32 {
        let raw = match self.kind {
            ReelKind::Month => i32::from(value.month) - self.min,
            ReelKind::Day => i32::from(value.day) - self.min,
            ReelKind::Year => value.year - self.min,
            ReelKind::Hour => {
                if self.hour_24 {
                    i32::from(value.hour)
                } else {
                    let h12 = i32::from(value.hour % 12);
                    if h12 == 0 { 11 } else { h12 - 1 }
                }
            }
            ReelKind::Minute => i32::from(value.minute) / self.step,
            ReelKind::DayPeriod => i32::from(value.hour >= 12),
        };
        if self.cyclic {
            raw.rem_euclid(self.count.max(1))
        } else {
            raw.clamp(0, (self.count - 1).max(0))
        }
    }

    fn value_at(self, idx: i32) -> i32 {
        let i = if self.cyclic {
            idx.rem_euclid(self.count.max(1))
        } else {
            idx.clamp(0, (self.count - 1).max(0))
        };
        self.min + i * self.step
    }

    fn a11y_label(self, labels: &DateReelLabels) -> &SharedString {
        match self.kind {
            ReelKind::Month => &labels.month_label,
            ReelKind::Day => &labels.day_label,
            ReelKind::Year => &labels.year_label,
            ReelKind::Hour => &labels.hour_label,
            ReelKind::Minute => &labels.minute_label,
            ReelKind::DayPeriod => &labels.meridiem_label,
        }
    }

    fn label_at(self, idx: i32, labels: &DateReelLabels) -> SharedString {
        if !self.cyclic && (idx < 0 || idx >= self.count) {
            return SharedString::default();
        }
        let val = self.value_at(idx);
        match self.kind {
            ReelKind::Month => labels.month_names[(val - 1).clamp(0, 11) as usize].clone(),
            ReelKind::Day | ReelKind::Minute => SharedString::from(format!("{val:02}")),
            ReelKind::Hour => {
                if self.hour_24 {
                    SharedString::from(format!("{val:02}"))
                } else {
                    SharedString::from(format!("{val}"))
                }
            }
            ReelKind::Year => SharedString::from(format!("{val}")),
            ReelKind::DayPeriod => labels.meridiem[if val == 0 { 0 } else { 1 }].clone(),
        }
    }

    fn apply_index(self, mut current: DateReelValue, idx: i32) -> DateReelValue {
        let val = self.value_at(idx);
        match self.kind {
            ReelKind::Month => current.month = val.clamp(1, 12) as u8,
            ReelKind::Day => current.day = val.clamp(1, 31) as u8,
            ReelKind::Year => current.year = val,
            ReelKind::Hour => {
                if self.hour_24 {
                    current.hour = val.clamp(0, 23) as u8;
                } else {
                    let pm = current.hour >= 12;
                    let h12 = (val.clamp(1, 12) % 12) as u8;
                    current.hour = h12 + if pm { 12 } else { 0 };
                }
            }
            ReelKind::Minute => current.minute = val.clamp(0, 59) as u8,
            ReelKind::DayPeriod => {
                let is_pm = val != 0;
                let base12 = current.hour % 12;
                current.hour = base12 + if is_pm { 12 } else { 0 };
            }
        }
        DateReelValue::new(
            current.year,
            current.month,
            current.day,
            current.hour,
            current.minute,
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct ColumnMotion {
    pos: f32,
    target: i32,
    spring: SpringState,
    glide_vel: f32,
    gliding: bool,
    wait: f32,
    external_pace: bool,
    moving: bool,
    dragging: bool,
    pointer_id: Option<PointerId>,
    down_y: f32,
    pos0: f32,
    moved_px: f32,
    last_y: f32,
    last_t: Option<Instant>,
    vel_rows_s: f32,
}

impl ColumnMotion {
    fn settled(initial_idx: i32) -> Self {
        Self {
            pos: initial_idx as f32,
            target: initial_idx,
            spring: SpringState::settled(initial_idx as f32),
            glide_vel: 0.0,
            gliding: false,
            wait: 0.0,
            external_pace: false,
            moving: false,
            dragging: false,
            pointer_id: None,
            down_y: 0.0,
            pos0: initial_idx as f32,
            moved_px: 0.0,
            last_y: 0.0,
            last_t: None,
            vel_rows_s: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct RowRender {
    label: SharedString,
    y_offset: f32,
    scale: f32,
    opacity: f32,
    in_band: bool,
}

impl Default for RowRender {
    fn default() -> Self {
        Self {
            label: SharedString::default(),
            y_offset: 0.0,
            scale: 1.0,
            opacity: 0.0,
            in_band: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ColumnFrame {
    rows: [RowRender; 7],
}

impl Default for ColumnFrame {
    fn default() -> Self {
        Self {
            rows: std::array::from_fn(|_| RowRender::default()),
        }
    }
}

fn compute_column_frame(
    spec: ColumnSpec,
    pos: f32,
    row_h: f32,
    labels: &DateReelLabels,
) -> ColumnFrame {
    let center = pos.round() as i32;
    let radius_px = DRUM_RADIUS_ROWS * row_h;
    let mut rows = std::array::from_fn(|_| RowRender::default());
    for (slot_i, delta) in VISIBLE_SLOT_DELTA.iter().enumerate() {
        let idx = center + delta;
        let label = spec.label_at(idx, labels);
        if label.is_empty() {
            continue;
        }
        let diff = idx as f32 - pos;
        let angle = diff * ANGLE_RAD;
        if angle.abs() >= PI * 0.48 {
            continue;
        }
        let y_offset = radius_px * angle.sin();
        let persp = DRUM_DEPTH / (DRUM_DEPTH + (1.0 - angle.cos()));
        let opacity = angle.cos().max(0.0).powf(FADE_POW);
        let in_band = diff.abs() < 0.48;
        rows[slot_i] = RowRender {
            label,
            y_offset,
            scale: persp,
            opacity: opacity.clamp(0.0, 1.0),
            in_band,
        };
    }
    ColumnFrame { rows }
}

/// Cylindrical 3D drum date and time wheel picker supporting drag momentum, wheel, and keyboard input.
///
/// Styled via [`crate::WidgetTheme::date_reel_style`]. All displayed month names and 12-hour period
/// strings default to English via [`DateReelLabels::default`] and can be localized via
/// [`Self::labels`], [`Self::locale`], [`Self::month_names`], or [`Self::meridiem_labels`].
pub struct DateReel {
    value: Signal<DateReelValue>,
    mode: DateReelMode,
    min_year: i32,
    max_year: i32,
    minute_step: u8,
    hour_24: bool,
    labels: DateReelLabels,
    variant: Option<SharedString>,
    disabled: Property<bool>,
    on_change: Option<ChangeCallback>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
}

impl DateReel {
    /// Creates a wheel picker bound two-way to `value`.
    pub fn new(value: Signal<DateReelValue>) -> Self {
        Self {
            value,
            mode: DateReelMode::DateTime,
            min_year: 2020,
            max_year: 2035,
            minute_step: 5,
            hour_24: false,
            labels: DateReelLabels::default(),
            variant: None,
            disabled: false.into(),
            on_change: None,
            theme: None,
            user_style: StyleRefinement::default(),
        }
    }

    /// Chooses `DateTime` (default), `Date`, or `Time` wheels.
    pub fn mode(mut self, mode: DateReelMode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets minimum selectable year (`2020` default).
    pub fn min_year(mut self, year: i32) -> Self {
        self.min_year = year;
        self
    }

    /// Sets maximum selectable year (`2035` default).
    pub fn max_year(mut self, year: i32) -> Self {
        self.max_year = year;
        self
    }

    /// Sets minute interval (`1..=30`, default `5`).
    pub fn minute_step(mut self, step: u8) -> Self {
        self.minute_step = step.clamp(1, 30);
        self
    }

    /// Uses 24-hour (`true`) vs 12-hour + meridiem (`false`, default) clock format.
    pub fn hour_24(mut self, enabled: bool) -> Self {
        self.hour_24 = enabled;
        self
    }

    /// Replaces the full [`DateReelLabels`] bundle (month names, AM/PM, and accessible column names).
    pub fn labels(mut self, labels: DateReelLabels) -> Self {
        self.labels = labels;
        self
    }

    /// Applies localized short month names from a [`CalendarLocale`].
    pub fn locale(mut self, locale: &CalendarLocale) -> Self {
        self.labels.month_names = locale.month_short_names.clone();
        self
    }

    /// Overrides the 12 month display names (January..=December).
    pub fn month_names(mut self, names: [impl Into<SharedString>; 12]) -> Self {
        self.labels.month_names = names.map(Into::into);
        self
    }

    /// Overrides the 12-hour period labels (`am`, `pm`).
    pub fn meridiem_labels(
        mut self,
        am: impl Into<SharedString>,
        pm: impl Into<SharedString>,
    ) -> Self {
        self.labels.meridiem = [am.into(), pm.into()];
        self
    }

    /// Sets the named visual variant passed to [`crate::WidgetTheme::date_reel_style`].
    pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Disables dragging, wheel, and keyboard input when `true`.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Callback fired whenever a wheel settles or steps to a new [`DateReelValue`].
    pub fn on_change(
        mut self,
        callback: impl Fn(DateReelValue, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Binds an explicit [`WidgetThemeRuntime`] instead of reading context.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }
}

impl Styled for DateReel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for DateReel {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let value_sig = self.value;
        let disabled_prop = self.disabled;
        let on_change = self.on_change;
        let variant = self.variant;
        let labels = Rc::new(self.labels);
        let initial_val = *cx.read(value_sig).unwrap_or(&DateReelValue::default());
        let min_y = self.min_year.min(self.max_year);
        let max_y = self.max_year.max(min_y);
        let year_count = (max_y - min_y + 1).max(1);
        let min_step = i32::from(self.minute_step.clamp(1, 30));
        let min_count = (60 / min_step).max(1);

        let theme_sig = runtime.map(|rt| rt.state_signal());
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("date reel disabled");

        let resolved = cx
            .derived({
                let variant = variant.clone();
                move |r| {
                    let spec = DateReelSpec {
                        variant: variant.as_deref(),
                    };
                    if let Some(sig) = theme_sig {
                        let ts = r.read(sig)?;
                        Ok((ts.theme.date_reel_style(spec), ts.reduced_motion))
                    } else {
                        Ok((DateReelStyle::unstyled(spec), false))
                    }
                }
            })
            .expect("date reel style");

        let initial_style = &cx.read(resolved).expect("initial date reel style").0;
        let row_h = initial_style.row_height.get().max(1.0);
        let visible_rows = initial_style.visible_rows.max(1);
        let viewport_h = row_h * visible_rows as f32;

        let mut specs = Vec::new();
        if matches!(self.mode, DateReelMode::DateTime | DateReelMode::Date) {
            specs.push(ColumnSpec {
                kind: ReelKind::Month,
                width: 56.0,
                min: 1,
                count: 12,
                step: 1,
                cyclic: true,
                hour_24: self.hour_24,
            });
            specs.push(ColumnSpec {
                kind: ReelKind::Day,
                width: 42.0,
                min: 1,
                count: i32::from(DateReelValue::days_in_month(
                    initial_val.year,
                    initial_val.month,
                )),
                step: 1,
                cyclic: true,
                hour_24: self.hour_24,
            });
            specs.push(ColumnSpec {
                kind: ReelKind::Year,
                width: 60.0,
                min: min_y,
                count: year_count,
                step: 1,
                cyclic: false,
                hour_24: self.hour_24,
            });
        }
        if matches!(self.mode, DateReelMode::DateTime | DateReelMode::Time) {
            specs.push(ColumnSpec {
                kind: ReelKind::Hour,
                width: 42.0,
                min: if self.hour_24 { 0 } else { 1 },
                count: if self.hour_24 { 24 } else { 12 },
                step: 1,
                cyclic: true,
                hour_24: self.hour_24,
            });
            specs.push(ColumnSpec {
                kind: ReelKind::Minute,
                width: 42.0,
                min: 0,
                count: min_count,
                step: min_step,
                cyclic: true,
                hour_24: self.hour_24,
            });
            if !self.hour_24 {
                specs.push(ColumnSpec {
                    kind: ReelKind::DayPeriod,
                    width: 48.0,
                    min: 0,
                    count: 2,
                    step: 1,
                    cyclic: false,
                    hour_24: false,
                });
            }
        }

        let motions: Rc<RefCell<Vec<ColumnMotion>>> = Rc::new(RefCell::new(
            specs
                .iter()
                .map(|sp| ColumnMotion::settled(sp.index_for(initial_val)))
                .collect(),
        ));
        let last_seen_val = Rc::new(RefCell::new(initial_val));
        let frame_sigs: Vec<Signal<ColumnFrame>> = specs
            .iter()
            .enumerate()
            .map(|(i, sp)| {
                let m = motions.borrow()[i];
                cx.signal(compute_column_frame(*sp, m.pos, row_h, &labels))
            })
            .collect();
        let active_sig = cx.signal(false);
        let clock = Rc::new(RefCell::new(FrameClock::default()));

        let dynamic_specs = Rc::new(RefCell::new(specs.clone()));
        let needs_tick = cx
            .derived({
                let last_seen_val = Rc::clone(&last_seen_val);
                let dynamic_specs = Rc::clone(&dynamic_specs);
                let motions = Rc::clone(&motions);
                move |r| {
                    let cur = *r.read(value_sig)?;
                    if cur != *last_seen_val.borrow() {
                        let mut m = motions.borrow_mut();
                        let mut sp = dynamic_specs.borrow_mut();
                        for (idx, spec) in sp.iter_mut().enumerate() {
                            if spec.kind == ReelKind::Day {
                                spec.count =
                                    i32::from(DateReelValue::days_in_month(cur.year, cur.month));
                            }
                            let goal = spec.index_for(cur);
                            let cur_idx = m[idx].target;
                            if goal != cur_idx {
                                m[idx].target = goal;
                                m[idx].gliding = false;
                                m[idx].external_pace = true;
                                m[idx].wait = idx as f32 * 0.05;
                                m[idx].spring.value = m[idx].pos;
                                m[idx].moving = true;
                            }
                        }
                        *last_seen_val.borrow_mut() = cur;
                    }
                    Ok(*r.read(active_sig)? || motions.borrow().iter().any(|m| m.moving))
                }
            })
            .expect("date reel needs tick");

        let commit_col = {
            let on_change = on_change.clone();
            let last_seen_val = Rc::clone(&last_seen_val);
            let dynamic_specs = Rc::clone(&dynamic_specs);
            let motions = Rc::clone(&motions);
            Rc::new(
                move |col_idx: usize, idx: i32, cx: &mut Context<'_>| -> Result<()> {
                    let cur = *cx.read(value_sig)?;
                    let mut sp_vec = dynamic_specs.borrow_mut();
                    let spec = sp_vec[col_idx];
                    let clamped_idx = if spec.cyclic {
                        idx.rem_euclid(spec.count.max(1))
                    } else {
                        idx.clamp(0, (spec.count - 1).max(0))
                    };
                    let next = spec.apply_index(cur, clamped_idx);
                    for s in sp_vec.iter_mut() {
                        if s.kind == ReelKind::Day {
                            s.count =
                                i32::from(DateReelValue::days_in_month(next.year, next.month));
                        }
                    }
                    drop(sp_vec);
                    *last_seen_val.borrow_mut() = next;
                    if let Some(day_pos) = dynamic_specs
                        .borrow()
                        .iter()
                        .position(|s| s.kind == ReelKind::Day)
                    {
                        let day_spec = dynamic_specs.borrow()[day_pos];
                        let day_idx = day_spec.index_for(next);
                        if day_idx != motions.borrow()[day_pos].target {
                            let mut m = motions.borrow_mut();
                            m[day_pos].target = day_idx;
                            m[day_pos].gliding = false;
                            m[day_pos].spring.value = m[day_pos].pos;
                            m[day_pos].moving = true;
                        }
                    }
                    if next != cur {
                        cx.set(value_sig, next)?;
                        if let Some(cb) = &on_change {
                            cb(next, cx)?;
                        }
                    }
                    Ok(())
                },
            )
        };

        let mut row = div()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .px(px(10.0))
            .h(px(viewport_h))
            .overflow(Overflow::Hidden)
            .role(Role::Group)
            .opacity(Property::from_signal(is_disabled, |&d| {
                if d { 0.45 } else { 1.0 }
            }))
            .bind_base_style(resolved, true, |(st, _), s| {
                s.rounded(st.radius)
                    .bg(Background::Fixed(st.bg.clone()))
                    .border(st.border_width)
                    .border_style(BorderStyle::Solid)
                    .border_color(st.border_color)
                    .shadow(Rc::clone(&st.shadows))
            })
            .on_frame_when(needs_tick, {
                let motions = Rc::clone(&motions);
                let dynamic_specs = Rc::clone(&dynamic_specs);
                let frame_sigs = frame_sigs.clone();
                let clock = Rc::clone(&clock);
                let labels = Rc::clone(&labels);
                move |now, cx| {
                    let reduced = cx.read(resolved)?.1;
                    let dt = clock.borrow_mut().dt(now);
                    let specs_snap = dynamic_specs.borrow().clone();
                    let mut m_vec = motions.borrow_mut();
                    let mut any_moving = false;
                    let mut frames = Vec::with_capacity(specs_snap.len());

                    for (i, m) in m_vec.iter_mut().enumerate() {
                        let spec = specs_snap[i];
                        if m.dragging {
                            any_moving = true;
                        } else if reduced {
                            m.pos = m.target as f32;
                            m.spring.snap(m.pos);
                            m.gliding = false;
                            m.moving = false;
                        } else if m.wait > 0.0 {
                            m.wait = (m.wait - dt).max(0.0);
                            any_moving = true;
                        } else if m.gliding {
                            m.pos += m.glide_vel * dt;
                            m.glide_vel *= (-FRICTION * dt).exp();
                            if !spec.cyclic {
                                let max_i = (spec.count - 1).max(0) as f32;
                                if m.pos < -0.25 || m.pos > max_i + 0.25 {
                                    m.gliding = false;
                                    m.glide_vel = 0.0;
                                    m.spring.value = m.pos;
                                    m.spring.velocity = 0.0;
                                    m.target = m.pos.round().clamp(0.0, max_i) as i32;
                                }
                            }
                            if m.glide_vel.abs() < 0.8 {
                                m.gliding = false;
                                let raw_t = m.pos.round() as i32;
                                m.target = if spec.cyclic {
                                    raw_t
                                } else {
                                    raw_t.clamp(0, (spec.count - 1).max(0))
                                };
                                m.spring.value = m.pos;
                                m.spring.velocity = m.glide_vel;
                            }
                            m.moving = true;
                            any_moving = true;
                        } else if m.moving {
                            let (omega, zeta) = if m.external_pace {
                                SPRING_EXTERNAL
                            } else {
                                SPRING_SETTLE
                            };
                            let still = m.spring.step(m.target as f32, omega, zeta, dt);
                            m.pos = m.spring.value;
                            m.moving = still;
                            if !still {
                                if spec.cyclic && spec.count > 0 {
                                    let wrapped = m.target.rem_euclid(spec.count);
                                    m.target = wrapped;
                                    m.pos = wrapped as f32;
                                    m.spring.snap(m.pos);
                                }
                            } else {
                                any_moving = true;
                            }
                        }
                        frames.push(compute_column_frame(spec, m.pos, row_h, &labels));
                    }

                    if !any_moving {
                        clock.borrow_mut().reset();
                    }
                    drop(m_vec);
                    for (i, frame) in frames.into_iter().enumerate() {
                        cx.set(frame_sigs[i], frame)?;
                    }
                    cx.set(active_sig, any_moving)
                }
            })
            // Full-frame optical housing backdrop drawn before padding/content inset.
            .child(
                div()
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        if let Some(bd) = &paint_cx.read(resolved)?.0.backdrop {
                            bd.paint(paint_cx)?;
                        }
                        Ok(())
                    }),
            )
            // Unified horizontal selection band spanning every wheel column.
            .child(
                div()
                    .absolute()
                    .left(px(6.0))
                    .right(px(6.0))
                    .top(px((viewport_h - row_h) * 0.5))
                    .h(px(row_h))
                    .pointer_events(PointerEvents::None)
                    .bind_base_style(resolved, true, |(st, _), s| {
                        s.rounded(st.band_radius)
                            .bg(Background::Fixed(st.band_bg.clone()))
                            .border(if st.band_border_color.alpha > 0 {
                                px(1.0)
                            } else {
                                px(0.0)
                            })
                            .border_style(BorderStyle::Solid)
                            .border_color(st.band_border_color)
                    })
                    .paint(move |paint_cx| {
                        if let Some(bd) = &paint_cx.read(resolved)?.0.band_backdrop {
                            bd.paint(paint_cx)?;
                        }
                        Ok(())
                    }),
            );

        for (col_idx, spec) in specs.into_iter().enumerate() {
            let f_sig = frame_sigs[col_idx];
            let col_focused = cx.signal(false);

            let step_col_by = {
                let commit_col = Rc::clone(&commit_col);
                let motions = Rc::clone(&motions);
                let dynamic_specs = Rc::clone(&dynamic_specs);
                Rc::new(move |delta: i32, cx: &mut Context<'_>| -> Result<()> {
                    if *cx.read(is_disabled)? {
                        return Ok(());
                    }
                    let cur_spec = dynamic_specs.borrow()[col_idx];
                    let target = {
                        let mut m = motions.borrow_mut();
                        let col = &mut m[col_idx];
                        let next_t = col.target + delta;
                        col.target = if cur_spec.cyclic {
                            next_t
                        } else {
                            next_t.clamp(0, (cur_spec.count - 1).max(0))
                        };
                        col.gliding = false;
                        col.external_pace = false;
                        col.wait = 0.0;
                        col.spring.value = col.pos;
                        col.moving = true;
                        col.target
                    };
                    cx.set(active_sig, true)?;
                    commit_col(col_idx, target, cx)
                })
            };

            let focus_visual = cx
                .derived(move |r| {
                    let foc = *r.read(col_focused)?;
                    let ring = r.read(resolved)?.0.focus_ring;
                    Ok((foc, ring))
                })
                .expect("date reel col focus");

            let mut col_div = div()
                .relative()
                .w(px(spec.width))
                .h(px(viewport_h))
                .overflow(Overflow::Hidden)
                .role(Role::SpinButton)
                .label(spec.a11y_label(&labels).clone())
                .disabled(disabled_prop.clone())
                .tab_stop(disabled_prop.clone().map(|d| !d))
                .cursor(Property::from_signal(is_disabled, |&d| {
                    if d { Cursor::NotAllowed } else { Cursor::Grab }
                }))
                .bind_base_style(focus_visual, true, |&(f, ring), s| {
                    if f {
                        s.rounded(px(10.0))
                            .outline_style(ring.style)
                            .outline_width(ring.width)
                            .outline_offset(ring.offset)
                            .outline_color(ring.color)
                    } else {
                        s
                    }
                })
                .on_focus_visible(move |vis, cx| cx.set(col_focused, vis))
                .on_blur(move |cx| cx.set(col_focused, false))
                .on_pointer_down({
                    let motions = Rc::clone(&motions);
                    move |event, cx| {
                        if !event.is_primary_action() || *cx.read(is_disabled)? {
                            return Ok(());
                        }
                        let mut m = motions.borrow_mut();
                        let col = &mut m[col_idx];
                        col.dragging = true;
                        col.gliding = false;
                        col.moving = true;
                        col.wait = 0.0;
                        col.pointer_id = Some(event.pointer_id());
                        col.down_y = event.sample.position.y.get();
                        col.pos0 = col.pos;
                        col.moved_px = 0.0;
                        col.last_y = col.down_y;
                        col.last_t = Some(Instant::now());
                        col.vel_rows_s = 0.0;
                        drop(m);
                        cx.set(active_sig, true)?;
                        cx.capture_pointer();
                        Ok(())
                    }
                })
                .on_pointer_move({
                    let motions = Rc::clone(&motions);
                    let dynamic_specs = Rc::clone(&dynamic_specs);
                    let labels = Rc::clone(&labels);
                    move |event, cx| {
                        let cur_spec = dynamic_specs.borrow()[col_idx];
                        let cur_pos = {
                            let mut m = motions.borrow_mut();
                            let col = &mut m[col_idx];
                            if !col.dragging || col.pointer_id != Some(event.pointer_id()) {
                                None
                            } else {
                                let y = event.sample.position.y.get();
                                let now = Instant::now();
                                col.moved_px = col.moved_px.max((y - col.down_y).abs());
                                if let Some(prev_t) = col.last_t {
                                    let dt_s = now.saturating_duration_since(prev_t).as_secs_f32();
                                    if dt_s > 0.001 {
                                        let inst = ((col.last_y - y) / DRAG_PX_PER_ROW) / dt_s;
                                        col.vel_rows_s =
                                            (col.vel_rows_s * 0.4 + inst * 0.6).clamp(-18.0, 18.0);
                                    }
                                }
                                col.last_y = y;
                                col.last_t = Some(now);
                                let raw = col.pos0 + (col.down_y - y) / DRAG_PX_PER_ROW;
                                col.pos = if cur_spec.cyclic {
                                    raw
                                } else if raw < 0.0 {
                                    rubber_band(raw, STRETCH_LIMIT, STRETCH_RESIST)
                                } else if raw > (cur_spec.count - 1) as f32 {
                                    let max_i = (cur_spec.count - 1) as f32;
                                    max_i + rubber_band(raw - max_i, STRETCH_LIMIT, STRETCH_RESIST)
                                } else {
                                    raw
                                };
                                Some(col.pos)
                            }
                        };
                        if let Some(pos) = cur_pos {
                            cx.set(f_sig, compute_column_frame(cur_spec, pos, row_h, &labels))?;
                            cx.set(active_sig, true)?;
                        }
                        Ok(())
                    }
                })
                .on_pointer_up({
                    let motions = Rc::clone(&motions);
                    let dynamic_specs = Rc::clone(&dynamic_specs);
                    let commit_col = Rc::clone(&commit_col);
                    move |event, cx| {
                        if !event.is_primary_action() {
                            return Ok(());
                        }
                        let cur_spec = dynamic_specs.borrow()[col_idx];
                        let tap_y = event.local_position().y.get();
                        let outcome = {
                            let mut m = motions.borrow_mut();
                            let col = &mut m[col_idx];
                            if !col.dragging || col.pointer_id != Some(event.pointer_id()) {
                                return Ok(());
                            }
                            col.dragging = false;
                            col.pointer_id = None;
                            if col.moved_px < 5.0 {
                                let delta = ((tap_y - viewport_h * 0.5) / row_h).round() as i32;
                                if delta != 0 {
                                    let next_t = col.target + delta;
                                    col.target = if cur_spec.cyclic {
                                        next_t
                                    } else {
                                        next_t.clamp(0, (cur_spec.count - 1).max(0))
                                    };
                                    col.spring.value = col.pos;
                                    col.moving = true;
                                }
                                Some(col.target)
                            } else if col.vel_rows_s.abs() > 1.2 {
                                col.gliding = true;
                                col.glide_vel = col.vel_rows_s;
                                col.moving = true;
                                let projected = (col.pos + col.glide_vel / FRICTION).round() as i32;
                                let target = if cur_spec.cyclic {
                                    projected
                                } else {
                                    projected.clamp(0, (cur_spec.count - 1).max(0))
                                };
                                Some(target)
                            } else {
                                let raw_t = col.pos.round() as i32;
                                col.target = if cur_spec.cyclic {
                                    raw_t
                                } else {
                                    raw_t.clamp(0, (cur_spec.count - 1).max(0))
                                };
                                col.spring.value = col.pos;
                                col.moving = true;
                                Some(col.target)
                            }
                        };
                        if let Some(target) = outcome {
                            cx.set(active_sig, true)?;
                            commit_col(col_idx, target, cx)?;
                        }
                        Ok(())
                    }
                })
                .on_pointer_cancel({
                    let motions = Rc::clone(&motions);
                    move |pointer_id, cx| {
                        let mut m = motions.borrow_mut();
                        let col = &mut m[col_idx];
                        if col.pointer_id == Some(pointer_id) {
                            col.dragging = false;
                            col.pointer_id = None;
                            col.moving = true;
                            drop(m);
                            cx.set(active_sig, true)?;
                        }
                        Ok(())
                    }
                })
                .on_scroll({
                    let step_col_by = Rc::clone(&step_col_by);
                    move |event, cx| {
                        let dy = event.delta.y.get();
                        if dy.abs() < 1.0 {
                            cx.propagate();
                            return Ok(());
                        }
                        let steps = if dy.abs() >= WHEEL_PX_PER_ROW {
                            (dy / WHEEL_PX_PER_ROW).round() as i32
                        } else if dy > 0.0 {
                            1
                        } else {
                            -1
                        };
                        step_col_by(-steps, cx)
                    }
                })
                .on_key_down({
                    let step_col_by = Rc::clone(&step_col_by);
                    move |event, cx| {
                        match event.key {
                            Key::ArrowUp => {
                                step_col_by(-1, cx)?;
                                cx.prevent_default();
                            }
                            Key::ArrowDown => {
                                step_col_by(1, cx)?;
                                cx.prevent_default();
                            }
                            Key::PageUp => {
                                step_col_by(-5, cx)?;
                                cx.prevent_default();
                            }
                            Key::PageDown => {
                                step_col_by(5, cx)?;
                                cx.prevent_default();
                            }
                            _ => {}
                        }
                        Ok(())
                    }
                });

            for slot_i in 0..VISIBLE_SLOT_DELTA.len() {
                let label_prop =
                    Property::from_signal(f_sig, move |cf| cf.rows[slot_i].label.clone());
                let slot_el = div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .top(px((viewport_h - row_h) * 0.5))
                    .h(px(row_h))
                    .flex()
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None)
                    .opacity(Property::from_signal(f_sig, move |cf| {
                        cf.rows[slot_i].opacity
                    }))
                    .transform(Property::from_signal(f_sig, move |cf| {
                        let rr = &cf.rows[slot_i];
                        if rr.opacity <= 0.005 {
                            Rc::from([])
                        } else {
                            Rc::from([
                                Transform::Translate(px(0.0).into(), px(rr.y_offset).into()),
                                Transform::Scale(rr.scale, rr.scale),
                            ])
                        }
                    }))
                    .child(
                        text(label_prop).whitespace_nowrap().bind_base_style(
                            cx.derived(move |r| {
                                let in_band = r.read(f_sig)?.rows[slot_i].in_band;
                                let st = &r.read(resolved)?.0;
                                let color = if in_band {
                                    st.text_color
                                } else {
                                    color_with_alpha(st.muted_text_color, 0.85)
                                };
                                Ok((st.font_size, st.font_weight, color))
                            })
                            .expect("date reel row typography"),
                            true,
                            |&(size, weight, color), s| {
                                s.text_size(size).font_weight(weight).text_color(color)
                            },
                        ),
                    );
                col_div = col_div.child(slot_el);
            }

            row = row.child(col_div);
        }

        row.style().refine(&self.user_style);
        row
    }
}
