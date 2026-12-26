use chrono::{Datelike, Duration, NaiveDate, Weekday};

const DAYS_PER_WEEK: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CalendarWeek {
    start: NaiveDate,
}

impl CalendarWeek {
    pub(crate) fn containing(date: NaiveDate) -> Self {
        Self {
            start: date.week(Weekday::Mon).first_day(),
        }
    }

    pub(crate) fn start(self) -> NaiveDate {
        self.start
    }

    pub(crate) fn end(self) -> NaiveDate {
        self.start.week(Weekday::Mon).last_day()
    }

    pub(crate) fn dates(self) -> impl Iterator<Item = NaiveDate> {
        self.start.iter_days().take(DAYS_PER_WEEK)
    }

    pub(crate) fn contains(self, date: NaiveDate) -> bool {
        (self.start()..=self.end()).contains(&date)
    }

    pub(crate) fn shifted(self, weeks: i64) -> Self {
        Self {
            start: self.start + Duration::weeks(weeks),
        }
    }

    pub(crate) fn label(self) -> String {
        let thursday =
            self.start + Duration::days(i64::from(Weekday::Thu.days_since(Weekday::Mon)));
        let week_number = thursday.day0() / DAYS_PER_WEEK as u32 + 1;

        format!(
            "{}년 {}월 {}주차",
            thursday.year(),
            thursday.month(),
            week_number
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn thursday_decides_the_month_and_first_week() {
        assert_eq!(
            CalendarWeek::containing(date(2026, 8, 30)).label(),
            "2026년 8월 4주차"
        );
        assert_eq!(
            CalendarWeek::containing(date(2026, 8, 31)).label(),
            "2026년 9월 1주차"
        );
    }

    #[test]
    fn week_runs_from_monday_through_sunday() {
        let week = CalendarWeek::containing(date(2026, 9, 6));

        assert_eq!(week.start(), date(2026, 8, 31));
        assert_eq!(week.end(), date(2026, 9, 6));
        assert_eq!(week.dates().count(), 7);
        assert_eq!(week.dates().last(), Some(date(2026, 9, 6)));
        assert!(week.contains(date(2026, 9, 3)));
        assert!(!week.contains(date(2026, 9, 7)));
        assert_eq!(week.shifted(-1).start(), date(2026, 8, 24));
    }

    #[test]
    fn week_number_counts_thursdays_within_the_month() {
        let labels = [
            (date(2026, 1, 1), "2026년 1월 1주차"),
            (date(2025, 12, 29), "2026년 1월 1주차"),
            (date(2026, 1, 31), "2026년 1월 5주차"),
            (date(2026, 2, 1), "2026년 1월 5주차"),
            (date(2026, 2, 2), "2026년 2월 1주차"),
            (date(2024, 2, 29), "2024년 2월 5주차"),
        ];
        for (day, label) in labels {
            assert_eq!(CalendarWeek::containing(day).label(), label, "{day}");
        }
    }
}
