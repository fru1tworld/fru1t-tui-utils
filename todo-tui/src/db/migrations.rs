use rusqlite::{Connection, Result};
use tui_kit::sqlite;

pub(super) const MIGRATIONS: &[sqlite::Migration] = &[
    migrate_v1,
    migrate_v2,
    migrate_v3,
    sqlite::create_settings_table,
];

fn migrate_v1(conn: &Connection) -> Result<()> {
    let has_table: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'todos')",
        [],
        |row| row.get(0),
    )?;

    if has_table {
        add_missing_legacy_columns(conn)?;
    }

    conn.execute_batch(
        "CREATE TABLE todos_v1 (
            id         INTEGER PRIMARY KEY AUTOINCREMENT,
            text       TEXT    NOT NULL,
            created_at INTEGER NOT NULL,
            due_at     INTEGER,
            done       INTEGER NOT NULL DEFAULT 0,
            position   INTEGER NOT NULL DEFAULT 0,
            parent_id  INTEGER REFERENCES todos_v1(id) ON DELETE CASCADE,
            collapsed  INTEGER NOT NULL DEFAULT 0
        )",
    )?;
    if has_table {
        conn.execute_batch(
            "INSERT INTO todos_v1 (id, text, created_at, due_at, done, position, parent_id, collapsed)
             SELECT id, text, created_at, due_at, done, position, parent_id, collapsed FROM todos;
             DROP TABLE todos;",
        )?;
    }
    conn.execute("ALTER TABLE todos_v1 RENAME TO todos", [])?;
    Ok(())
}

/// Brings a pre-versioning `todos` table up to the column set that `migrate_v1` copies.
fn add_missing_legacy_columns(conn: &Connection) -> Result<()> {
    const LEGACY_COLUMNS: [(&str, &str); 4] = [
        ("due_at", "ALTER TABLE todos ADD COLUMN due_at INTEGER"),
        (
            "position",
            "ALTER TABLE todos ADD COLUMN position INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "parent_id",
            "ALTER TABLE todos ADD COLUMN parent_id INTEGER",
        ),
        (
            "collapsed",
            "ALTER TABLE todos ADD COLUMN collapsed INTEGER NOT NULL DEFAULT 0",
        ),
    ];

    let existing = column_names(conn)?;
    for (column, ddl) in LEGACY_COLUMNS {
        if existing.iter().any(|name| name == column) {
            continue;
        }
        conn.execute(ddl, [])?;
        if column == "position" {
            conn.execute("UPDATE todos SET position = id", [])?;
        }
    }
    Ok(())
}

fn migrate_v2(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE projects (
            id       INTEGER PRIMARY KEY AUTOINCREMENT,
            name     TEXT    NOT NULL,
            position INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO projects (name, position) VALUES ('기본', 1);
        CREATE TABLE todos_v2 (
            id         INTEGER PRIMARY KEY AUTOINCREMENT,
            text       TEXT    NOT NULL,
            created_at INTEGER NOT NULL,
            due_at     INTEGER,
            done       INTEGER NOT NULL DEFAULT 0,
            position   INTEGER NOT NULL DEFAULT 0,
            parent_id  INTEGER REFERENCES todos_v2(id) ON DELETE CASCADE,
            collapsed  INTEGER NOT NULL DEFAULT 0,
            project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE
        );
        INSERT INTO todos_v2 (id, text, created_at, due_at, done, position, parent_id, collapsed, project_id)
            SELECT id, text, created_at, due_at, done, position, parent_id, collapsed,
                   (SELECT id FROM projects ORDER BY id LIMIT 1)
            FROM todos;
        DROP TABLE todos;
        ALTER TABLE todos_v2 RENAME TO todos;",
    )
}

fn migrate_v3(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE todos_v3 (
            id         INTEGER PRIMARY KEY AUTOINCREMENT,
            text       TEXT    NOT NULL,
            created_at INTEGER NOT NULL,
            done       INTEGER NOT NULL DEFAULT 0,
            position   INTEGER NOT NULL DEFAULT 0,
            parent_id  INTEGER REFERENCES todos_v3(id) ON DELETE CASCADE,
            collapsed  INTEGER NOT NULL DEFAULT 0,
            project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE
        );
        INSERT INTO todos_v3 (id, text, created_at, done, position, parent_id, collapsed, project_id)
            SELECT id, text, created_at, done, position, parent_id, collapsed, project_id
            FROM todos;
        DROP TABLE todos;
        ALTER TABLE todos_v3 RENAME TO todos;",
    )
}

pub(super) fn column_names(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("PRAGMA table_info(todos)")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    rows.collect()
}
