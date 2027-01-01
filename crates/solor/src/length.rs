//! Dimensions in device-independent logical pixels.
use crate::layout::{ComputedLength, LayoutError, Result};
use crate::{AbsoluteLength, Length, Pixels, px};

#[derive(Clone, Copy)]
pub(crate) struct UnitResolver {
    rem_size: Pixels,
}

impl UnitResolver {
    pub fn new(rem_size: Pixels) -> Result<Self> {
        if !rem_size.get().is_finite() || rem_size.get() <= 0.0 {
            return Err(LayoutError::InvalidSize);
        }
        Ok(Self { rem_size })
    }
    pub fn absolute(self, length: AbsoluteLength) -> Pixels {
        match length {
            AbsoluteLength::Pixels(value) => value,
            AbsoluteLength::Rem(value) => px(value * self.rem_size.get()),
        }
    }
    pub fn offset(self, length: Length) -> Result<Option<ComputedLength>> {
        match length {
            Length::Auto => Ok(None),
            Length::Absolute(value) => {
                let value = self.absolute(value);
                if !value.get().is_finite() {
                    return Err(LayoutError::InvalidSize);
                }
                Ok(Some(ComputedLength::Pixels(value)))
            }
            Length::Percent(value) if value.is_finite() => {
                Ok(Some(ComputedLength::Fraction(value / 100.0)))
            }
            _ => Err(LayoutError::InvalidSize),
        }
    }

    pub fn dimension(self, length: Length) -> Result<Option<ComputedLength>> {
        let offset = self.offset(length)?;
        if matches!(offset, Some(ComputedLength::Pixels(v)) if v.get() < 0.0)
            || matches!(length, Length::Percent(v) if v < 0.0)
        {
            return Err(LayoutError::InvalidSize);
        }
        Ok(offset)
    }
}
