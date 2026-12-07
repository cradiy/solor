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

const MAX_AUTO_DECIMALS: usize = 6;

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
            .unwrap_or_else(|| clean_float(self.effective_step() * 10.0, MAX_AUTO_DECIMALS))
    }

    pub(crate) fn effective_fine_step(&self) -> f64 {
        self.fine_step
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| clean_float(self.effective_step() * 0.1, MAX_AUTO_DECIMALS))
    }

    pub(crate) fn normalize(&self, value: f64, clamp: bool) -> f64 {
        let base = if value.is_finite() { value } else { 0.0 };
        let (min, max) = self.canonicalize_bounds();
        let bounded = if clamp {
            let mut v = base;
            if let Some(lo) = min {
                v = v.max(lo);
            }
            if let Some(hi) = max {
                v = v.min(hi);
            }
            v
        } else {
            base
        };
        let rounded = match self.precision {
            Some(p) => clean_float(bounded, p),
            None => clean_float(bounded, MAX_AUTO_DECIMALS),
        };
        canonical_zero(rounded)
    }

    pub(crate) fn step_by(&self, current: f64, delta: f64) -> f64 {
        if !delta.is_finite() || delta == 0.0 {
            return self.normalize(current, true);
        }
        let base = if current.is_finite() { current } else { 0.0 };
        let raw = base + delta;
        let (min, max) = self.canonicalize_bounds();

        let target = if self.wrap
            && let (Some(lo), Some(hi)) = (min, max)
            && hi > lo
        {
            if raw > hi + 1e-12 {
                if (base - hi).abs() <= 1e-9 && delta > 0.0 {
                    lo
                } else {
                    lo + (raw - lo).rem_euclid(hi - lo)
                }
            } else if raw < lo - 1e-12 {
                if (base - lo).abs() <= 1e-9 && delta < 0.0 {
                    hi
                } else {
                    lo + (raw - lo).rem_euclid(hi - lo)
                }
            } else {
                raw
            }
        } else {
            let mut v = raw;
            if let Some(lo) = min {
                v = v.max(lo);
            }
            if let Some(hi) = max {
                v = v.min(hi);
            }
            v
        };

        let decimals = self.precision.unwrap_or_else(|| {
            implied_decimals(delta.abs())
                .max(implied_decimals(self.effective_step()))
                .max(implied_decimals(base))
                .min(MAX_AUTO_DECIMALS)
        });
        let cleaned = clean_float(target, decimals);
        self.normalize(cleaned, true)
    }

    pub(crate) fn can_increment(&self, current: f64) -> bool {
        let (min, max) = self.canonicalize_bounds();
        if self.wrap && min.is_some() && max.is_some() {
            return min.unwrap_or(0.0) < max.unwrap_or(0.0);
        }
        max.is_none_or(|hi| current < hi - 1e-12)
    }

    pub(crate) fn can_decrement(&self, current: f64) -> bool {
        let (min, max) = self.canonicalize_bounds();
        if self.wrap && min.is_some() && max.is_some() {
            return min.unwrap_or(0.0) < max.unwrap_or(0.0);
        }
        min.is_none_or(|lo| current > lo + 1e-12)
    }

    pub(crate) fn format(&self, value: f64) -> String {
        let v = self.normalize(value, false);
        match self.precision {
            Some(p) => {
                let p = p.min(12);
                let rounded = canonical_zero(clean_float(v, p));
                format!("{rounded:.p$}")
            }
            None => {
                let rounded = canonical_zero(clean_float(v, MAX_AUTO_DECIMALS));
                let raw = format!("{rounded:.MAX_AUTO_DECIMALS$}");
                let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
                if trimmed == "-0" || trimmed.is_empty() {
                    "0".to_owned()
                } else {
                    trimmed.to_owned()
                }
            }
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
            || implied_decimals(self.effective_step()) > 0
            || self.min.is_some_and(|v| v.fract().abs() > 1e-12)
            || self.max.is_some_and(|v| v.fract().abs() > 1e-12)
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
    let scale = 10_f64.powi(decimals.min(12) as i32);
    if !scale.is_finite() {
        return canonical_zero(value);
    }
    canonical_zero((value * scale).round() / scale)
}

pub(crate) fn implied_decimals(value: f64) -> usize {
    if !value.is_finite() || value == 0.0 {
        return 0;
    }
    let s = format!("{value:.MAX_AUTO_DECIMALS$}");
    let trimmed = s.trim_end_matches('0');
    match trimmed.split_once('.') {
        Some((_, frac)) => frac.len(),
        None => 0,
    }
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
