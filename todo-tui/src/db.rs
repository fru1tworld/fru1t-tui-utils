mod migrations;
#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::Context;
use chrono::Local;
use rusqlite::types::ToSql;
use rusqlite::{Connection, Result, TransactionBehavior};
use tui_kit::appearance::{self, Appearance};
use tui_kit::sqlite;

use self::migrations::MIGRATIONS;
use crate::domain::{Project, ProjectId, Todo, TodoId, project_name, todo_text};
use crate::error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParentCompletion {
    Reopen,
    Keep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RestoreOutcome {
    Restored,
    ChangedExternally,
}

const TODO_COLS: &str = "id, text, created_at, done, position, parent_id, collapsed, project_id";
const SET_TODO_POSITION: &str = "UPDATE todos SET position = ?1 WHERE id = ?2";
const SET_PROJECT_POSITION: &str = "UPDATE projects SET position = ?1 WHERE id = ?2";
const HIDE_DONE_KEY: &str = "hide_done";
const SETTING_ON: &str = "1";
const SETTING_OFF: &str = "0";

fn project_from_row(row: &rusqlite::Row) -> Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        position: row.get(2)?,
    })
}

fn todo_from_row(row: &rusqlite::Row) -> Result<Todo> {
    Ok(Todo {
        id: row.get(0)?,
        text: row.get(1)?,
        created_at: row.get(2)?,
        done: row.get(3)?,
        position: row.get(4)?,
        parent_id: row.get(5)?,
        collapsed: row.get(6)?,
        project_id: row.get(7)?,
    })
}

pub(crate) struct Store {
    conn: Connection,
}

impl Store {
    pub(crate) fn open_default() -> anyhow::Result<Self> {
        let path = sqlite::database_path("TODO_TUI_DB", "todo-tui", "todos.db");
        sqlite::create_parent_dir(&path)
            .with_context(|| format!("데이터 디렉터리를 만들 수 없습니다: {}", path.display()))?;
        Self::open(&path).with_context(|| format!("DB를 열 수 없습니다: {}", path.display()))
    }

    pub(crate) fn open(path: &Path) -> Result<Self> {
        Self::from_connection(Connection::open(path)?)
    }

    fn from_connection(mut conn: Connection) -> Result<Self> {
        conn.set_transaction_behavior(TransactionBehavior::Immediate);
        sqlite::configure(&conn)?;
        sqlite::migrate(&conn, MIGRATIONS)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        Ok(Self { conn })
    }

    pub(crate) fn data_version(&self) -> Result<i64> {
        sqlite::data_version(&self.conn)
    }

    pub(crate) fn appearance(&self) -> Result<Option<Appearance>> {
        appearance::load(&self.conn)
    }

    pub(crate) fn save_appearance(&self, appearance: Appearance) -> Result<()> {
        appearance::save(&self.conn, appearance)
    }

    pub(crate) fn hides_done(&self) -> Result<bool> {
        let saved = sqlite::setting(&self.conn, HIDE_DONE_KEY)?;
        Ok(saved.as_deref() == Some(SETTING_ON))
    }

    pub(crate) fn set_hides_done(&self, hides_done: bool) -> Result<()> {
        let value = if hides_done { SETTING_ON } else { SETTING_OFF };
        sqlite::set_setting(&self.conn, HIDE_DONE_KEY, value)
    }

    pub(crate) fn list_projects(&self) -> Result<Vec<Project>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, position FROM projects ORDER BY position ASC, id ASC")?;
        let rows = stmt.query_map([], project_from_row)?;
        rows.collect()
    }

    pub(crate) fn add_project(&self, name: &str) -> error::Result<ProjectId> {
        let name = project_name(name)?;
        let position: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(position), 0) + 1 FROM projects",
            [],
            |row| row.get(0),
        )?;
        self.conn.execute(
            "INSERT INTO projects (name, position) VALUES (?1, ?2)",
            (name, position),
        )?;
        Ok(ProjectId(self.conn.last_insert_rowid()))
    }

    pub(crate) fn set_project_positions(&self, order: &[ProjectId]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        renumber(&tx, SET_PROJECT_POSITION, order)?;
        tx.commit()
    }

    pub(crate) fn rename_project(&self, id: ProjectId, name: &str) -> error::Result<()> {
        let name = project_name(name)?;
        let changed_rows = self
            .conn
            .execute("UPDATE projects SET name = ?1 WHERE id = ?2", (name, id))?;
        Ok(ensure_row_changed(changed_rows)?)
    }

    pub(crate) fn delete_project(&self, id: ProjectId) -> Result<()> {
        let changed_rows = self
            .conn
            .execute("DELETE FROM projects WHERE id = ?1", [id])?;
        ensure_row_changed(changed_rows)
    }

    pub(crate) fn list_todos(&self, project_id: ProjectId) -> Result<Vec<Todo>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {TODO_COLS} FROM todos WHERE project_id = ?1
             ORDER BY done ASC, position ASC, id ASC"
        ))?;
        let rows = stmt.query_map([project_id], todo_from_row)?;
        let flat: Vec<Todo> = rows.collect::<Result<_>>()?;

        let mut nested = Vec::with_capacity(flat.len());
        push_nested(&flat, None, &mut nested);
        Ok(nested)
    }

    pub(crate) fn list_all_todos(&self) -> Result<Vec<Todo>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {TODO_COLS} FROM todos ORDER BY id ASC"))?;
        let rows = stmt.query_map([], todo_from_row)?;
        rows.collect()
    }

    pub(crate) fn restore_if_unchanged(
        &self,
        projects: &[Project],
        todos: &[Todo],
        expected_data_version: i64,
    ) -> Result<RestoreOutcome> {
        let tx = self.conn.unchecked_transaction()?;
        if sqlite::data_version(&tx)? != expected_data_version {
            return Ok(RestoreOutcome::ChangedExternally);
        }
        tx.pragma_update(None, "defer_foreign_keys", true)?;
        tx.execute("DELETE FROM todos", [])?;
        tx.execute("DELETE FROM projects", [])?;
        insert_projects(&tx, projects)?;
        insert_todos(&tx, todos)?;
        tx.commit()?;
        Ok(RestoreOutcome::Restored)
    }

    pub(crate) fn add_todo(
        &self,
        text: &str,
        parent_id: Option<TodoId>,
        project_id: ProjectId,
    ) -> error::Result<TodoId> {
        let text = todo_text(text)?;
        let tx = self.conn.unchecked_transaction()?;
        let id = insert_todo(&tx, text, parent_id, project_id)?;
        tx.commit()?;
        Ok(id)
    }

    pub(crate) fn add_subtask(&self, text: &str, parent_id: TodoId) -> error::Result<TodoId> {
        let text = todo_text(text)?;
        let tx = self.conn.unchecked_transaction()?;
        let project_id: ProjectId = tx.query_row(
            "SELECT project_id FROM todos WHERE id = ?1",
            [parent_id],
            |row| row.get(0),
        )?;
        let id = insert_todo(&tx, text, Some(parent_id), project_id)?;
        ensure_row_changed(tx.execute(
            "UPDATE todos SET done = 0, collapsed = 0 WHERE id = ?1",
            [parent_id],
        )?)?;
        tx.commit()?;
        Ok(id)
    }

    pub(crate) fn update_todo_text(&self, id: TodoId, text: &str) -> error::Result<()> {
        let text = todo_text(text)?;
        let changed_rows = self
            .conn
            .execute("UPDATE todos SET text = ?1 WHERE id = ?2", (text, id))?;
        Ok(ensure_row_changed(changed_rows)?)
    }

    pub(crate) fn set_done_many(&self, updates: &[(TodoId, bool)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE todos SET done = ?1 WHERE id = ?2")?;
            for &(id, done) in updates {
                ensure_row_changed(stmt.execute((done, id))?)?;
            }
        }
        tx.commit()
    }

    pub(crate) fn indent(
        &self,
        id: TodoId,
        parent: TodoId,
        parent_completion: ParentCompletion,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let position = next_todo_position(&tx)?;
        ensure_row_changed(tx.execute(
            "UPDATE todos SET parent_id = ?1, position = ?2 WHERE id = ?3",
            (parent, position, id),
        )?)?;
        ensure_row_changed(tx.execute("UPDATE todos SET collapsed = 0 WHERE id = ?1", [parent])?)?;
        if parent_completion == ParentCompletion::Reopen {
            ensure_row_changed(tx.execute("UPDATE todos SET done = 0 WHERE id = ?1", [parent])?)?;
        }
        tx.commit()
    }

    pub(crate) fn set_todo_positions(&self, order: &[TodoId]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        renumber(&tx, SET_TODO_POSITION, order)?;
        tx.commit()
    }

    pub(crate) fn move_to_project(
        &self,
        root: TodoId,
        subtree: &[TodoId],
        project_id: ProjectId,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let position = next_todo_position(&tx)?;
        {
            let mut stmt = tx.prepare("UPDATE todos SET project_id = ?1 WHERE id = ?2")?;
            for id in subtree {
                ensure_row_changed(stmt.execute((project_id, id))?)?;
            }
        }
        ensure_row_changed(tx.execute(
            "UPDATE todos SET parent_id = NULL, position = ?1 WHERE id = ?2",
            (position, root),
        )?)?;
        tx.commit()
    }

    pub(crate) fn outdent(
        &self,
        id: TodoId,
        new_parent: Option<TodoId>,
        sibling_order: &[TodoId],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        ensure_row_changed(tx.execute(
            "UPDATE todos SET parent_id = ?1 WHERE id = ?2",
            (new_parent, id),
        )?)?;
        renumber(&tx, SET_TODO_POSITION, sibling_order)?;
        tx.commit()
    }

    pub(crate) fn set_collapsed(&self, id: TodoId, collapsed: bool) -> Result<()> {
        let changed_rows = self.conn.execute(
            "UPDATE todos SET collapsed = ?1 WHERE id = ?2",
            (collapsed, id),
        )?;
        ensure_row_changed(changed_rows)
    }

    pub(crate) fn delete_todo(&self, id: TodoId) -> Result<()> {
        let changed_rows = self.conn.execute("DELETE FROM todos WHERE id = ?1", [id])?;
        ensure_row_changed(changed_rows)
    }
}

/// Appends the children of `parent` depth-first, so every to-do is followed by its own subtree.
fn push_nested(flat: &[Todo], parent: Option<TodoId>, nested: &mut Vec<Todo>) {
    for todo in flat.iter().filter(|todo| todo.parent_id == parent) {
        nested.push(todo.clone());
        push_nested(flat, Some(todo.id), nested);
    }
}

fn insert_projects(conn: &Connection, projects: &[Project]) -> Result<()> {
    let mut stmt = conn.prepare("INSERT INTO projects (id, name, position) VALUES (?1, ?2, ?3)")?;
    for project in projects {
        stmt.execute((project.id, &project.name, project.position))?;
    }
    Ok(())
}

fn insert_todos(conn: &Connection, todos: &[Todo]) -> Result<()> {
    let mut stmt = conn.prepare(&format!(
        "INSERT INTO todos ({TODO_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
    ))?;
    for todo in todos {
        stmt.execute((
            todo.id,
            &todo.text,
            todo.created_at,
            todo.done,
            todo.position,
            todo.parent_id,
            todo.collapsed,
            todo.project_id,
        ))?;
    }
    Ok(())
}

fn renumber(conn: &Connection, sql: &str, order: &[impl ToSql]) -> Result<()> {
    let mut stmt = conn.prepare(sql)?;
    for (position, id) in (1_i64..).zip(order) {
        ensure_row_changed(stmt.execute((position, id))?)?;
    }
    Ok(())
}

fn next_todo_position(conn: &Connection) -> Result<i64> {
    conn.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM todos",
        [],
        |row| row.get(0),
    )
}

fn insert_todo(
    conn: &Connection,
    text: &str,
    parent_id: Option<TodoId>,
    project_id: ProjectId,
) -> Result<TodoId> {
    let now = Local::now().timestamp();
    let position = next_todo_position(conn)?;
    let changed_rows = conn.execute(
        "INSERT INTO todos (text, created_at, done, position, parent_id, project_id)
         SELECT ?1, ?2, 0, ?3, ?4, ?5
         WHERE ?4 IS NULL
            OR EXISTS (
                SELECT 1 FROM todos parent
                WHERE parent.id = ?4 AND parent.project_id = ?5
            )",
        (text, now, position, parent_id, project_id),
    )?;
    ensure_row_changed(changed_rows)?;
    Ok(TodoId(conn.last_insert_rowid()))
}

fn ensure_row_changed(changed_rows: usize) -> Result<()> {
    if changed_rows == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}
