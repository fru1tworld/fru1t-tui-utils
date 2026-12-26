use chrono::NaiveDate;
use clap::{Parser, Subcommand};
use serde_json::json;

use crate::db::SqliteTilRepository;
use crate::domain::{DateGroup, EntryId, TilEntry, group_by_date, parse_date};
use crate::error::{Error, Result};
use crate::output;
use crate::week::CalendarWeek;

#[derive(Parser)]
#[command(name = "til-tui", about = "오늘 배운 것을 기록하는 TUI + CLI")]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// 날짜별 기록 조회
    List {
        /// today, yesterday 또는 YYYY-MM-DD
        #[arg(short, long, default_value = "today")]
        date: String,
        /// AI가 읽기 좋은 JSON 출력
        #[arg(long)]
        json: bool,
    },
    /// 기록 추가
    Add {
        /// 기록 내용
        text: String,
        /// 기록할 날짜: today, yesterday 또는 YYYY-MM-DD
        #[arg(short, long)]
        date: String,
    },
    /// 날짜별 기록을 마크다운으로 출력
    Out {
        /// today, yesterday 또는 YYYY-MM-DD
        #[arg(short, long, default_value = "today")]
        date: String,
        /// 날짜가 속한 주(월~일) 전체 출력
        #[arg(long)]
        week: bool,
        /// 기간의 첫 날짜. --to와 함께 사용
        #[arg(long, requires = "to", conflicts_with_all = ["date", "week"])]
        from: Option<String>,
        /// 기간의 마지막 날짜. --from과 함께 사용
        #[arg(long, requires = "from", conflicts_with_all = ["date", "week"])]
        to: Option<String>,
        /// AI가 읽기 좋은 JSON 출력
        #[arg(long)]
        json: bool,
    },
    /// 전체 기록에서 본문 검색
    Search {
        /// 찾을 내용. 대소문자를 구분하지 않음
        keyword: String,
        /// AI가 읽기 좋은 JSON 출력
        #[arg(long)]
        json: bool,
    },
    /// 기록 내용 수정
    Edit {
        /// 기록 ID
        id: i64,
        /// 새 내용
        text: String,
    },
    /// 기록을 다른 날짜로 이동
    Move {
        /// 기록 ID
        id: i64,
        /// 이동할 날짜: today, yesterday 또는 YYYY-MM-DD
        #[arg(short, long)]
        date: String,
    },
    /// 기록 삭제
    #[command(name = "rm")]
    Delete {
        /// 기록 ID
        id: i64,
    },
}

pub(crate) fn run(command: Command) -> anyhow::Result<()> {
    let repository = SqliteTilRepository::open_default()?;
    match command {
        Command::List { date, json } => {
            let date = parse_date(&date)?;
            let entries = repository.entries_on(date)?;
            if json {
                print_day_as_json(date, &entries)?;
            } else {
                for entry in entries {
                    println!("#{} {} {}", entry.id, entry.time_label(), entry.content);
                }
            }
        }
        Command::Add { text, date } => {
            let entry = repository.create_on(parse_date(&date)?, &text)?;
            println!("{}", entry.id);
        }
        Command::Out {
            date,
            week,
            from,
            to,
            json,
        } => match out_period(&date, week, from.as_deref(), to.as_deref())? {
            OutPeriod::Day(date) => {
                let entries = repository.entries_on(date)?;
                if json {
                    print_day_as_json(date, &entries)?;
                } else {
                    print!("{}", output::format_day_as_markdown(date, &entries));
                }
            }
            OutPeriod::Range { start, end } => {
                let groups = group_by_date(repository.entries_between(start, end)?)?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&range_json(start, end, &groups))?
                    );
                } else {
                    print!("{}", output::format_days_as_markdown(&groups));
                }
            }
        },
        Command::Search { keyword, json } => {
            let entries = repository.search(&keyword)?;
            if json {
                let found = json!({ "query": keyword, "entries": entries });
                println!("{}", serde_json::to_string_pretty(&found)?);
            } else {
                for entry in entries {
                    println!(
                        "#{} {} {}",
                        entry.id,
                        entry.date_time_label(),
                        entry.content
                    );
                }
            }
        }
        Command::Edit { id, text } => {
            repository.update_content(EntryId(id), &text)?;
        }
        Command::Move { id, date } => {
            repository.move_to_date(EntryId(id), parse_date(&date)?)?;
        }
        Command::Delete { id } => {
            repository.delete(EntryId(id))?;
        }
    }
    Ok(())
}

fn print_day_as_json(date: NaiveDate, entries: &[TilEntry]) -> serde_json::Result<()> {
    let day = json!({
        "date": date.to_string(),
        "entries": entries,
    });
    println!("{}", serde_json::to_string_pretty(&day)?);
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum OutPeriod {
    Day(NaiveDate),
    Range { start: NaiveDate, end: NaiveDate },
}

fn out_period(date: &str, week: bool, from: Option<&str>, to: Option<&str>) -> Result<OutPeriod> {
    if let (Some(from), Some(to)) = (from, to) {
        let (start, end) = (parse_date(from)?, parse_date(to)?);
        if start > end {
            return Err(Error::InvalidInput(
                "--from 날짜는 --to 날짜보다 늦을 수 없습니다".into(),
            ));
        }
        return Ok(OutPeriod::Range { start, end });
    }
    let date = parse_date(date)?;
    if !week {
        return Ok(OutPeriod::Day(date));
    }
    let week = CalendarWeek::containing(date);
    Ok(OutPeriod::Range {
        start: week.start(),
        end: week.end(),
    })
}

fn range_json(start: NaiveDate, end: NaiveDate, groups: &[DateGroup]) -> serde_json::Value {
    let days = groups
        .iter()
        .map(|group| json!({ "date": group.date.to_string(), "entries": group.entries }))
        .collect::<Vec<_>>();
    json!({
        "from": start.to_string(),
        "to": end.to_string(),
        "days": days,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::today;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    fn parse(args: &[&str]) -> std::result::Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once(&"til-tui").chain(args))
    }

    #[test]
    fn out_defaults_to_a_single_day() {
        assert_eq!(
            out_period("2026-09-02", false, None, None).unwrap(),
            OutPeriod::Day(date(2026, 9, 2))
        );
        assert_eq!(
            out_period("today", false, None, None).unwrap(),
            OutPeriod::Day(today())
        );
    }

    #[test]
    fn out_week_covers_monday_through_sunday_of_the_date() {
        assert_eq!(
            out_period("2026-09-02", true, None, None).unwrap(),
            OutPeriod::Range {
                start: date(2026, 8, 31),
                end: date(2026, 9, 6),
            }
        );
    }

    #[test]
    fn out_range_is_inclusive_and_rejects_a_reversed_range() {
        assert_eq!(
            out_period("today", false, Some("2026-08-01"), Some("2026-08-31")).unwrap(),
            OutPeriod::Range {
                start: date(2026, 8, 1),
                end: date(2026, 8, 31),
            }
        );
        assert!(matches!(
            out_period("today", false, Some("2026-09-02"), Some("2026-09-01")),
            Err(Error::InvalidInput(_))
        ));
    }

    #[test]
    fn out_range_flags_must_come_together_and_exclude_date_and_week() {
        assert!(parse(&["out"]).is_ok());
        assert!(parse(&["out", "--date", "yesterday", "--week", "--json"]).is_ok());
        assert!(parse(&["out", "--from", "2026-08-01", "--to", "2026-08-31"]).is_ok());
        assert!(parse(&["out", "--from", "2026-08-01"]).is_err());
        assert!(parse(&["out", "--to", "2026-08-31"]).is_err());
        assert!(
            parse(&[
                "out",
                "--from",
                "2026-08-01",
                "--to",
                "2026-08-31",
                "--week"
            ])
            .is_err()
        );
        assert!(
            parse(&[
                "out",
                "--from",
                "2026-08-01",
                "--to",
                "2026-08-31",
                "-d",
                "today"
            ])
            .is_err()
        );
    }

    #[test]
    fn search_takes_a_keyword_and_an_optional_json_flag() {
        let Some(Command::Search { keyword, json }) =
            parse(&["search", "서로게이트", "--json"]).unwrap().command
        else {
            panic!("search 서브커맨드로 해석되어야 한다");
        };
        assert_eq!(keyword, "서로게이트");
        assert!(json);
        assert!(parse(&["search"]).is_err());
    }

    #[test]
    fn range_json_lists_each_recorded_day_with_its_entries() {
        let groups = [DateGroup {
            date: date(2026, 9, 1),
            entries: vec![TilEntry {
                id: EntryId(7),
                content: "기록".into(),
                recorded_at: 0,
            }],
        }];

        let value = range_json(date(2026, 8, 31), date(2026, 9, 6), &groups);

        assert_eq!(value["from"], "2026-08-31");
        assert_eq!(value["to"], "2026-09-06");
        assert_eq!(value["days"][0]["date"], "2026-09-01");
        assert_eq!(value["days"][0]["entries"][0]["id"], 7);
        assert_eq!(value["days"][0]["entries"][0]["content"], "기록");
    }
}
