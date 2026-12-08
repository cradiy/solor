//! Reactive calendar selection, paging, focus, and sub-view state.
use anyhow::Result;
use solor::{Context, Rgba, SharedString, Signal};

use super::date::{CalendarDate, DateRange, YearMonth};

/// Selection mode controlling how clicking or activating a date updates [`CalendarSelection`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CalendarSelectionMode {
    /// Selecting a date replaces any previous single selection.
    #[default]
    Single,
    /// First click sets an open range start; second click completes an ordered `[start, end]` range.
    Range,
}

#[derive(Clone, Copy)]
pub(crate) enum SelectionModeSource {
    Fixed(CalendarSelectionMode),
    Signal(Signal<CalendarSelectionMode>),
}

/// Opaque representation returned by [`IntoSelectionMode`].
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct SelectionModeInput(pub(crate) SelectionModeSource);

/// Static or reactive [`CalendarSelectionMode`] input accepted by [`super::Calendar`] and [`super::DatePicker`].
pub trait IntoSelectionMode {
    /// Converts `self` into an internal static or reactive mode source.
    fn into_selection_mode(self) -> SelectionModeInput;
}

impl IntoSelectionMode for CalendarSelectionMode {
    fn into_selection_mode(self) -> SelectionModeInput {
        SelectionModeInput(SelectionModeSource::Fixed(self))
    }
}

impl IntoSelectionMode for Signal<CalendarSelectionMode> {
    fn into_selection_mode(self) -> SelectionModeInput {
        SelectionModeInput(SelectionModeSource::Signal(self))
    }
}

impl IntoSelectionMode for SelectionModeInput {
    fn into_selection_mode(self) -> SelectionModeInput {
        self
    }
}

/// Active selection state managed by [`CalendarState`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CalendarSelection {
    /// No date or range is selected.
    #[default]
    None,
    /// A single date is selected.
    Single(CalendarDate),
    /// A range selection with an active `start` and optional completed `end`.
    Range {
        /// Anchor start date (or earlier endpoint once completed).
        start: CalendarDate,
        /// Completed end date (`None` while choosing the second endpoint).
        end: Option<CalendarDate>,
    },
}

impl CalendarSelection {
    /// Returns the selected single date when in [`Self::Single`].
    pub const fn single_date(&self) -> Option<CalendarDate> {
        match self {
            Self::Single(d) => Some(*d),
            _ => None,
        }
    }

    /// Returns the ordered [`DateRange`] when a completed [`Self::Range`] is selected.
    pub fn range(&self) -> Option<DateRange> {
        match self {
            Self::Range {
                start,
                end: Some(end),
            } => Some(DateRange::ordered(*start, *end)),
            _ => None,
        }
    }

    /// Returns `true` when the selection holds a committed single date or completed range.
    pub const fn is_complete(&self) -> bool {
        matches!(self, Self::Single(_) | Self::Range { end: Some(_), .. })
    }

    /// Returns `true` when no date or pending start is selected.
    pub const fn is_empty(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Returns `true` if `date` equals the selected date or lies inside the selected range.
    pub fn contains(&self, date: CalendarDate) -> bool {
        match self {
            Self::None => false,
            Self::Single(d) => *d == date,
            Self::Range { start, end: None } => *start == date,
            Self::Range {
                start,
                end: Some(end),
            } => DateRange::ordered(*start, *end).contains(date),
        }
    }
}

/// Active drill-down view inside a [`super::Calendar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CalendarPanelView {
    /// Standard 7-column day grid for the displayed month.
    #[default]
    Days,
    /// 4×3 month selector grid for the displayed year.
    Months,
    /// 4×4 16-year selector grid.
    Years,
}

/// Optional short sub-label rendered underneath a day number inside [`super::Calendar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarDayLabel {
    /// Annotation text (for example `"Holiday"` or `"$120"`).
    pub text: SharedString,
    /// Optional explicit text color; defaults to the recipe's `"day_label"` token color.
    pub color: Option<Rgba>,
}

impl CalendarDayLabel {
    /// Creates a day annotation using the theme's default label color.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            color: None,
        }
    }

    /// Overrides the annotation text color.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = Some(color);
        self
    }
}

/// Returns the first year shown on the 16-year page containing `year`.
pub const fn year_page_start(year: i32) -> i32 {
    year.div_euclid(16) * 16
}

/// Retained reactive state shared by [`super::Calendar`] and [`super::DatePicker`].
#[derive(Clone)]
pub struct CalendarState {
    displayed_month: Signal<YearMonth>,
    selection: Signal<CalendarSelection>,
    focused_date: Signal<CalendarDate>,
    panel_view: Signal<CalendarPanelView>,
}

impl CalendarState {
    /// Creates retained calendar state displaying `month`, with focus initialized to its 1st day.
    pub fn new(cx: &mut Context<'_>, month: YearMonth) -> Self {
        Self {
            displayed_month: cx.signal(month),
            selection: cx.signal(CalendarSelection::None),
            focused_date: cx.signal(month.first_day()),
            panel_view: cx.signal(CalendarPanelView::Days),
        }
    }

    /// Creates retained calendar state centered on `date`'s month, with focus initialized to `date`.
    pub fn for_date(cx: &mut Context<'_>, date: impl Into<CalendarDate>) -> Self {
        let date = date.into();
        Self {
            displayed_month: cx.signal(YearMonth::from_date(date)),
            selection: cx.signal(CalendarSelection::None),
            focused_date: cx.signal(date),
            panel_view: cx.signal(CalendarPanelView::Days),
        }
    }

    /// Returns the reactive displayed [`YearMonth`] signal.
    pub fn displayed_month_signal(&self) -> Signal<YearMonth> {
        self.displayed_month
    }

    /// Returns the reactive [`CalendarSelection`] signal.
    pub fn selection_signal(&self) -> Signal<CalendarSelection> {
        self.selection
    }

    /// Returns the reactive keyboard-focused [`CalendarDate`] signal.
    pub fn focused_date_signal(&self) -> Signal<CalendarDate> {
        self.focused_date
    }

    /// Returns the reactive [`CalendarPanelView`] signal.
    pub fn panel_view_signal(&self) -> Signal<CalendarPanelView> {
        self.panel_view
    }

    /// Reads the currently displayed month.
    pub fn displayed_month(&self, cx: &Context<'_>) -> Result<YearMonth> {
        Ok(*cx.read(self.displayed_month)?)
    }

    /// Reads the current selection.
    pub fn selection(&self, cx: &Context<'_>) -> Result<CalendarSelection> {
        Ok(*cx.read(self.selection)?)
    }

    /// Reads the current keyboard-focused date.
    pub fn focused_date(&self, cx: &Context<'_>) -> Result<CalendarDate> {
        Ok(*cx.read(self.focused_date)?)
    }

    /// Reads the active sub-view (`Days`, `Months`, or `Years`).
    pub fn panel_view(&self, cx: &Context<'_>) -> Result<CalendarPanelView> {
        Ok(*cx.read(self.panel_view)?)
    }

    /// Sets the displayed month and aligns `focused_date` into that month when needed.
    pub fn set_month(&self, cx: &mut Context<'_>, month: YearMonth) -> Result<()> {
        cx.set(self.displayed_month, month)?;
        let focused = *cx.read(self.focused_date)?;
        if YearMonth::from_date(focused) != month {
            let max_day = month.days_in_month();
            let day = focused.day().min(max_day);
            if let Some(next_focus) = CalendarDate::from_ymd(month.year, month.month, day) {
                cx.set(self.focused_date, next_focus)?;
            }
        }
        Ok(())
    }

    /// Switches between [`CalendarPanelView::Days`], [`CalendarPanelView::Months`], and [`CalendarPanelView::Years`].
    pub fn set_panel_view(&self, cx: &mut Context<'_>, view: CalendarPanelView) -> Result<()> {
        cx.set(self.panel_view, view)
    }

    /// Steps backward one page in the active [`CalendarPanelView`] (1 month, 1 year, or 16 years).
    pub fn prev_page(&self, cx: &mut Context<'_>) -> Result<()> {
        let cur = *cx.read(self.displayed_month)?;
        let delta = match *cx.read(self.panel_view)? {
            CalendarPanelView::Days => -1,
            CalendarPanelView::Months => -12,
            CalendarPanelView::Years => -16 * 12,
        };
        self.set_month(cx, cur.add_months(delta))
    }

    /// Steps forward one page in the active [`CalendarPanelView`] (1 month, 1 year, or 16 years).
    pub fn next_page(&self, cx: &mut Context<'_>) -> Result<()> {
        let cur = *cx.read(self.displayed_month)?;
        let delta = match *cx.read(self.panel_view)? {
            CalendarPanelView::Days => 1,
            CalendarPanelView::Months => 12,
            CalendarPanelView::Years => 16 * 12,
        };
        self.set_month(cx, cur.add_months(delta))
    }

    /// Replaces the current [`CalendarSelection`].
    pub fn set_selection(&self, cx: &mut Context<'_>, selection: CalendarSelection) -> Result<()> {
        cx.set(self.selection, selection)
    }

    /// Clears any active selection without changing the displayed month.
    pub fn clear(&self, cx: &mut Context<'_>) -> Result<()> {
        cx.set(self.selection, CalendarSelection::None)
    }

    /// Clears a half-selected range (`Range { end: None }`), returning `true` when cancelled.
    ///
    /// Completed [`CalendarSelection::Single`] and [`CalendarSelection::Range`] (`end: Some(_)`)
    /// selections are left intact.
    pub fn cancel_incomplete_selection(&self, cx: &mut Context<'_>) -> Result<bool> {
        if matches!(
            *cx.read(self.selection)?,
            CalendarSelection::Range { end: None, .. }
        ) {
            cx.set(self.selection, CalendarSelection::None)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Applies a date activation according to `mode`, updating focus and month if outside-month.
    pub fn select_date(
        &self,
        cx: &mut Context<'_>,
        date: CalendarDate,
        mode: CalendarSelectionMode,
    ) -> Result<CalendarSelection> {
        let next = match mode {
            CalendarSelectionMode::Single => CalendarSelection::Single(date),
            CalendarSelectionMode::Range => match *cx.read(self.selection)? {
                CalendarSelection::Range { start, end: None } => {
                    let ordered = DateRange::ordered(start, date);
                    CalendarSelection::Range {
                        start: ordered.start,
                        end: Some(ordered.end),
                    }
                }
                _ => CalendarSelection::Range {
                    start: date,
                    end: None,
                },
            },
        };
        cx.set(self.selection, next)?;
        self.set_focused_date(cx, date)?;
        Ok(next)
    }

    /// Jumps back to `today`'s month in `Days` view and moves focus to `today`.
    pub fn go_to_today(&self, cx: &mut Context<'_>, today: CalendarDate) -> Result<()> {
        cx.set(self.panel_view, CalendarPanelView::Days)?;
        self.set_focused_date(cx, today)
    }

    /// Updates keyboard focus to `date` and switches `displayed_month` if it crossed month bounds.
    pub fn set_focused_date(&self, cx: &mut Context<'_>, date: CalendarDate) -> Result<()> {
        cx.set(self.focused_date, date)?;
        let ym = YearMonth::from_date(date);
        if *cx.read(self.displayed_month)? != ym {
            cx.set(self.displayed_month, ym)?;
        }
        Ok(())
    }

    /// Moves keyboard focus by `delta_days`, switching displayed month cleanly across boundaries.
    pub fn move_focus(&self, cx: &mut Context<'_>, delta_days: i64) -> Result<CalendarDate> {
        let next = cx.read(self.focused_date)?.add_days(delta_days);
        self.set_focused_date(cx, next)?;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use solor::Ui;

    use super::*;

    #[test]
    fn selection_and_navigation_cross_month_and_sub_views() -> Result<()> {
        let mut ui = Ui::new();
        let dec = YearMonth::new(2026, 12).unwrap();
        let state = CalendarState::new(&mut ui.context(), dec);
        let cx = &mut ui.context();

        // Single selection.
        let d10 = CalendarDate::from_ymd(2026, 12, 10).unwrap();
        let s1 = state.select_date(cx, d10, CalendarSelectionMode::Single)?;
        assert_eq!(s1, CalendarSelection::Single(d10));
        assert!(s1.is_complete());
        assert!(s1.contains(d10));

        // Range selection across months with reverse-order normalization.
        state.clear(cx)?;
        let jan5 = CalendarDate::from_ymd(2027, 1, 5).unwrap();
        let dec20 = CalendarDate::from_ymd(2026, 12, 20).unwrap();
        let start_only = state.select_date(cx, jan5, CalendarSelectionMode::Range)?;
        assert!(!start_only.is_complete());
        assert_eq!(state.displayed_month(cx)?, YearMonth::new(2027, 1).unwrap());

        let completed = state.select_date(cx, dec20, CalendarSelectionMode::Range)?;
        assert_eq!(
            completed,
            CalendarSelection::Range {
                start: dec20,
                end: Some(jan5),
            }
        );
        assert!(completed.is_complete());
        assert!(completed.contains(CalendarDate::from_ymd(2026, 12, 31).unwrap()));
        assert!(!completed.contains(CalendarDate::from_ymd(2026, 12, 19).unwrap()));

        // Paging in Days, Months (1y), Years (16y).
        state.set_month(cx, dec)?;
        state.prev_page(cx)?;
        assert_eq!(
            state.displayed_month(cx)?,
            YearMonth::new(2026, 11).unwrap()
        );
        state.set_panel_view(cx, CalendarPanelView::Months)?;
        state.next_page(cx)?;
        assert_eq!(
            state.displayed_month(cx)?,
            YearMonth::new(2027, 11).unwrap()
        );
        state.set_panel_view(cx, CalendarPanelView::Years)?;
        state.prev_page(cx)?;
        assert_eq!(
            state.displayed_month(cx)?,
            YearMonth::new(2011, 11).unwrap()
        );

        // Focus movement crosses month boundaries automatically.
        let nov1 = CalendarDate::from_ymd(2026, 11, 1).unwrap();
        state.set_focused_date(cx, nov1)?;
        let moved = state.move_focus(cx, -1)?;
        assert_eq!(moved, CalendarDate::from_ymd(2026, 10, 31).unwrap());
        assert_eq!(
            state.displayed_month(cx)?,
            YearMonth::new(2026, 10).unwrap()
        );

        Ok(())
    }
}
