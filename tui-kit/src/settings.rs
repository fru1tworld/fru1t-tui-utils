//! Standalone settings database for apps that keep no other data in SQLite.

use std::io;
use std::path::Path;

use rusqlite::Connection;

use crate::appearance::{self, Appearance};
use crate::sqlite;

const FILE_NAME: &str = "settings.db";
const MIGRATIONS: &[sqlite::Migration] = &[sqlite::create_settings_table];

/// Key-value settings kept in a small SQLite file of their own.
pub struct Settings {
    connection: Connection,
}

impl Settings {
    /// Opens `$env_var` when set, otherwise `<data dir>/<app>/settings.db`, creating it if needed.
    pub fn open_default(env_var: &str, app: &str) -> io::Result<Self> {
        Self::open(&sqlite::database_path(env_var, app, FILE_NAME))
    }

    /// Opens the settings file at `path`, creating it and its parent directory if needed.
    pub fn open(path: &Path) -> io::Result<Self> {
        sqlite::create_parent_dir(path)?;
        Connection::open(path)
            .and_then(Self::from_connection)
            .map_err(io::Error::other)
    }

    /// Settings that live only as long as the value, for tests.
    pub fn in_memory() -> rusqlite::Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(connection: Connection) -> rusqlite::Result<Self> {
        sqlite::configure(&connection)?;
        sqlite::migrate(&connection, MIGRATIONS)?;
        Ok(Self { connection })
    }

    /// The value saved under `key`, if any.
    pub fn get(&self, key: &str) -> rusqlite::Result<Option<String>> {
        sqlite::setting(&self.connection, key)
    }

    /// Saves `value` under `key`, replacing any earlier value.
    pub fn set(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        sqlite::set_setting(&self.connection, key, value)
    }

    /// The saved theme, or `None` when the user has not picked one.
    pub fn appearance(&self) -> rusqlite::Result<Option<Appearance>> {
        appearance::load(&self.connection)
    }

    /// Saves the theme the user picked.
    pub fn save_appearance(&self, appearance: Appearance) -> rusqlite::Result<()> {
        appearance::save(&self.connection, appearance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip_and_overwrite() {
        let settings = Settings::in_memory().unwrap();
        assert_eq!(settings.get("sort").unwrap(), None);
        settings.set("sort", "updated").unwrap();
        settings.set("sort", "created").unwrap();
        assert_eq!(settings.get("sort").unwrap().as_deref(), Some("created"));
    }

    #[test]
    fn appearance_round_trips() {
        let settings = Settings::in_memory().unwrap();
        assert_eq!(settings.appearance().unwrap(), None);
        settings.save_appearance(Appearance::Light).unwrap();
        assert_eq!(settings.appearance().unwrap(), Some(Appearance::Light));
    }

    #[test]
    fn file_is_created_with_its_directory_and_reopens() {
        let dir = std::env::temp_dir().join(format!("tui-kit-settings-{}", std::process::id()));
        let path = dir.join("nested").join(FILE_NAME);

        Settings::open(&path)
            .unwrap()
            .save_appearance(Appearance::Dark)
            .unwrap();
        let reopened = Settings::open(&path).unwrap();
        assert_eq!(reopened.appearance().unwrap(), Some(Appearance::Dark));

        drop(reopened);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
