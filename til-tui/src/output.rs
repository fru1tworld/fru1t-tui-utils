use chrono::NaiveDate;

use crate::domain::{DateGroup, TilEntry};

pub(crate) fn format_day_as_markdown(date: NaiveDate, entries: &[TilEntry]) -> String {
    let mut out = format!("- {date}\n");
    if entries.is_empty() {
        out.push_str("  - (기록 없음)\n");
        return out;
    }

    for entry in entries {
        let mut lines = entry.content.lines();
        let first = lines.next().unwrap_or("");
        let first = first.strip_prefix("- ").unwrap_or(first);
        out.push_str("  - ");
        out.push_str(first);
        out.push('\n');
        for line in lines {
            out.push_str("    ");
            out.push_str(line.trim_end_matches('\r'));
            out.push('\n');
        }
    }
    out
}

/// 여러 날을 하루 출력 형식 그대로 날짜순으로 이어 붙인다. 기록이 없는 날은 건너뛴다.
pub(crate) fn format_days_as_markdown(groups: &[DateGroup]) -> String {
    groups
        .iter()
        .filter(|group| !group.entries.is_empty())
        .map(|group| format_day_as_markdown(group.date, &group.entries))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::EntryId;

    #[test]
    fn day_is_formatted_as_a_nested_markdown_list() {
        let date = NaiveDate::from_ymd_opt(2026, 8, 31).unwrap();
        let entries = vec![
            TilEntry {
                id: EntryId(1),
                content: "첫 줄".into(),
                recorded_at: 0,
            },
            TilEntry {
                id: EntryId(2),
                content: "둘째 기록\n세부 내용\n- 확인할 점".into(),
                recorded_at: 60,
            },
        ];

        assert_eq!(
            format_day_as_markdown(date, &entries),
            concat!(
                "- 2026-08-31\n",
                "  - 첫 줄\n",
                "  - 둘째 기록\n",
                "    세부 내용\n",
                "    - 확인할 점\n",
            )
        );
    }

    #[test]
    fn days_are_joined_under_their_own_date_and_empty_days_are_skipped() {
        let entry = |id, content: &str| TilEntry {
            id: EntryId(id),
            content: content.into(),
            recorded_at: 0,
        };
        let group = |day, entries| DateGroup {
            date: NaiveDate::from_ymd_opt(2026, 9, day).unwrap(),
            entries,
        };
        let groups = [
            group(1, vec![entry(1, "월요일 기록")]),
            group(2, Vec::new()),
            group(
                3,
                vec![entry(2, "수요일 기록\n이어지는 줄"), entry(3, "둘째")],
            ),
        ];

        assert_eq!(
            format_days_as_markdown(&groups),
            concat!(
                "- 2026-09-01\n",
                "  - 월요일 기록\n",
                "- 2026-09-03\n",
                "  - 수요일 기록\n",
                "    이어지는 줄\n",
                "  - 둘째\n",
            )
        );
        assert_eq!(format_days_as_markdown(&[group(4, Vec::new())]), "");
    }
}
