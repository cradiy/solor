//! Staggered cylindrical drum numeric counter widget.
use std::{cell::RefCell, f32::consts::PI, rc::Rc};

use solor::{
    Context, IntoElement, Pixels, Render, Rgba, SharedString, StyleRefinement, Styled, div, px,
    style::{Overflow, PointerEvents, Property, Transform},
    text,
};

use super::shared::{FrameClock, cubic_bezier_1d, smoothstep};
use crate::appearance::{CounterSpec, CounterStyle, WidgetThemeRuntime, resolve_widget_theme};

const STEP_DUR_S: f32 = 0.130;
const STAGGER_S: f32 = 0.090;
const SIDE_SCALE: f32 = 0.70;
const SIDE_OFFSET_EM: f32 = 0.52;
const SIDE_OPACITY: f32 = 0.17;
const CENTER_SCALE: f32 = 0.90;
const ANTIC_DUR_S: f32 = 0.100;
const ANTIC_SCALE: f32 = 0.94;
const ANTIC_LIFT_EM: f32 = 0.125;
const LAND_DUR_S: f32 = 0.740;
const LAND_PEAK: f32 = 1.03;

const STEP_RAD: f32 = (50.0 * PI) / 180.0;
const ENTER_S: f32 = 0.120;
const FADE_END: f32 = 1.8;
const LAND_AT: f32 = 0.6;
const ARRIVE_AT: f32 = 0.29;
const MAX_COLUMNS: usize = 10;

#[inline]
fn damped_wave(s: f32) -> f32 {
    if s >= 1.0 {
        0.0
    } else {
        (-3.0 * s).exp() * (3.0 * PI * s).cos() * (1.0 - s)
    }
}

fn wave_trough() -> f32 {
    let mut low = 0.0_f32;
    for i in 1..400 {
        low = low.min(damped_wave(i as f32 / 400.0));
    }
    (-low).max(1e-4)
}

#[derive(Clone)]
enum CounterSource {
    Int(Property<i64>),
    Float {
        prop: Property<f64>,
        decimals: usize,
    },
}

impl CounterSource {
    fn read_value(&self, r: &solor::ReadContext<'_>) -> anyhow::Result<(f64, String)> {
        match self {
            Self::Int(p) => {
                let v = r.read_prop(p)?;
                Ok((v as f64, v.to_string()))
            }
            Self::Float { prop, decimals } => {
                let v = r.read_prop(prop)?;
                let formatted = if *decimals == 0 {
                    format!("{:.0}", v.round())
                } else {
                    format!("{v:.decimals$}")
                };
                Ok((v, formatted))
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct DigitDrum {
    digit: u8,
    pos: f32,
    from: f32,
    total: f32,
    dir: f32,
    elapsed: f32,
    start_delay: f32,
    carried: bool,
    land_at: Option<f32>,
    land_from_scale: f32,
    land_from_back: f32,
    done: bool,
}

impl DigitDrum {
    fn settled(digit: u8) -> Self {
        Self {
            digit,
            pos: f32::from(digit),
            from: f32::from(digit),
            total: 0.0,
            dir: 1.0,
            elapsed: 0.0,
            start_delay: 0.0,
            carried: false,
            land_at: None,
            land_from_scale: 1.0,
            land_from_back: 1.0,
            done: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GlyphLook {
    digit: u8,
    y_offset: f32,
    scale: f32,
    opacity: f32,
}

impl Default for GlyphLook {
    fn default() -> Self {
        Self {
            digit: 0,
            y_offset: 0.0,
            scale: 1.0,
            opacity: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SlotView {
    visible: bool,
    is_digit: bool,
    static_ch: char,
    glyphs: [GlyphLook; 3],
}

impl Default for SlotView {
    fn default() -> Self {
        Self {
            visible: false,
            is_digit: false,
            static_ch: ' ',
            glyphs: [GlyphLook::default(); 3],
        }
    }
}

struct CounterSimState {
    last_raw: String,
    last_num: f64,
    last_prefix: SharedString,
    last_suffix: SharedString,
    cols: Vec<DigitDrum>,
    trough: f32,
    clock: FrameClock,
}

#[derive(Clone, Copy)]
struct CounterFormat<'a> {
    prefix: &'a str,
    suffix: &'a str,
    grouping: bool,
    grouping_sep: char,
    decimal_sep: char,
}

impl CounterSimState {
    fn new(raw: String, num: f64, prefix: SharedString, suffix: SharedString) -> Self {
        let cols = raw
            .chars()
            .filter_map(|c| c.to_digit(10).map(|d| DigitDrum::settled(d as u8)))
            .collect();
        Self {
            last_raw: raw,
            last_num: num,
            last_prefix: prefix,
            last_suffix: suffix,
            cols,
            trough: wave_trough(),
            clock: FrameClock::default(),
        }
    }

    fn sync_target(
        &mut self,
        next_raw: String,
        next_num: f64,
        follow: bool,
        reduced: bool,
    ) -> bool {
        if next_raw == self.last_raw {
            return false;
        }
        let dir = if follow && next_num < self.last_num {
            -1.0_f32
        } else {
            1.0_f32
        };
        self.last_num = next_num;
        self.last_raw = next_raw.clone();

        let next_digits: Vec<u8> = next_raw
            .chars()
            .filter_map(|c| c.to_digit(10).map(|d| d as u8))
            .collect();
        let old_len = self.cols.len();
        let new_len = next_digits.len();

        let mut next_cols = Vec::with_capacity(new_len);
        let mut changed_order = 0_usize;
        // Align drums from least-significant digit so integer length changes preserve lower columns.
        for (idx, &target_digit) in next_digits.iter().enumerate() {
            let from_right = new_len - 1 - idx;
            let prev = if from_right < old_len {
                Some(self.cols[old_len - 1 - from_right])
            } else {
                None
            };
            if reduced {
                next_cols.push(DigitDrum::settled(target_digit));
                continue;
            }
            if let Some(prev_col) = prev {
                if prev_col.digit == target_digit {
                    next_cols.push(prev_col);
                } else {
                    let cur_digit = (prev_col.pos.round().rem_euclid(10.0)) as i32;
                    let raw_delta = (i32::from(target_digit) - cur_digit) * (dir as i32);
                    let steps = raw_delta.rem_euclid(10);
                    let steps = if steps == 0 { 10 } else { steps } as f32;
                    let carried = !prev_col.done;
                    let delay = if carried {
                        0.0
                    } else {
                        let d = changed_order as f32 * STAGGER_S;
                        changed_order += 1;
                        d
                    };
                    next_cols.push(DigitDrum {
                        digit: target_digit,
                        pos: prev_col.pos,
                        from: prev_col.pos,
                        total: steps,
                        dir,
                        elapsed: 0.0,
                        start_delay: delay,
                        carried,
                        land_at: None,
                        land_from_scale: 1.0,
                        land_from_back: 1.0,
                        done: false,
                    });
                }
            } else {
                let delay = changed_order as f32 * STAGGER_S;
                changed_order += 1;
                next_cols.push(DigitDrum {
                    digit: target_digit,
                    pos: f32::from(target_digit) - dir * 1.0,
                    from: f32::from(target_digit) - dir * 1.0,
                    total: 1.0,
                    dir,
                    elapsed: 0.0,
                    start_delay: delay,
                    carried: false,
                    land_at: None,
                    land_from_scale: 1.0,
                    land_from_back: 1.0,
                    done: false,
                });
            }
        }
        self.cols = next_cols;
        self.cols.iter().any(|c| !c.done)
    }

    fn step_and_snapshot(
        &mut self,
        dt: f32,
        font_px: f32,
        format: CounterFormat<'_>,
    ) -> ([SlotView; MAX_COLUMNS], bool) {
        let offset = SIDE_OFFSET_EM * font_px;
        let antic_lift = ANTIC_LIFT_EM * font_px;
        let drum_radius = offset / STEP_RAD.sin();
        let mut any_moving = false;

        for col in &mut self.cols {
            if col.done {
                continue;
            }
            col.elapsed += dt;
            if col.elapsed <= col.start_delay {
                any_moving = true;
                continue;
            }
            let local = col.elapsed - col.start_delay;
            let dur = (col.total * STEP_DUR_S).max(0.02);
            let share = (local / dur).clamp(0.0, 1.0);
            let progress = if col.carried {
                share
            } else {
                cubic_bezier_1d(0.35, -0.02, 0.43, 1.0, share)
            };
            let left = col.total * (1.0 - progress);
            col.pos = col.from + col.dir * (col.total - left);

            if col.land_at.is_none() && left < LAND_AT {
                col.land_at = Some(col.elapsed);
                let enter = if col.carried {
                    1.0
                } else {
                    (local / ENTER_S).clamp(0.0, 1.0)
                };
                let middle = 1.0 + (CENTER_SCALE - 1.0) * enter;
                let (sc, bk) = look_metrics(left, middle);
                col.land_from_scale = sc;
                col.land_from_back = bk;
            }

            if let Some(land_at) = col.land_at {
                let since = col.elapsed - land_at;
                if since >= ANTIC_DUR_S + LAND_DUR_S {
                    col.pos = f32::from(col.digit);
                    col.done = true;
                    continue;
                }
            }
            any_moving = true;
        }

        let display_str = format_with_separators(
            &self.last_raw,
            format.grouping,
            format.grouping_sep,
            format.decimal_sep,
        );
        let full = format!("{}{}{}", format.prefix, display_str, format.suffix);
        let mut slots = [SlotView::default(); MAX_COLUMNS];
        let mut col_idx = 0_usize;
        for (slot_i, ch) in full.chars().take(MAX_COLUMNS).enumerate() {
            if let Some(d) = ch.to_digit(10) {
                let col = self
                    .cols
                    .get(col_idx)
                    .copied()
                    .unwrap_or_else(|| DigitDrum::settled(d as u8));
                col_idx += 1;
                let glyphs = compute_col_glyphs(&col, offset, antic_lift, drum_radius, self.trough);
                slots[slot_i] = SlotView {
                    visible: true,
                    is_digit: true,
                    static_ch: ch,
                    glyphs,
                };
            } else {
                slots[slot_i] = SlotView {
                    visible: true,
                    is_digit: false,
                    static_ch: ch,
                    glyphs: [GlyphLook::default(); 3],
                };
            }
        }
        (slots, any_moving)
    }
}

fn look_metrics(dist: f32, middle: f32) -> (f32, f32) {
    let angle = (dist * STEP_RAD).min(PI * 0.5);
    let face = ((angle.cos() - STEP_RAD.cos()) / (1.0 - STEP_RAD.cos())).clamp(0.0, 1.0);
    let scale = SIDE_SCALE + (middle - SIDE_SCALE) * face;
    let back = if dist <= 1.0 {
        1.0 + (SIDE_OPACITY - 1.0) * dist
    } else {
        SIDE_OPACITY * (1.0 - (dist - 1.0) / (FADE_END - 1.0)).max(0.0)
    };
    (scale, back)
}

fn compute_col_glyphs(
    col: &DigitDrum,
    _offset: f32,
    antic_lift: f32,
    drum_radius: f32,
    trough: f32,
) -> [GlyphLook; 3] {
    if col.done {
        return [
            GlyphLook {
                digit: col.digit,
                y_offset: 0.0,
                scale: 1.0,
                opacity: 1.0,
            },
            GlyphLook::default(),
            GlyphLook::default(),
        ];
    }

    let local = (col.elapsed - col.start_delay).max(0.0);
    let enter = if col.carried {
        1.0
    } else {
        (local / ENTER_S).clamp(0.0, 1.0)
    };
    let middle = 1.0 + (CENTER_SCALE - 1.0) * enter;
    let spread = enter;

    let land = col.land_at.map(|land_at| {
        let since = (col.elapsed - land_at).max(0.0);
        let arrive = 1.0 - smoothstep(0.0, ANTIC_DUR_S + LAND_DUR_S * ARRIVE_AT, since);
        // Neighbor digits clear quickly once the target digit lands instead of lingering across the bounce.
        let side_fade = 1.0 - smoothstep(0.0, 0.14, since);
        if since < ANTIC_DUR_S {
            let a = smoothstep(0.0, ANTIC_DUR_S, since);
            (
                col.land_from_scale + (ANTIC_SCALE - col.land_from_scale) * a,
                -antic_lift * a,
                col.land_from_back + (1.0 - col.land_from_back) * a,
                arrive,
                side_fade,
            )
        } else {
            let sp = since - ANTIC_DUR_S;
            let sn = (sp / LAND_DUR_S).clamp(0.0, 1.0);
            let w = damped_wave(sn);
            let scale = if sn < 1.0 / 6.0 {
                1.0 + (ANTIC_SCALE - 1.0) * w
            } else {
                1.0 - ((LAND_PEAK - 1.0) * w) / trough
            };
            (scale, -antic_lift * w, 1.0, arrive, side_fade)
        }
    });

    let center_i = col.pos.round() as i32;
    let mut out = [GlyphLook::default(); 3];
    for (slot, delta) in [-1_i32, 0, 1].into_iter().enumerate() {
        let d_i = (center_i + delta).rem_euclid(10);
        let digit = d_i as u8;
        let mut p = ((f32::from(digit) - col.pos) % 10.0 + 10.0) % 10.0;
        if p > 5.0 {
            p -= 10.0;
        }
        let dist = p.abs();
        if dist >= FADE_END {
            continue;
        }
        let (mut scale, back) = look_metrics(dist, middle);
        let mut y = (if p < 0.0 { 1.0 } else { -1.0 })
            * drum_radius
            * (dist * STEP_RAD).min(PI * 0.5).sin();
        let away = ((dist - 0.3) / 0.5).clamp(0.0, 1.0);
        let mut opacity = back * (1.0 - (1.0 - spread) * away);
        if let Some((l_scale, l_lift, l_op, l_arrive, l_side_fade)) = land {
            if digit == col.digit {
                y = y * l_arrive + l_lift;
                scale = l_scale;
                opacity = l_op;
            } else {
                opacity *= l_side_fade;
            }
        }
        if opacity <= 0.005 {
            opacity = 0.0;
        }
        out[slot] = GlyphLook {
            digit,
            y_offset: y,
            scale,
            opacity: opacity.clamp(0.0, 1.0),
        };
    }
    out
}

fn format_with_separators(
    raw: &str,
    grouping: bool,
    grouping_sep: char,
    decimal_sep: char,
) -> String {
    let (sign, rest) = if let Some(stripped) = raw.strip_prefix('-') {
        ("-", stripped)
    } else {
        ("", raw)
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let mut out = String::from(sign);
    if grouping {
        let len = int_part.len();
        for (i, ch) in int_part.chars().enumerate() {
            if i > 0 && (len - i).is_multiple_of(3) {
                out.push(grouping_sep);
            }
            out.push(ch);
        }
    } else {
        out.push_str(int_part);
    }
    if let Some(frac) = frac_part {
        out.push(decimal_sep);
        out.push_str(frac);
    }
    out
}

/// Animated rolling numeric counter displaying staggered per-digit wheel drums.
///
/// Styled via [`crate::WidgetTheme::counter_style`].
pub struct Counter {
    source: CounterSource,
    prefix: Property<SharedString>,
    suffix: Property<SharedString>,
    grouping: bool,
    grouping_separator: char,
    decimal_separator: char,
    follow: bool,
    variant: Option<SharedString>,
    font_size: Option<Pixels>,
    font_weight: Option<u16>,
    text_color: Option<Rgba>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
}

impl Counter {
    /// Creates a rolling integer counter bound to `value` (static or reactive `Property`).
    pub fn new(value: impl Into<Property<i64>>) -> Self {
        Self {
            source: CounterSource::Int(value.into()),
            prefix: Property::from(SharedString::default()),
            suffix: Property::from(SharedString::default()),
            grouping: false,
            grouping_separator: ',',
            decimal_separator: '.',
            follow: true,
            variant: None,
            font_size: None,
            font_weight: None,
            text_color: None,
            theme: None,
            user_style: StyleRefinement::default(),
        }
    }

    /// Creates a rolling floating-point counter bound to `value` with `decimals` fractional places.
    pub fn from_f64(value: impl Into<Property<f64>>, decimals: usize) -> Self {
        Self {
            source: CounterSource::Float {
                prop: value.into(),
                decimals,
            },
            prefix: Property::from(SharedString::default()),
            suffix: Property::from(SharedString::default()),
            grouping: false,
            grouping_separator: ',',
            decimal_separator: '.',
            follow: true,
            variant: None,
            font_size: None,
            font_weight: None,
            text_color: None,
            theme: None,
            user_style: StyleRefinement::default(),
        }
    }

    /// Prepends a static or reactive prefix such as `"$"` before the formatted digits.
    pub fn prefix(mut self, prefix: impl Into<Property<SharedString>>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Appends a static or reactive suffix such as `"%"` after the formatted digits.
    pub fn suffix(mut self, suffix: impl Into<Property<SharedString>>) -> Self {
        self.suffix = suffix.into();
        self
    }

    /// Enables thousands grouping (`','` by default, configurable via [`Self::grouping_separator`]).
    pub fn grouping(mut self, enabled: bool) -> Self {
        self.grouping = enabled;
        self
    }

    /// Sets the thousands grouping separator character (`','` by default).
    pub fn grouping_separator(mut self, sep: char) -> Self {
        self.grouping_separator = sep;
        self
    }

    /// Sets the decimal point character (`'.'` by default).
    pub fn decimal_separator(mut self, sep: char) -> Self {
        self.decimal_separator = sep;
        self
    }

    /// Controls whether decreasing values reverse roll direction (`true` by default).
    pub fn follow(mut self, follow: bool) -> Self {
        self.follow = follow;
        self
    }

    /// Sets the named visual variant passed to [`crate::WidgetTheme::counter_style`].
    pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the counter font size (defaults to active theme `CounterStyle.font_size`).
    pub fn font_size(mut self, size: Pixels) -> Self {
        self.font_size = Some(size);
        self
    }

    /// Overrides the counter font weight (defaults to active theme `CounterStyle.font_weight`).
    pub fn font_weight(mut self, weight: u16) -> Self {
        self.font_weight = Some(weight);
        self
    }

    /// Overrides the text ink color (defaults to active theme `CounterStyle.text_color`).
    pub fn text_color(mut self, color: Rgba) -> Self {
        self.text_color = Some(color);
        self
    }

    /// Binds an explicit [`WidgetThemeRuntime`] instead of reading context.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }
}

impl Styled for Counter {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Counter {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let source = self.source;
        let prefix = self.prefix;
        let suffix = self.suffix;
        let grouping = self.grouping;
        let grouping_sep = self.grouping_separator;
        let decimal_sep = self.decimal_separator;
        let follow = self.follow;
        let variant = self.variant;
        let explicit_fg = self.text_color;
        let explicit_font_size = self.font_size;
        let explicit_font_weight = self.font_weight;

        let theme_sig = runtime.map(|rt| rt.state_signal());
        let resolved = cx
            .derived({
                let variant = variant.clone();
                move |r| {
                    let spec = CounterSpec {
                        variant: variant.as_deref(),
                    };
                    if let Some(sig) = theme_sig {
                        let ts = r.read(sig)?;
                        Ok((ts.theme.counter_style(spec), ts.reduced_motion))
                    } else {
                        Ok((CounterStyle::unstyled(spec), false))
                    }
                }
            })
            .expect("counter theme style");

        let (initial_style, _) = *cx.read(resolved).expect("initial counter style");
        let font_px = explicit_font_size
            .unwrap_or(initial_style.font_size)
            .get()
            .max(1.0);
        let cell_h = (font_px * 1.25).round();
        let digit_w = (font_px * 0.62).ceil();
        let sep_w = (font_px * 0.38).ceil();
        let font_weight = explicit_font_weight.unwrap_or(initial_style.font_weight);

        let fg_sig = cx
            .derived(move |r| Ok(explicit_fg.unwrap_or(r.read(resolved)?.0.text_color)))
            .expect("counter fg");

        let value_sig = cx
            .derived(move |r| source.read_value(r))
            .expect("counter value signal");

        let (init_num, init_raw) = cx
            .read(value_sig)
            .cloned()
            .unwrap_or_else(|_| (0.0, String::from("0")));
        let init_prefix = prefix.read_in(cx).unwrap_or_default();
        let init_suffix = suffix.read_in(cx).unwrap_or_default();
        let mut sim_init =
            CounterSimState::new(init_raw, init_num, init_prefix.clone(), init_suffix.clone());
        let (init_slots, _) = sim_init.step_and_snapshot(
            0.0,
            font_px,
            CounterFormat {
                prefix: &init_prefix,
                suffix: &init_suffix,
                grouping,
                grouping_sep,
                decimal_sep,
            },
        );
        let sim = Rc::new(RefCell::new(sim_init));
        let slots_sig = cx.signal(init_slots);
        let rolling_sig = cx.signal(false);

        let needs_tick = cx
            .derived({
                let sim = Rc::clone(&sim);
                let prefix = prefix.clone();
                let suffix = suffix.clone();
                move |r| {
                    let (_, raw) = r.read(value_sig)?;
                    let cur_prefix = r.read_prop(&prefix)?;
                    let cur_suffix = r.read_prop(&suffix)?;
                    let s = sim.borrow();
                    Ok(*r.read(rolling_sig)?
                        || *raw != s.last_raw
                        || cur_prefix != s.last_prefix
                        || cur_suffix != s.last_suffix)
                }
            })
            .expect("counter needs tick");

        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(cell_h))
            .overflow(Overflow::Hidden)
            .on_frame_when(needs_tick, {
                let sim = Rc::clone(&sim);
                let prefix = prefix.clone();
                let suffix = suffix.clone();
                move |now, cx| {
                    let (next_num, next_raw) = cx.read(value_sig)?.clone();
                    let next_prefix = prefix.read_in(cx)?;
                    let next_suffix = suffix.read_in(cx)?;
                    let reduced = cx.read(resolved)?.1;
                    let mut s = sim.borrow_mut();
                    s.last_prefix = next_prefix.clone();
                    s.last_suffix = next_suffix.clone();
                    s.sync_target(next_raw, next_num, follow, reduced);
                    let dt = s.clock.dt(now);
                    let (next_slots, moving) = s.step_and_snapshot(
                        dt,
                        font_px,
                        CounterFormat {
                            prefix: &next_prefix,
                            suffix: &next_suffix,
                            grouping,
                            grouping_sep,
                            decimal_sep,
                        },
                    );
                    if !moving {
                        s.clock.reset();
                    }
                    drop(s);
                    cx.set(slots_sig, next_slots)?;
                    cx.set(rolling_sig, moving)
                }
            });

        for slot_i in 0..MAX_COLUMNS {
            let slot_vis = cx
                .derived(move |r| Ok(r.read(slots_sig)?[slot_i].visible))
                .expect("counter slot visible");
            let slot_is_digit = cx
                .derived(move |r| {
                    let sl = &r.read(slots_sig)?[slot_i];
                    Ok(sl.visible && sl.is_digit)
                })
                .expect("counter slot is_digit");
            let slot_is_static = cx
                .derived(move |r| {
                    let sl = &r.read(slots_sig)?[slot_i];
                    Ok(sl.visible && !sl.is_digit)
                })
                .expect("counter slot is_static");

            let static_text = Property::from_signal(slots_sig, move |slots| {
                let ch = slots[slot_i].static_ch;
                SharedString::from(ch.to_string())
            });

            let slot_box = div()
                .relative()
                .h(px(cell_h))
                .overflow(Overflow::Hidden)
                .pointer_events(PointerEvents::None)
                .bind_base_style(slots_sig, true, move |slots, s| {
                    let sl = &slots[slot_i];
                    if !sl.visible {
                        s.w(px(0.0))
                    } else if sl.is_digit {
                        s.w(px(digit_w))
                    } else {
                        s.w(px(sep_w))
                    }
                })
                .child_when(slot_is_static, move || {
                    div()
                        .w(px(sep_w))
                        .h(px(cell_h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            text(static_text.clone())
                                .text_size(px(font_px))
                                .font_weight(font_weight)
                                .bind_base_style(fg_sig, true, |&c, s| s.text_color(c)),
                        )
                })
                .child_when(slot_vis, move || {
                    let mut drum = div()
                        .absolute()
                        .inset(px(0.0))
                        .pointer_events(PointerEvents::None);
                    for g_i in 0..3 {
                        let g_text = Property::from_signal(slots_sig, move |slots| {
                            SharedString::from(slots[slot_i].glyphs[g_i].digit.to_string())
                        });
                        drum = drum.child_when(slot_is_digit, move || {
                            div()
                                .absolute()
                                .inset(px(0.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(Property::from_signal(slots_sig, move |slots| {
                                    slots[slot_i].glyphs[g_i].opacity
                                }))
                                .transform(Property::from_signal(slots_sig, move |slots| {
                                    let g = slots[slot_i].glyphs[g_i];
                                    if g.opacity <= 0.005 {
                                        Rc::from([])
                                    } else {
                                        Rc::from([
                                            Transform::Translate(
                                                px(0.0).into(),
                                                px(g.y_offset).into(),
                                            ),
                                            Transform::Scale(g.scale, g.scale),
                                        ])
                                    }
                                }))
                                .child(
                                    text(g_text.clone())
                                        .text_size(px(font_px))
                                        .font_weight(font_weight)
                                        .bind_base_style(fg_sig, true, |&c, s| s.text_color(c)),
                                )
                        });
                    }
                    drum
                });

            row = row.child(slot_box);
        }

        row.style().refine(&self.user_style);
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landing_clears_neighbor_digits_before_bounce_finishes() {
        let col = DigitDrum {
            digit: 8,
            pos: 7.98,
            from: 6.0,
            total: 2.0,
            dir: 1.0,
            elapsed: 0.45,
            start_delay: 0.0,
            carried: false,
            land_at: Some(0.25),
            land_from_scale: 0.9,
            land_from_back: 0.9,
            done: false,
        };
        let glyphs = compute_col_glyphs(&col, 10.0, 2.5, 13.0, wave_trough());
        let neighbor_ops: Vec<f32> = glyphs
            .iter()
            .filter(|g| g.digit != 8)
            .map(|g| g.opacity)
            .collect();
        assert!(
            neighbor_ops.iter().all(|&op| op == 0.0),
            "neighbor glyphs must fade out once landed: {glyphs:?}"
        );
        let target = glyphs.iter().find(|g| g.digit == 8).expect("target glyph");
        assert!(target.opacity > 0.99);
    }
}
