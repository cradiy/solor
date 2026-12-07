//! Pure numeric model, formatting, parsing, stepping, and key-binding definitions for [`super::NumberInput`].
use solor::keyboard::{Key, Modifier, NamedKey, Shortcut};

use crate::style::Part;

/// Sub-part selectors exposed by [`super::NumberInput`] through [`crate::style::WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumberInputPart {
    /// Editable numeric field container.
    Input,
    /// Placeholder text rendered when the field is empty.
    Placeholder,
    /// Focused text insertion caret.
    Caret,
    /// Text selection highlight fill.
    Selection,
    /// Optional leading label slot (scrubbable horizontally by default).
    Prefix,
    /// Optional trailing unit/suffix label slot.
    Suffix,
    /// Stepper button container column or side borders.
    Stepper,
    /// Individual increment/decrement button inside the stepper.
    StepperButton,
}

impl Part for NumberInputPart {
    fn name(&self) -> &str {
        match self {
            Self::Input => "input",
            Self::Placeholder => "placeholder",
            Self::Caret => "caret",
            Self::Selection => "selection",
            Self::Prefix => "prefix",
            Self::Suffix => "suffix",
            Self::Stepper => "stepper",
            Self::StepperButton => "stepper_button",
        }
    }
}

/// Visual layout of increment/decrement stepper controls on [`super::NumberInput`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NumberStepperStyle {
    /// Vertically stacked up/down buttons docked on the trailing edge (default).
    #[default]
    Stacked,
    /// Minus button on the leading edge and plus button on the trailing edge.
    Split,
    /// No stepper buttons rendered (keyboard, semantic, and scrub remain active).
    Hidden,
}

/// Logical actions triggered by [`super::NumberInput`] keyboard bindings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumberInputAction {
    /// Increase value by [`super::NumberInput::step`].
    Increment,
    /// Decrease value by [`super::NumberInput::step`].
    Decrement,
    /// Increase value by [`super::NumberInput::large_step`] (defaults to `10 * step`).
    IncrementLarge,
    /// Decrease value by [`super::NumberInput::large_step`] (defaults to `10 * step`).
    DecrementLarge,
    /// Parse and commit the current draft text immediately.
    Commit,
    /// Discard uncommitted draft edits and restore the last committed formatted value.
    Revert,
}

pub(super) fn default_number_input_bindings() -> Vec<(Shortcut, NumberInputAction)> {
    vec![
        (Key::ArrowUp.into(), NumberInputAction::Increment),
        (Key::ArrowDown.into(), NumberInputAction::Decrement),
        (
            Key::ArrowUp.with(Modifier::Shift),
            NumberInputAction::IncrementLarge,
        ),
        (
            Key::ArrowDown.with(Modifier::Shift),
            NumberInputAction::DecrementLarge,
        ),
        (
            Key::Named(NamedKey::PageUp).into(),
            NumberInputAction::IncrementLarge,
        ),
        (
            Key::Named(NamedKey::PageDown).into(),
            NumberInputAction::DecrementLarge,
        ),
        (Key::Enter.into(), NumberInputAction::Commit),
        (Key::Escape.into(), NumberInputAction::Revert),
    ]
}

// The smallest subnormal is 2^-1074, the longest exact decimal fraction of a binary64.
const F64_FRACTION_DIGITS: usize = (f64::MANTISSA_DIGITS as i32 - f64::MIN_EXP) as usize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NumberSpec {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
    pub large_step: Option<f64>,
    pub fine_step: Option<f64>,
    pub precision: Option<usize>,
    pub wrap: bool,
    pub clamp_on_blur: bool,
}

impl Default for NumberSpec {
    fn default() -> Self {
        Self {
            min: None,
            max: None,
            step: 1.0,
            large_step: None,
            fine_step: None,
            precision: None,
            wrap: false,
            clamp_on_blur: true,
        }
    }
}

impl NumberSpec {
    pub(crate) fn canonicalize_bounds(&self) -> (Option<f64>, Option<f64>) {
        let min = self.min.filter(|v| v.is_finite());
        let max = self.max.filter(|v| v.is_finite());
        match (min, max) {
            (Some(lo), Some(hi)) if lo > hi => (Some(hi), Some(lo)),
            other => other,
        }
    }

    pub(crate) fn effective_step(&self) -> f64 {
        if self.step.is_finite() && self.step > 0.0 {
            self.step
        } else {
            1.0
        }
    }

    pub(crate) fn effective_large_step(&self) -> f64 {
        self.large_step
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| {
                let step = self.effective_step();
                clean_float(
                    (step * 10.0).min(f64::MAX),
                    implied_decimals(step).saturating_sub(1),
                )
            })
    }

    pub(crate) fn effective_fine_step(&self) -> f64 {
        self.fine_step
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| {
                let step = self.effective_step();
                clean_float(step / 10.0, implied_decimals(step) + 1)
            })
    }

    pub(crate) fn normalize(&self, value: f64, clamp: bool) -> f64 {
        let base = if value.is_finite() { value } else { 0.0 };
        let (min, max) = self.canonicalize_bounds();
        let rounded = self.precision.map_or(base, |p| clean_float(base, p));
        let bounded = if clamp {
            let mut v = rounded;
            if let Some(lo) = min {
                v = v.max(lo);
            }
            if let Some(hi) = max {
                v = v.min(hi);
            }
            v
        } else {
            rounded
        };
        canonical_zero(bounded)
    }

    pub(crate) fn step_by(&self, current: f64, delta: f64) -> f64 {
        if !delta.is_finite() || delta == 0.0 {
            return self.normalize(current, true);
        }
        let base = if current.is_finite() { current } else { 0.0 };
        let decimals = self
            .precision
            .unwrap_or_else(|| implied_decimals(base).max(implied_decimals(delta)));
        let raw = clean_float((base + delta).clamp(f64::MIN, f64::MAX), decimals);
        let (min, max) = self.canonicalize_bounds();

        let target = if self.wrap
            && let (Some(lo), Some(hi)) = (min, max)
            && hi > lo
        {
            if raw > hi && base == hi {
                lo
            } else if raw < lo && base == lo {
                hi
            } else if raw > hi || raw < lo {
                let wrapped = lo + (raw - lo).rem_euclid(hi - lo);
                clean_float(
                    wrapped,
                    decimals.max(implied_decimals(lo)).max(implied_decimals(hi)),
                )
            } else {
                raw
            }
        } else {
            raw
        };

        self.normalize(target, true)
    }

    pub(crate) fn can_increment(&self, current: f64) -> bool {
        let (min, max) = self.canonicalize_bounds();
        if self.wrap && min.is_some() && max.is_some() {
            return min.unwrap_or(0.0) < max.unwrap_or(0.0);
        }
        max.is_none_or(|hi| current < hi)
    }

    pub(crate) fn can_decrement(&self, current: f64) -> bool {
        let (min, max) = self.canonicalize_bounds();
        if self.wrap && min.is_some() && max.is_some() {
            return min.unwrap_or(0.0) < max.unwrap_or(0.0);
        }
        min.is_none_or(|lo| current > lo)
    }

    pub(crate) fn format(&self, value: f64) -> String {
        let v = self.normalize(value, false);
        match self.precision {
            Some(p) => {
                let p = p.min(F64_FRACTION_DIGITS);
                format!("{v:.p$}")
            }
            None => v.to_string(),
        }
    }

    pub(crate) fn parse(raw: &str, prefix: Option<&str>, suffix: Option<&str>) -> Option<f64> {
        let mut s = raw.trim();
        if let Some(p) = prefix
            && !p.is_empty()
            && let Some(rest) = s.strip_prefix(p)
        {
            s = rest.trim_start();
        }
        if let Some(suf) = suffix
            && !suf.is_empty()
            && let Some(rest) = s.strip_suffix(suf)
        {
            s = rest.trim_end();
        }
        if s.is_empty() {
            return None;
        }
        let parsed = s.parse::<f64>().ok()?;
        parsed.is_finite().then(|| canonical_zero(parsed))
    }

    pub(crate) fn allows_decimal(&self) -> bool {
        self.precision.is_some_and(|p| p > 0)
            || self.effective_step().fract() != 0.0
            || self.min.is_some_and(|v| v.fract() != 0.0)
            || self.max.is_some_and(|v| v.fract() != 0.0)
    }

    pub(crate) fn allows_negative(&self) -> bool {
        let (min, _) = self.canonicalize_bounds();
        min.is_none_or(|lo| lo < 0.0)
    }
}

pub(crate) fn canonical_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

pub(crate) fn clean_float(value: f64, decimals: usize) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    if decimals >= F64_FRACTION_DIGITS || decimals >= implied_decimals(value) {
        return canonical_zero(value);
    }
    if decimals <= f64::DIGITS as usize {
        let scale = 10_f64.powi(decimals as i32);
        let scaled = value * scale;
        if scaled.abs() < (1_u64 << f64::MANTISSA_DIGITS) as f64 {
            return canonical_zero(scaled.round() / scale);
        }
    }
    canonical_zero(
        format!("{value:.decimals$}")
            .parse()
            .expect("formatted finite number"),
    )
}

pub(crate) fn implied_decimals(value: f64) -> usize {
    if value.fract() == 0.0 {
        return 0;
    }
    value
        .to_string()
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_by_eliminates_binary_float_drift_and_canonicalizes_negative_zero() {
        let spec = NumberSpec {
            step: 0.1,
            ..Default::default()
        };
        let next = spec.step_by(0.1, 0.2);
        assert_eq!(next, 0.3);
        assert_eq!(spec.format(next), "0.3");
        assert_eq!(spec.format(-0.0), "0");

        let zero_spec = NumberSpec {
            precision: Some(2),
            ..Default::default()
        };
        assert_eq!(zero_spec.format(-0.0001), "0.00");
        assert_eq!(zero_spec.format(12.3), "12.30");
    }

    #[test]
    fn step_by_respects_bounds_and_discrete_or_continuous_wrap() {
        let clamped = NumberSpec {
            min: Some(0.0),
            max: Some(10.0),
            step: 1.0,
            ..Default::default()
        };
        assert_eq!(clamped.step_by(10.0, 1.0), 10.0);
        assert!(!clamped.can_increment(10.0));
        assert!(clamped.can_decrement(10.0));
        assert_eq!(clamped.step_by(0.0, -1.0), 0.0);
        assert!(!clamped.can_decrement(0.0));

        // Discrete 1..=12 wraps cleanly from 12 -> 1 and 1 -> 12.
        let months = NumberSpec {
            min: Some(1.0),
            max: Some(12.0),
            step: 1.0,
            wrap: true,
            ..Default::default()
        };
        assert_eq!(months.step_by(12.0, 1.0), 1.0);
        assert_eq!(months.step_by(1.0, -1.0), 12.0);
        assert!(months.can_increment(12.0));
        assert!(months.can_decrement(1.0));

        // Continuous 0..=360 wrap handles multi-step overflow scrub as well.
        let deg = NumberSpec {
            min: Some(0.0),
            max: Some(360.0),
            step: 15.0,
            wrap: true,
            ..Default::default()
        };
        assert_eq!(deg.step_by(350.0, 20.0), 10.0);
        assert_eq!(deg.step_by(5.0, -20.0), 345.0);
    }

    #[test]
    fn parse_handles_whitespace_prefix_suffix_and_rejects_non_finite() {
        assert_eq!(
            NumberSpec::parse("  $ 42.5 px  ", Some("$"), Some("px")),
            Some(42.5)
        );
        assert_eq!(NumberSpec::parse("-0", None, None), Some(0.0));
        assert_eq!(NumberSpec::parse("", None, None), None);
        assert_eq!(NumberSpec::parse("NaN", None, None), None);
        assert_eq!(NumberSpec::parse("inf", None, None), None);
        assert_eq!(NumberSpec::parse("abc", None, None), None);
    }
}
