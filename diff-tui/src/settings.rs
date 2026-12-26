use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use rusqlite::Connection;
use tui_kit::{appearance, sqlite};

use crate::{
    app::{ReviewChange, ReviewScope},
    appearance::Appearance,
};

const MIGRATIONS: &[sqlite::Migration] = &[sqlite::create_settings_table, create_reviewed_files];

pub struct Settings {
    connection: Connection,
}

impl Settings {
    pub fn open_default() -> Result<Self> {
        let path = sqlite::database_path("DIFF_TUI_DB", "diff-tui", "settings.db");
        sqlite::create_parent_dir(&path)
            .with_context(|| format!("설정 디렉터리를 만들 수 없습니다: {}", path.display()))?;
        Self::open(&path).with_context(|| format!("설정을 열 수 없습니다: {}", path.display()))
    }

    pub(crate) fn open(path: &Path) -> Result<Self> {
        Self::from_connection(Connection::open(path)?)
    }

    fn from_connection(connection: Connection) -> Result<Self> {
        sqlite::configure(&connection)?;
        sqlite::migrate(&connection, MIGRATIONS)?;
        Ok(Self { connection })
    }

    #[cfg(test)]
    fn in_memory() -> Self {
        Self::from_connection(Connection::open_in_memory().unwrap()).unwrap()
    }

    pub fn appearance(&self) -> Result<Option<Appearance>> {
        Ok(appearance::load(&self.connection)?)
    }

    pub fn save_appearance(&self, appearance: Appearance) -> Result<()> {
        Ok(appearance::save(&self.connection, appearance)?)
    }

    /// 한 저장소의 한 비교에서 리뷰 완료로 표시한 경로와 그때의 내용 식별자.
    pub fn reviews(&self, scope: &ReviewScope) -> Result<HashMap<PathBuf, String>> {
        let mut statement = self.connection.prepare(
            "SELECT path, content_id FROM reviewed_files WHERE repo = ?1 AND comparison = ?2",
        )?;
        let rows = statement.query_map([&scope.repo, &scope.comparison], |row| {
            Ok((PathBuf::from(row.get::<_, String>(0)?), row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_review(&self, scope: &ReviewScope, change: &ReviewChange) -> Result<()> {
        let path = change.path.to_string_lossy();
        match &change.content_id {
            Some(content_id) => self.connection.execute(
                "INSERT INTO reviewed_files (repo, comparison, path, content_id)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(repo, comparison, path)
                 DO UPDATE SET content_id = excluded.content_id",
                [&scope.repo, &scope.comparison, path.as_ref(), content_id],
            )?,
            None => self.connection.execute(
                "DELETE FROM reviewed_files WHERE repo = ?1 AND comparison = ?2 AND path = ?3",
                [&scope.repo, &scope.comparison, path.as_ref()],
            )?,
        };
        Ok(())
    }
}

fn create_reviewed_files(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "CREATE TABLE reviewed_files (
            repo        TEXT NOT NULL,
            comparison  TEXT NOT NULL,
            path        TEXT NOT NULL,
            content_id  TEXT NOT NULL,
            PRIMARY KEY (repo, comparison, path)
        ) WITHOUT ROWID;",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_round_trips_and_overwrites() {
        let settings = Settings::in_memory();
        assert_eq!(settings.appearance().unwrap(), None);
        settings.save_appearance(Appearance::Light).unwrap();
        assert_eq!(settings.appearance().unwrap(), Some(Appearance::Light));
        settings.save_appearance(Appearance::Dark).unwrap();
        assert_eq!(settings.appearance().unwrap(), Some(Appearance::Dark));
    }

    fn scope(repo: &str, comparison: &str) -> ReviewScope {
        ReviewScope {
            repo: repo.into(),
            comparison: comparison.into(),
        }
    }

    fn mark(path: &str, content_id: Option<&str>) -> ReviewChange {
        ReviewChange {
            path: path.into(),
            content_id: content_id.map(str::to_owned),
        }
    }

    #[test]
    fn reviews_are_kept_per_repository_and_comparison() {
        let settings = Settings::in_memory();
        let working = scope("/repo", "working");
        settings
            .save_review(&working, &mark("src/a.rs", Some("first")))
            .unwrap();
        settings
            .save_review(&working, &mark("src/a.rs", Some("second")))
            .unwrap();
        settings
            .save_review(&working, &mark("src/b.rs", Some("other")))
            .unwrap();
        let marks = settings.reviews(&working).unwrap();
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[Path::new("src/a.rs")], "second");
        assert!(
            settings
                .reviews(&scope("/repo", "staged"))
                .unwrap()
                .is_empty()
        );
        assert!(
            settings
                .reviews(&scope("/other", "working"))
                .unwrap()
                .is_empty()
        );
        settings
            .save_review(&working, &mark("src/a.rs", None))
            .unwrap();
        let marks = settings.reviews(&working).unwrap();
        assert_eq!(marks.keys().collect::<Vec<_>>(), [Path::new("src/b.rs")]);
    }

    #[test]
    fn database_from_before_reviews_opens_and_keeps_its_theme() {
        fn create_settings(connection: &Connection) -> rusqlite::Result<()> {
            connection.execute_batch(
                "CREATE TABLE settings (
                    key    TEXT PRIMARY KEY,
                    value  TEXT NOT NULL
                );",
            )
        }

        let connection = Connection::open_in_memory().unwrap();
        sqlite::migrate(&connection, &[create_settings]).unwrap();
        connection
            .execute(
                "INSERT INTO settings (key, value) VALUES ('appearance', 'dark')",
                [],
            )
            .unwrap();
        let settings = Settings::from_connection(connection).unwrap();
        assert_eq!(settings.appearance().unwrap(), Some(Appearance::Dark));
        assert!(
            settings
                .reviews(&scope("/repo", "working"))
                .unwrap()
                .is_empty()
        );
    }
}
