//! Gregorian civil calendar primitives powered by [`jiff`].
use std::fmt;

use solor::SharedString;

/// Day of the week starting on Monday (`0..=6`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Weekday {
    /// Monday.
    Mon = 0,
    /// Tuesday.
    Tue = 1,
    /// Wednesday.
    Wed = 2,
    /// Thursday.
    Thu = 3,
    /// Friday.
    Fri = 4,
    /// Saturday.
    Sat = 5,
    /// Sunday.
    Sun = 6,
}

impl Weekday {
    /// All weekdays ordered Monday through Sunday.
    pub const ALL: [Self; 7] = [
        Self::Mon,
        Self::Tue,
        Self::Wed,
        Self::Thu,
        Self::Fri,
        Self::Sat,
        Self::Sun,
    ];

    /// Returns the zero-based offset from Monday (`0..=6`).
    pub const fn num_days_from_monday(self) -> u8 {
        self as u8
    }

    /// Resolves a weekday from an offset from Monday (wrapped modulo 7).
    pub const fn from_days_from_monday(offset: u8) -> Self {
        Self::ALL[(offset % 7) as usize]
    }

    /// Returns a short English two-letter weekday label (`"Mo"`..`"Su"`).
    pub const fn short_name(self) -> &'static str {
        match self {
            Self::Mon => "Mo",
            Self::Tue => "Tu",
            Self::Wed => "We",
            Self::Thu => "Th",
            Self::Fri => "Fr",
            Self::Sat => "Sa",
            Self::Sun => "Su",
        }
    }
}

impl From<jiff::civil::Weekday> for Weekday {
    fn from(value: jiff::civil::Weekday) -> Self {
        Self::from_days_from_monday(value.to_monday_zero_offset() as u8)
    }
}

impl From<Weekday> for jiff::civil::Weekday {
    fn from(value: Weekday) -> Self {
        Self::from_monday_zero_offset(value.num_days_from_monday() as i8)
            .expect("valid weekday offset 0..=6")
    }
}

/// Gregorian civil calendar date (`year-month-day`) backed by [`jiff::civil::Date`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDate(jiff::civil::Date);

impl CalendarDate {
    /// Returns `true` if `year` is a leap year in the proleptic Gregorian calendar.
    pub fn is_leap_year(year: i32) -> bool {
        if let Ok(y) = i16::try_from(year)
            && let Ok(d) = jiff::civil::Date::new(y, 1, 1)
        {
            return d.in_leap_year();
        }
        (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
    }

    /// Returns the number of days in `month` (`1..=12`) of `year`, or `0` if invalid.
    pub fn days_in_month(year: i32, month: u8) -> u8 {
        let Ok(y) = i16::try_from(year) else {
            return 0;
        };
        let Ok(m) = i8::try_from(month) else {
            return 0;
        };
        jiff::civil::Date::new(y, m, 1).map_or(0, |d| d.days_in_month() as u8)
    }

    /// Constructs a validated civil date, returning `None` when out of [`jiff::civil::Date`] bounds.
    pub fn from_ymd(year: i32, month: u8, day: u8) -> Option<Self> {
        let y = i16::try_from(year).ok()?;
        let m = i8::try_from(month).ok()?;
        let d = i8::try_from(day).ok()?;
        jiff::civil::Date::new(y, m, d).ok().map(Self)
    }

    /// Wraps a [`jiff::civil::Date`] directly.
    pub const fn from_jiff(date: jiff::civil::Date) -> Self {
        Self(date)
    }

    /// Converts this date into the underlying [`jiff::civil::Date`].
    pub const fn to_jiff(self) -> jiff::civil::Date {
        self.0
    }

    /// Returns the signed calendar year.
    pub fn year(self) -> i32 {
        i32::from(self.0.year())
    }

    /// Returns the 1-based month (`1..=12`).
    pub fn month(self) -> u8 {
        self.0.month() as u8
    }

    /// Returns the 1-based day of month (`1..=31`).
    pub fn day(self) -> u8 {
        self.0.day() as u8
    }

    /// Converts this date into signed days relative to `1970-01-01` (`0`).
    pub fn days_since_epoch(self) -> i64 {
        let days = self
            .0
            .since(jiff::civil::date(1970, 1, 1))
            .expect("days since Unix epoch fit within jiff Span")
            .get_days();
        i64::from(days)
    }

    /// Reconstructs a civil date from signed days relative to `1970-01-01` (saturating at bounds).
    pub fn from_days_since_epoch(days: i64) -> Self {
        let clamped = days.clamp(-7_300_000, 7_300_000);
        let span = jiff::Span::new()
            .try_days(clamped)
            .expect("clamped epoch day delta fits in jiff Span");
        Self(jiff::civil::date(1970, 1, 1).saturating_add(span))
    }

    /// Returns the weekday of this date.
    pub fn weekday(self) -> Weekday {
        Weekday::from(self.0.weekday())
    }

    /// Returns the ISO 8601 week-based `(year, week)` (`1..=53`) via `jiff`.
    pub fn iso_week(self) -> (i16, i8) {
        let iso = self.0.iso_week_date();
        (iso.year(), iso.week())
    }

    /// Shifts this date by `delta` days (positive or negative, saturating at `jiff` limits).
    pub fn add_days(self, delta: i64) -> Self {
        let clamped = delta.clamp(-7_300_000, 7_300_000);
        let span = jiff::Span::new()
            .try_days(clamped)
            .expect("clamped day delta fits in jiff Span");
        Self(self.0.saturating_add(span))
    }

    /// Shifts this date by `delta` months, clamping day to the target month's length.
    pub fn add_months(self, delta: i32) -> Self {
        let span = jiff::Span::new()
            .try_months(delta.clamp(-240_000, 240_000))
            .expect("clamped month delta fits in jiff Span");
        Self(self.0.saturating_add(span))
    }

    /// Shifts this date by `delta` years, clamping Feb 29 to Feb 28 in non-leap years.
    pub fn add_years(self, delta: i32) -> Self {
        let span = jiff::Span::new()
            .try_years(delta.clamp(-19_998, 19_998))
            .expect("clamped year delta fits in jiff Span");
        Self(self.0.saturating_add(span))
    }

    /// Returns the current civil date in the system's local timezone via [`jiff::Zoned::now`].
    pub fn today() -> Self {
        Self(jiff::Zoned::now().date())
    }

    /// Returns the current UTC civil date via [`jiff::Timestamp::now`].
    pub fn today_utc() -> Self {
        Self(
            jiff::Timestamp::now()
                .to_zoned(jiff::tz::TimeZone::UTC)
                .date(),
        )
    }

    /// Formats this date as ISO-8601 `YYYY-MM-DD`.
    pub fn format_iso(self) -> String {
        self.0.to_string()
    }

    /// Parses a trimmed ISO-8601 `YYYY-MM-DD` string using [`jiff::civil::Date`].
    pub fn parse_iso(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.is_empty()
            || trimmed.contains(['T', 't', ' '])
            || trimmed.matches('-').count() != 2
        {
            return None;
        }
        trimmed.parse::<jiff::civil::Date>().ok().map(Self)
    }
}

impl From<jiff::civil::Date> for CalendarDate {
    fn from(date: jiff::civil::Date) -> Self {
        Self(date)
    }
}

impl From<CalendarDate> for jiff::civil::Date {
    fn from(date: CalendarDate) -> Self {
        date.0
    }
}

impl From<&jiff::Zoned> for CalendarDate {
    fn from(zoned: &jiff::Zoned) -> Self {
        Self(zoned.date())
    }
}

impl fmt::Display for CalendarDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// Calendar year and month (`month` in `1..=12`) without a specific day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct YearMonth {
    /// Signed calendar year.
    pub year: i32,
    /// 1-based month (`1..=12`).
    pub month: u8,
}

impl YearMonth {
    /// Creates a validated [`YearMonth`], returning `None` when `month` is not in `1..=12`.
    pub const fn new(year: i32, month: u8) -> Option<Self> {
        if month < 1 || month > 12 {
            return None;
        }
        Some(Self { year, month })
    }

    /// Extracts the [`YearMonth`] containing `date`.
    pub fn from_date(date: CalendarDate) -> Self {
        Self {
            year: date.year(),
            month: date.month(),
        }
    }

    /// Returns the first day of this month.
    pub fn first_day(self) -> CalendarDate {
        CalendarDate::from_ymd(self.year, self.month, 1)
            .unwrap_or_else(|| CalendarDate::from_jiff(jiff::civil::date(2026, 1, 1)))
    }

    /// Returns the number of days in this month (`28..=31`).
    pub fn days_in_month(self) -> u8 {
        CalendarDate::days_in_month(self.year, self.month)
    }

    /// Shifts this month by `delta` months across year boundaries.
    pub const fn add_months(self, delta: i32) -> Self {
        let abs = (self.year as i64) * 12 + (self.month as i64 - 1) + delta as i64;
        Self {
            year: abs.div_euclid(12) as i32,
            month: (abs.rem_euclid(12) + 1) as u8,
        }
    }

    /// Returns the top-left date of a fixed 6×7 month grid beginning on `first_weekday`.
    pub fn month_grid_start(self, first_weekday: Weekday) -> CalendarDate {
        let first = self.first_day();
        let lead = (first.weekday().num_days_from_monday() as i64
            - first_weekday.num_days_from_monday() as i64)
            .rem_euclid(7);
        first.add_days(-lead)
    }

    /// Computes all 42 dates (6 weeks × 7 days) displayed for this month.
    pub fn grid_dates(self, first_weekday: Weekday) -> [CalendarDate; 42] {
        let start = self.month_grid_start(first_weekday);
        let mut out = [start; 42];
        for (idx, slot) in out.iter_mut().enumerate() {
            *slot = start.add_days(idx as i64);
        }
        out
    }
}

/// Inclusive range of civil dates (`start <= end`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DateRange {
    /// Earliest included date.
    pub start: CalendarDate,
    /// Latest included date.
    pub end: CalendarDate,
}

impl DateRange {
    /// Creates an inclusive date range when `start <= end`, or returns `None`.
    pub fn new(start: CalendarDate, end: CalendarDate) -> Option<Self> {
        if start > end {
            return None;
        }
        Some(Self { start, end })
    }

    /// Creates an inclusive date range by ordering `a` and `b` automatically.
    pub fn ordered(a: CalendarDate, b: CalendarDate) -> Self {
        if a <= b {
            Self { start: a, end: b }
        } else {
            Self { start: b, end: a }
        }
    }

    /// Returns `true` when `date` falls inside `[start, end]`.
    pub fn contains(self, date: CalendarDate) -> bool {
        date >= self.start && date <= self.end
    }

    /// Returns the inclusive count of days spanned by this range.
    pub fn len_days(self) -> i64 {
        self.end.days_since_epoch() - self.start.days_since_epoch() + 1
    }
}

/// Configurable month names, weekday headers, week start, and action labels for [`super::Calendar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarLocale {
    /// Full month names (`January`..`December`).
    pub month_names: [SharedString; 12],
    /// Abbreviated month names (`Jan`..`Dec`) shown in the month picker view.
    pub month_short_names: [SharedString; 12],
    /// Abbreviated weekday headers indexed Monday (`0`) through Sunday (`6`).
    pub weekday_short_names: [SharedString; 7],
    /// First day of the week shown in the leftmost column.
    pub first_weekday: Weekday,
    /// Label rendered on the footer Today action button.
    pub today_label: SharedString,
    /// Label rendered on the footer Clear action button.
    pub clear_label: SharedString,
    /// Accessible label for the previous-page button.
    pub prev_label: SharedString,
    /// Accessible label for the next-page button.
    pub next_label: SharedString,
}

impl Default for CalendarLocale {
    fn default() -> Self {
        Self {
            month_names: [
                SharedString::from("January"),
                SharedString::from("February"),
                SharedString::from("March"),
                SharedString::from("April"),
                SharedString::from("May"),
                SharedString::from("June"),
                SharedString::from("July"),
                SharedString::from("August"),
                SharedString::from("September"),
                SharedString::from("October"),
                SharedString::from("November"),
                SharedString::from("December"),
            ],
            month_short_names: [
                SharedString::from("Jan"),
                SharedString::from("Feb"),
                SharedString::from("Mar"),
                SharedString::from("Apr"),
                SharedString::from("May"),
                SharedString::from("Jun"),
                SharedString::from("Jul"),
                SharedString::from("Aug"),
                SharedString::from("Sep"),
                SharedString::from("Oct"),
                SharedString::from("Nov"),
                SharedString::from("Dec"),
            ],
            weekday_short_names: Weekday::ALL.map(|w| SharedString::from(w.short_name())),
            first_weekday: Weekday::Mon,
            today_label: SharedString::from("Today"),
            clear_label: SharedString::from("Clear"),
            prev_label: SharedString::from("Previous"),
            next_label: SharedString::from("Next"),
        }
    }
}

impl CalendarLocale {
    /// Sets the starting weekday column (`Weekday::Mon` or `Weekday::Sun`, etc.).
    pub fn first_weekday(mut self, weekday: Weekday) -> Self {
        self.first_weekday = weekday;
        self
    }

    /// Replaces the 12 full month names.
    pub fn month_names(mut self, names: [SharedString; 12]) -> Self {
        self.month_names = names;
        self
    }

    /// Replaces the 12 abbreviated month names.
    pub fn month_short_names(mut self, names: [SharedString; 12]) -> Self {
        self.month_short_names = names;
        self
    }

    /// Replaces the 7 weekday abbreviations ordered Monday (`0`) through Sunday (`6`).
    pub fn weekday_short_names(mut self, names: [SharedString; 7]) -> Self {
        self.weekday_short_names = names;
        self
    }

    /// Overrides the Today button label.
    pub fn today_label(mut self, label: impl Into<SharedString>) -> Self {
        self.today_label = label.into();
        self
    }

    /// Overrides the Clear button label.
    pub fn clear_label(mut self, label: impl Into<SharedString>) -> Self {
        self.clear_label = label.into();
        self
    }
}

static DAY_NUMBER_STRINGS: [&str; 32] = [
    "", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31",
];

/// Returns a static, zero-allocation [`SharedString`] for day-of-month numerals `1..=31`.
pub(crate) const fn day_number_str(day: u8) -> SharedString {
    if day >= 1 && day <= 31 {
        SharedString::from_static(DAY_NUMBER_STRINGS[day as usize])
    } else {
        SharedString::from_static("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leap_years_epoch_round_trip_and_weekdays() {
        assert!(!CalendarDate::is_leap_year(1900));
        assert!(CalendarDate::is_leap_year(2000));
        assert!(CalendarDate::is_leap_year(2024));
        assert!(!CalendarDate::is_leap_year(2026));
        assert_eq!(CalendarDate::days_in_month(2024, 2), 29);
        assert_eq!(CalendarDate::days_in_month(2025, 2), 28);
        assert!(CalendarDate::from_ymd(2025, 2, 29).is_none());
        assert!(CalendarDate::from_ymd(2024, 2, 29).is_some());

        let epoch = CalendarDate::from_ymd(1970, 1, 1).unwrap();
        assert_eq!(epoch.days_since_epoch(), 0);
        assert_eq!(epoch.weekday(), Weekday::Thu);

        let sample = CalendarDate::from_ymd(2026, 12, 8).unwrap();
        assert_eq!(sample.weekday(), Weekday::Tue);
        assert_eq!(
            CalendarDate::from_days_since_epoch(sample.days_since_epoch()),
            sample
        );
        assert_eq!(CalendarDate::parse_iso("2026-12-08"), Some(sample));
        assert_eq!(sample.format_iso(), "2026-12-08");
        assert!(CalendarDate::parse_iso("2026-13-01").is_none());
    }

    #[test]
    fn month_clamping_and_grid_alignment_preserve_week_start() {
        let jan31_leap = CalendarDate::from_ymd(2024, 1, 31).unwrap();
        assert_eq!(
            jan31_leap.add_months(1),
            CalendarDate::from_ymd(2024, 2, 29).unwrap()
        );
        let jan31_common = CalendarDate::from_ymd(2025, 1, 31).unwrap();
        assert_eq!(
            jan31_common.add_months(1),
            CalendarDate::from_ymd(2025, 2, 28).unwrap()
        );
        assert_eq!(
            CalendarDate::from_ymd(2024, 2, 29).unwrap().add_years(1),
            CalendarDate::from_ymd(2025, 2, 28).unwrap()
        );

        // Dec 2026 starts on Tuesday Dec 1.
        let ym = YearMonth::new(2026, 12).unwrap();
        let mon_grid = ym.grid_dates(Weekday::Mon);
        assert_eq!(mon_grid[0], CalendarDate::from_ymd(2026, 11, 30).unwrap());
        assert_eq!(mon_grid[1], CalendarDate::from_ymd(2026, 12, 1).unwrap());
        assert_eq!(mon_grid[41], CalendarDate::from_ymd(2027, 1, 10).unwrap());

        let sun_grid = ym.grid_dates(Weekday::Sun);
        assert_eq!(sun_grid[0], CalendarDate::from_ymd(2026, 11, 29).unwrap());
        assert_eq!(sun_grid[2], CalendarDate::from_ymd(2026, 12, 1).unwrap());
    }

    #[test]
    fn jiff_interop_local_today_and_iso_week() {
        let j_date = jiff::civil::date(2026, 12, 8);
        let cal_date: CalendarDate = j_date.into();
        assert_eq!(cal_date, CalendarDate::from_ymd(2026, 12, 8).unwrap());
        assert_eq!(cal_date.to_jiff(), j_date);
        assert_eq!(jiff::civil::Date::from(cal_date), j_date);

        let zoned = j_date
            .at(1, 30, 0, 0)
            .to_zoned(jiff::tz::TimeZone::UTC)
            .unwrap();
        assert_eq!(CalendarDate::from(&zoned), cal_date);

        assert_eq!(Weekday::from(jiff::civil::Weekday::Tuesday), Weekday::Tue);
        assert_eq!(
            jiff::civil::Weekday::from(Weekday::Sun),
            jiff::civil::Weekday::Sunday
        );

        assert_eq!(cal_date.iso_week(), (2026, 50));
        assert!(CalendarDate::parse_iso("2026-12-08T01:00:00").is_none());

        // Sanity-check both local and UTC today clocks produce valid dates with bounded difference.
        let local_today = CalendarDate::today();
        let utc_today = CalendarDate::today_utc();
        assert!((local_today.days_since_epoch() - utc_today.days_since_epoch()).abs() <= 1);
    }
}
