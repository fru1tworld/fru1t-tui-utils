use std::path::Path;

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike};
use rusqlite::Connection;
use tui_kit::appearance::{self, Appearance};
use tui_kit::search::contains_ignore_case;
use tui_kit::sqlite;

use crate::domain::{EntryId, TilEntry, validate_content};
use crate::error::{Error, Result};

const MIGRATIONS: &[sqlite::Migration] = &[create_entries, create_settings];

pub(crate) struct SqliteTilRepository {
    connection: Connection,
}

impl SqliteTilRepository {
    pub(crate) fn open_default() -> Result<Self> {
        let path = sqlite::database_path("TIL_TUI_DB", "til-tui", "til.db");
        sqlite::create_parent_dir(&path)?;
        Self::open(path)
    }

    pub(crate) fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_connection(Connection::open(path)?)
    }

    fn from_connection(connection: Connection) -> Result<Self> {
        sqlite::configure(&connection)?;
        sqlite::migrate(&connection, MIGRATIONS)?;
        Ok(Self { connection })
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Self {
        Self::from_connection(Connection::open_in_memory().expect("인메모리 DB 생성"))
            .expect("인메모리 DB 마이그레이션")
    }

    pub(crate) fn data_version(&self) -> Result<i64> {
        Ok(sqlite::data_version(&self.connection)?)
    }

    pub(crate) fn appearance(&self) -> Result<Option<Appearance>> {
        Ok(appearance::load(&self.connection)?)
    }

    pub(crate) fn save_appearance(&self, appearance: Appearance) -> Result<()> {
        Ok(appearance::save(&self.connection, appearance)?)
    }

    pub(crate) fn entries_on(&self, date: NaiveDate) -> Result<Vec<TilEntry>> {
        self.entries_between(date, date)
    }

    pub(crate) fn entries_between(
        &self,
        start_date: NaiveDate,
        end_date: NaiveDate,
    ) -> Result<Vec<TilEntry>> {
        let (start_timestamp, _) = local_day_bounds(start_date)?;
        let (_, end_timestamp) = local_day_bounds(end_date)?;
        let mut statement = self.connection.prepare(
            "SELECT id, text, created_at
             FROM entries
             WHERE created_at >= ?1 AND created_at < ?2
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = statement.query_map((start_timestamp, end_timestamp), til_entry_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 본문에 `query`가 들어 있는 기록을 최신순으로 찾는다. 빈 검색어는 아무것도 찾지 않는다.
    ///
    /// SQLite `LIKE`는 ASCII 문자만 대소문자를 무시하고 `%`, `_`를 와일드카드로 읽으므로
    /// 비교는 Rust에서 한다.
    pub(crate) fn search(&self, query: &str) -> Result<Vec<TilEntry>> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = self.connection.prepare(
            "SELECT id, text, created_at
             FROM entries
             ORDER BY created_at DESC, id DESC",
        )?;
        let rows = statement.query_map([], til_entry_from_row)?;
        let mut matches = Vec::new();
        for entry in rows {
            let entry = entry?;
            if contains_ignore_case(&entry.content, query) {
                matches.push(entry);
            }
        }
        Ok(matches)
    }

    pub(crate) fn create_on(&self, date: NaiveDate, content: &str) -> Result<TilEntry> {
        let content = validate_content(content)?;
        let now = Local::now();
        let recorded_at = if date == now.date_naive() {
            now.timestamp()
        } else {
            let time = now.time().with_nanosecond(0).unwrap_or(NaiveTime::MIN);
            local_timestamp(date.and_time(time))?
        };
        self.connection.execute(
            "INSERT INTO entries (text, created_at) VALUES (?1, ?2)",
            (content, recorded_at),
        )?;
        Ok(TilEntry {
            id: EntryId(self.connection.last_insert_rowid()),
            content: content.to_owned(),
            recorded_at,
        })
    }

    pub(crate) fn restore(&self, entry: &TilEntry) -> Result<()> {
        self.connection.execute(
            "INSERT INTO entries (id, text, created_at) VALUES (?1, ?2, ?3)",
            (entry.id.0, &entry.content, entry.recorded_at),
        )?;
        Ok(())
    }

    pub(crate) fn update_content(&self, id: EntryId, content: &str) -> Result<()> {
        let content = validate_content(content)?;
        let changed_rows = self.connection.execute(
            "UPDATE entries SET text = ?1 WHERE id = ?2",
            (content, id.0),
        )?;
        ensure_entry_changed(id, changed_rows)
    }

    pub(crate) fn move_to_date(&self, id: EntryId, date: NaiveDate) -> Result<i64> {
        let entry = self.find(id)?;
        let local_time = entry.recorded_time().unwrap_or(NaiveTime::MIN);
        let moved_at = local_timestamp(date.and_time(local_time))?;
        self.set_recorded_at(id, moved_at)?;
        Ok(entry.recorded_at)
    }

    pub(crate) fn set_recorded_at(&self, id: EntryId, recorded_at: i64) -> Result<()> {
        let changed_rows = self.connection.execute(
            "UPDATE entries SET created_at = ?1 WHERE id = ?2",
            (recorded_at, id.0),
        )?;
        ensure_entry_changed(id, changed_rows)
    }

    pub(crate) fn delete(&self, id: EntryId) -> Result<TilEntry> {
        let entry = self.find(id)?;
        let changed_rows = self
            .connection
            .execute("DELETE FROM entries WHERE id = ?1", [id.0])?;
        ensure_entry_changed(id, changed_rows)?;
        Ok(entry)
    }

    pub(crate) fn find(&self, id: EntryId) -> Result<TilEntry> {
        self.connection
            .query_row(
                "SELECT id, text, created_at FROM entries WHERE id = ?1",
                [id.0],
                til_entry_from_row,
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => Error::EntryNotFound(id),
                other => Error::Db(other),
            })
    }
}

fn ensure_entry_changed(id: EntryId, changed_rows: usize) -> Result<()> {
    if changed_rows == 0 {
        return Err(Error::EntryNotFound(id));
    }
    Ok(())
}

fn til_entry_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TilEntry> {
    Ok(TilEntry {
        id: EntryId(row.get(0)?),
        content: row.get(1)?,
        recorded_at: row.get(2)?,
    })
}

fn local_timestamp(date_time: NaiveDateTime) -> Result<i64> {
    Local
        .from_local_datetime(&date_time)
        .single()
        .map(|date_time| date_time.timestamp())
        .ok_or_else(|| Error::InvalidInput("로컬 시각으로 변환할 수 없습니다".into()))
}

fn local_day_bounds(date: NaiveDate) -> Result<(i64, i64)> {
    let start = local_timestamp(date.and_time(NaiveTime::MIN))?;
    let next_date = date
        .succ_opt()
        .ok_or_else(|| Error::InvalidInput("다음 날짜를 계산할 수 없습니다".into()))?;
    let end = local_timestamp(next_date.and_time(NaiveTime::MIN))?;
    Ok((start, end))
}

fn create_entries(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "CREATE TABLE entries (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            text        TEXT    NOT NULL,
            created_at  INTEGER NOT NULL
        );
        CREATE INDEX entries_created_at_idx ON entries(created_at);",
    )
}

fn create_settings(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "CREATE TABLE settings (
            key    TEXT PRIMARY KEY,
            value  TEXT NOT NULL
        );",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository() -> SqliteTilRepository {
        SqliteTilRepository::in_memory()
    }

    #[test]
    fn create_update_move_and_delete_round_trip() {
        let repository = repository();
        let source_date = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        let target_date = NaiveDate::from_ymd_opt(2026, 8, 30).unwrap();
        let entry = repository.create_on(source_date, "새 기록").unwrap();

        repository.update_content(entry.id, "수정한 기록").unwrap();
        let original_timestamp = repository.move_to_date(entry.id, target_date).unwrap();
        assert_eq!(
            repository.entries_on(target_date).unwrap()[0].content,
            "수정한 기록"
        );

        repository
            .set_recorded_at(entry.id, original_timestamp)
            .unwrap();
        let deleted = repository.delete(entry.id).unwrap();
        assert_eq!(deleted.id, entry.id);
        repository.restore(&deleted).unwrap();
        assert!(
            repository
                .entries_on(source_date)
                .unwrap()
                .iter()
                .any(|candidate| candidate.id == entry.id)
        );
    }

    #[test]
    fn empty_content_is_rejected_at_the_repository_boundary() {
        let repository = repository();
        let date = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();

        assert!(matches!(
            repository.create_on(date, "  "),
            Err(Error::InvalidInput(_))
        ));
    }

    #[test]
    fn entries_between_returns_only_the_inclusive_date_range() {
        let repository = repository();
        let monday = NaiveDate::from_ymd_opt(2026, 8, 31).unwrap();
        let sunday = NaiveDate::from_ymd_opt(2026, 9, 6).unwrap();
        repository
            .create_on(monday - chrono::Duration::days(1), "이전 주")
            .unwrap();
        repository.create_on(monday, "월요일").unwrap();
        repository.create_on(sunday, "일요일").unwrap();
        repository
            .create_on(sunday + chrono::Duration::days(1), "다음 주")
            .unwrap();

        let entries = repository.entries_between(monday, sunday).unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.content.as_str())
                .collect::<Vec<_>>(),
            ["월요일", "일요일"]
        );
    }

    fn search_contents(repository: &SqliteTilRepository, query: &str) -> Vec<String> {
        repository
            .search(query)
            .unwrap()
            .into_iter()
            .map(|entry| entry.content)
            .collect()
    }

    #[test]
    fn search_ignores_case_beyond_ascii_and_matches_hangul() {
        let repository = repository();
        let date = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        repository.create_on(date, "ÉCOLE 메모").unwrap();
        repository.create_on(date, "SQLite WAL 모드").unwrap();
        repository.create_on(date, "서로게이트 페어").unwrap();

        assert_eq!(search_contents(&repository, "école"), ["ÉCOLE 메모"]);
        assert_eq!(
            search_contents(&repository, "sqlite wal"),
            ["SQLite WAL 모드"]
        );
        assert_eq!(
            search_contents(&repository, "게이트 페"),
            ["서로게이트 페어"]
        );
        assert!(search_contents(&repository, "없는 말").is_empty());
    }

    #[test]
    fn search_treats_like_wildcards_as_plain_text() {
        let repository = repository();
        let date = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        repository.create_on(date, "커버리지 100% 달성").unwrap();
        repository.create_on(date, "snake_case 규칙").unwrap();
        repository.create_on(date, "평범한 기록").unwrap();

        assert_eq!(search_contents(&repository, "%"), ["커버리지 100% 달성"]);
        assert_eq!(search_contents(&repository, "_"), ["snake_case 규칙"]);
        assert_eq!(
            search_contents(&repository, "0% 달"),
            ["커버리지 100% 달성"]
        );
    }

    #[test]
    fn search_spans_every_date_newest_first_and_ignores_an_empty_query() {
        let repository = repository();
        let older = NaiveDate::from_ymd_opt(2025, 1, 6).unwrap();
        let newer = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        repository.create_on(older, "락 순서 1").unwrap();
        repository.create_on(newer, "락 순서 2").unwrap();
        repository
            .create_on(newer, "락 순서 3\n둘째 줄의 데드락")
            .unwrap();

        assert_eq!(
            search_contents(&repository, "락 순서"),
            ["락 순서 3\n둘째 줄의 데드락", "락 순서 2", "락 순서 1"]
        );
        assert_eq!(search_contents(&repository, "데드락").len(), 1);
        assert!(search_contents(&repository, "").is_empty());
    }

    #[test]
    fn appearance_saved_by_an_earlier_version_is_still_read() {
        let repository = repository();
        repository
            .connection
            .execute(
                "INSERT INTO settings (key, value) VALUES ('appearance', 'light')",
                [],
            )
            .unwrap();

        assert_eq!(repository.appearance().unwrap(), Some(Appearance::Light));
    }

    #[test]
    fn appearance_round_trips_and_overwrites() {
        let repository = repository();
        assert_eq!(repository.appearance().unwrap(), None);
        repository.save_appearance(Appearance::Light).unwrap();
        assert_eq!(repository.appearance().unwrap(), Some(Appearance::Light));
        repository.save_appearance(Appearance::Dark).unwrap();
        assert_eq!(repository.appearance().unwrap(), Some(Appearance::Dark));
    }
}
