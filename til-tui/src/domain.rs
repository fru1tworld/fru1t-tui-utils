use std::fmt;

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime};
use serde::Serialize;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub(crate) struct EntryId(pub(crate) i64);

impl fmt::Display for EntryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct TilEntry {
    pub(crate) id: EntryId,
    pub(crate) content: String,
    #[serde(serialize_with = "serialize_recorded_at")]
    pub(crate) recorded_at: i64,
}

impl TilEntry {
    pub(crate) fn time_label(&self) -> String {
        format_local_timestamp(self.recorded_at, "%H:%M")
    }

    pub(crate) fn date_time_label(&self) -> String {
        format_local_timestamp(self.recorded_at, "%Y-%m-%d %H:%M")
    }

    pub(crate) fn recorded_date(&self) -> Option<NaiveDate> {
        local_date_time(self.recorded_at).map(|date_time| date_time.date_naive())
    }

    pub(crate) fn recorded_time(&self) -> Option<NaiveTime> {
        local_date_time(self.recorded_at).map(|date_time| date_time.time())
    }
}

/// 하루와 그날의 기록.
pub(crate) struct DateGroup {
    pub(crate) date: NaiveDate,
    pub(crate) entries: Vec<TilEntry>,
}

/// 기록 시각순으로 정렬된 기록을 날짜별로 묶는다. 기록이 없는 날짜는 만들지 않는다.
pub(crate) fn group_by_date(entries: Vec<TilEntry>) -> Result<Vec<DateGroup>> {
    let mut groups: Vec<DateGroup> = Vec::new();
    for entry in entries {
        let date = entry
            .recorded_date()
            .ok_or(Error::UnrepresentableRecordedAt(entry.id))?;
        match groups.last_mut() {
            Some(group) if group.date == date => group.entries.push(entry),
            _ => groups.push(DateGroup {
                date,
                entries: vec![entry],
            }),
        }
    }
    Ok(groups)
}

pub(crate) fn today() -> NaiveDate {
    Local::now().date_naive()
}

pub(crate) fn parse_date(input: &str) -> Result<NaiveDate> {
    match input.trim().to_lowercase().as_str() {
        "today" | "오늘" => Ok(today()),
        "yesterday" | "어제" => Ok(today() - Duration::days(1)),
        value => NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| {
            Error::InvalidInput("날짜는 today, yesterday 또는 YYYY-MM-DD로 입력하세요".into())
        }),
    }
}

pub(crate) fn validate_content(content: &str) -> Result<&str> {
    let content = content.trim();
    if content.is_empty() {
        return Err(Error::InvalidInput(
            "기록 내용은 비워 둘 수 없습니다".into(),
        ));
    }
    Ok(content)
}

fn serialize_recorded_at<S>(timestamp: &i64, serializer: S) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(&format_local_timestamp(*timestamp, "%Y-%m-%dT%H:%M:%S%:z"))
}

fn local_date_time(timestamp: i64) -> Option<DateTime<Local>> {
    DateTime::from_timestamp(timestamp, 0).map(|date_time| date_time.with_timezone(&Local))
}

fn format_local_timestamp(timestamp: i64, format: &str) -> String {
    local_date_time(timestamp)
        .map(|date_time| date_time.format(format).to_string())
        .unwrap_or_else(|| "?".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_accept_relative_words_and_iso_format() {
        assert_eq!(parse_date("Today").unwrap(), today());
        assert_eq!(parse_date("어제").unwrap(), today() - Duration::days(1));
        assert_eq!(
            parse_date(" 2026-08-31 ").unwrap(),
            NaiveDate::from_ymd_opt(2026, 8, 31).unwrap()
        );
        assert!(matches!(parse_date("8/31"), Err(Error::InvalidInput(_))));
    }

    #[test]
    fn grouping_keeps_date_order_and_skips_days_without_entries() {
        let noon = |day| {
            NaiveDate::from_ymd_opt(2026, 9, day)
                .unwrap()
                .and_hms_opt(12, 0, 0)
                .unwrap()
                .and_local_timezone(Local)
                .unwrap()
                .timestamp()
        };
        let entry = |id, recorded_at| TilEntry {
            id: EntryId(id),
            content: format!("기록 {id}"),
            recorded_at,
        };

        let groups = group_by_date(vec![
            entry(1, noon(1)),
            entry(2, noon(1) + 60),
            entry(3, noon(3)),
        ])
        .unwrap();

        let summary = groups
            .iter()
            .map(|group| (group.date.to_string(), group.entries.len()))
            .collect::<Vec<_>>();
        assert_eq!(
            summary,
            [("2026-09-01".to_owned(), 2), ("2026-09-03".to_owned(), 1)]
        );
    }

    #[test]
    fn content_validation_trims_boundaries() {
        assert_eq!(validate_content("  배운 내용  ").unwrap(), "배운 내용");
    }
}
