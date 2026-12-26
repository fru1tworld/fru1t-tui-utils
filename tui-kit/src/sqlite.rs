use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Result};

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// One schema step; the step at index `n` upgrades `user_version` to `n + 1`.
pub type Migration = fn(&Connection) -> Result<()>;

/// Applies the settings every app uses so the TUI and CLI can share one file.
pub fn configure(connection: &Connection) -> Result<()> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
}

/// Runs every migration newer than the database's `user_version`, each in its own transaction.
pub fn migrate(connection: &Connection, migrations: &[Migration]) -> Result<()> {
    let current: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    for (version, migration) in (1_i64..).zip(migrations) {
        if version <= current {
            continue;
        }
        let transaction = connection.unchecked_transaction()?;
        migration(&transaction)?;
        transaction.pragma_update(None, "user_version", version)?;
        transaction.commit()?;
    }
    Ok(())
}

/// Changes whenever another connection commits, which lets the TUI pick up CLI writes.
pub fn data_version(connection: &Connection) -> Result<i64> {
    connection.query_row("PRAGMA data_version", [], |row| row.get(0))
}

/// Creates the key-value `settings` table read by [`setting`] and written by [`set_setting`].
///
/// Usable as a [`Migration`] step, and safe to run when the table already exists.
pub fn create_settings_table(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS settings (
            key    TEXT PRIMARY KEY,
            value  TEXT NOT NULL
        );",
    )
}

/// The value saved under `key` in the `settings` table, if any.
pub fn setting(connection: &Connection, key: &str) -> Result<Option<String>> {
    connection
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()
}

/// Saves `value` under `key` in the `settings` table, replacing any earlier value.
pub fn set_setting(connection: &Connection, key: &str, value: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

/// `$env_var` when set, otherwise `<data dir>/<app>/<file>`.
pub fn database_path(env_var: &str, app: &str, file: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(env_var) {
        return PathBuf::from(path);
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(app)
        .join(file)
}

pub fn create_parent_dir(path: &Path) -> std::io::Result<()> {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => std::fs::create_dir_all(dir),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_table(connection: &Connection) -> Result<()> {
        connection.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY)")
    }

    fn add_column(connection: &Connection) -> Result<()> {
        connection.execute_batch("ALTER TABLE items ADD COLUMN name TEXT")
    }

    #[test]
    fn migrations_run_once_in_order() {
        let connection = Connection::open_in_memory().unwrap();
        configure(&connection).unwrap();
        migrate(&connection, &[create_table]).unwrap();
        migrate(&connection, &[create_table, add_column]).unwrap();
        migrate(&connection, &[create_table, add_column]).unwrap();

        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);
        connection
            .execute("INSERT INTO items (name) VALUES ('a')", [])
            .unwrap();
    }

    #[test]
    fn settings_round_trip_and_overwrite() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection, &[create_settings_table]).unwrap();
        create_settings_table(&connection).unwrap();

        assert_eq!(setting(&connection, "theme").unwrap(), None);
        set_setting(&connection, "theme", "dark").unwrap();
        set_setting(&connection, "theme", "light").unwrap();
        set_setting(&connection, "sort", "created").unwrap();
        assert_eq!(
            setting(&connection, "theme").unwrap().as_deref(),
            Some("light")
        );
        assert_eq!(
            setting(&connection, "sort").unwrap().as_deref(),
            Some("created")
        );
    }
}
