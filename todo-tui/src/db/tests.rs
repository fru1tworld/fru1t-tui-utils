use super::migrations::column_names;
use super::*;

fn mem_store() -> Store {
    Store::from_connection(Connection::open_in_memory().unwrap()).unwrap()
}

fn default_project(s: &Store) -> ProjectId {
    s.list_projects().unwrap()[0].id
}

fn position_of(s: &Store, id: TodoId) -> i64 {
    s.conn
        .query_row("SELECT position FROM todos WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .unwrap()
}

fn texts(s: &Store, project_id: ProjectId) -> Vec<String> {
    s.list_todos(project_id)
        .unwrap()
        .iter()
        .map(|t| t.text.clone())
        .collect()
}

#[test]
fn add_list_update_toggle_delete_roundtrip() {
    let s = mem_store();
    let pid = default_project(&s);
    assert!(s.list_todos(pid).unwrap().is_empty());

    let id = s.add_todo("첫 번째 할 일", None, pid).unwrap();
    let todos = s.list_todos(pid).unwrap();
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0].text, "첫 번째 할 일");
    assert_eq!(todos[0].project_id, pid);
    assert!(!todos[0].done);
    assert!(todos[0].created_at > 0);

    s.update_todo_text(id, "수정됨").unwrap();
    let t = &s.list_todos(pid).unwrap()[0];
    assert_eq!(t.text, "수정됨");

    s.set_done_many(&[(id, true)]).unwrap();
    assert!(s.list_todos(pid).unwrap()[0].done);

    s.delete_todo(id).unwrap();
    assert!(s.list_todos(pid).unwrap().is_empty());
}

#[test]
fn done_items_sink_to_bottom() {
    let s = mem_store();
    let pid = default_project(&s);
    let a = s.add_todo("a", None, pid).unwrap();
    s.add_todo("b", None, pid).unwrap();
    s.add_todo("c", None, pid).unwrap();

    s.set_done_many(&[(a, true)]).unwrap();
    assert_eq!(texts(&s, pid), ["b", "c", "a"]);

    s.set_done_many(&[(a, false)]).unwrap();
    assert_eq!(texts(&s, pid), ["a", "b", "c"]);
}

#[test]
fn done_children_sink_within_parent() {
    let s = mem_store();
    let pid = default_project(&s);
    let p = s.add_todo("p", None, pid).unwrap();
    let c1 = s.add_todo("c1", Some(p), pid).unwrap();
    s.add_todo("c2", Some(p), pid).unwrap();
    s.add_todo("q", None, pid).unwrap();

    s.set_done_many(&[(c1, true)]).unwrap();
    assert_eq!(texts(&s, pid), ["p", "c2", "c1", "q"]);
}

#[test]
fn migrates_legacy_schema() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute(
        "CREATE TABLE todos (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            text TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            done INTEGER NOT NULL DEFAULT 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO todos (text, created_at) VALUES ('old', 100)",
        [],
    )
    .unwrap();
    let store = Store::from_connection(conn).unwrap();

    let pid = default_project(&store);
    let t = &store.list_todos(pid).unwrap()[0];
    assert_eq!(t.text, "old");
    assert_eq!(t.project_id, pid);
    assert_eq!(position_of(&store, t.id), t.id.0);
}

#[test]
fn migrates_v0_full_schema_and_cascades() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE todos (
            id         INTEGER PRIMARY KEY AUTOINCREMENT,
            text       TEXT    NOT NULL,
            created_at INTEGER NOT NULL,
            due_at     INTEGER,
            done       INTEGER NOT NULL DEFAULT 0,
            position   INTEGER NOT NULL DEFAULT 0,
            parent_id  INTEGER,
            collapsed  INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO todos (id, text, created_at, position) VALUES (1, 'p', 100, 1);
        INSERT INTO todos (id, text, created_at, position, parent_id)
            VALUES (2, 'c', 100, 2, 1);",
    )
    .unwrap();
    let store = Store::from_connection(conn).unwrap();

    let version: i64 = store
        .conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 4);
    assert!(
        !column_names(&store.conn)
            .unwrap()
            .contains(&"due_at".into())
    );

    let pid = default_project(&store);
    assert_eq!(texts(&store, pid), ["p", "c"]);

    store.delete_todo(TodoId(1)).unwrap();
    assert!(store.list_todos(pid).unwrap().is_empty());
}

#[test]
fn v3_migration_removes_saved_due_dates_without_losing_todos() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "PRAGMA user_version = 2;
        CREATE TABLE projects (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            position INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO projects (id, name, position) VALUES (1, '기본', 1);
        CREATE TABLE todos (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            text TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            due_at INTEGER,
            done INTEGER NOT NULL DEFAULT 0,
            position INTEGER NOT NULL DEFAULT 0,
            parent_id INTEGER REFERENCES todos(id) ON DELETE CASCADE,
            collapsed INTEGER NOT NULL DEFAULT 0,
            project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE
        );
        INSERT INTO todos
            (id, text, created_at, due_at, done, position, collapsed, project_id)
            VALUES (1, '마감이 있던 항목', 100, 200, 0, 1, 0, 1);",
    )
    .unwrap();

    let store = Store::from_connection(conn).unwrap();

    assert_eq!(texts(&store, ProjectId(1)), ["마감이 있던 항목"]);
    assert!(
        !column_names(&store.conn)
            .unwrap()
            .contains(&"due_at".into())
    );
    assert_eq!(
        store
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        4
    );
}

#[test]
fn list_nests_children_after_parent() {
    let s = mem_store();
    let pid = default_project(&s);
    let a = s.add_todo("a", None, pid).unwrap();
    s.add_todo("b", None, pid).unwrap();
    s.add_todo("a2", Some(a), pid).unwrap();
    s.add_todo("a1", Some(a), pid).unwrap();
    assert_eq!(texts(&s, pid), ["a", "a2", "a1", "b"]);
}

#[test]
fn list_nests_three_levels() {
    let s = mem_store();
    let pid = default_project(&s);
    let a = s.add_todo("a", None, pid).unwrap();
    s.add_todo("b", None, pid).unwrap();
    let a1 = s.add_todo("a1", Some(a), pid).unwrap();
    s.add_todo("a1-1", Some(a1), pid).unwrap();
    assert_eq!(texts(&s, pid), ["a", "a1", "a1-1", "b"]);
}

#[test]
fn delete_parent_removes_children() {
    let s = mem_store();
    let pid = default_project(&s);
    let p = s.add_todo("p", None, pid).unwrap();
    s.add_todo("c1", Some(p), pid).unwrap();
    s.add_todo("c2", Some(p), pid).unwrap();
    assert_eq!(s.list_todos(pid).unwrap().len(), 3);
    s.delete_todo(p).unwrap();
    assert!(s.list_todos(pid).unwrap().is_empty());
}

#[test]
fn projects_are_isolated() {
    let s = mem_store();
    let p1 = default_project(&s);
    let p2 = s.add_project("업무").unwrap();
    s.add_todo("개인 일", None, p1).unwrap();
    s.add_todo("회사 일", None, p2).unwrap();
    assert_eq!(texts(&s, p1), ["개인 일"]);
    assert_eq!(texts(&s, p2), ["회사 일"]);
}

#[test]
fn add_rejects_a_parent_from_another_project() {
    let store = mem_store();
    let personal_project_id = default_project(&store);
    let work_project_id = store.add_project("업무").unwrap();
    let parent_id = store
        .add_todo("개인 상위", None, personal_project_id)
        .unwrap();

    assert!(
        store
            .add_todo("잘못된 하위", Some(parent_id), work_project_id)
            .is_err()
    );
    assert_eq!(texts(&store, personal_project_id), ["개인 상위"]);
    assert!(store.list_todos(work_project_id).unwrap().is_empty());
}

#[test]
fn mutations_report_missing_rows() {
    let store = mem_store();

    assert!(store.update_todo_text(TodoId(999), "없음").is_err());
    assert!(store.delete_todo(TodoId(999)).is_err());
    assert!(store.rename_project(ProjectId(999), "없음").is_err());
}

#[test]
fn delete_project_cascades_todos() {
    let s = mem_store();
    let p1 = default_project(&s);
    let p2 = s.add_project("업무").unwrap();
    let t = s.add_todo("회사 일", None, p2).unwrap();
    s.add_todo("하위", Some(t), p2).unwrap();
    s.delete_project(p2).unwrap();
    assert!(s.list_all_todos().unwrap().is_empty());
    assert_eq!(s.list_projects().unwrap().len(), 1);
    assert_eq!(s.list_projects().unwrap()[0].id, p1);
}

#[test]
fn replace_all_restores_snapshot() {
    let s = mem_store();
    let pid = default_project(&s);
    let a = s.add_todo("a", None, pid).unwrap();
    s.add_todo("a1", Some(a), pid).unwrap();

    let projects = s.list_projects().unwrap();
    let todos = s.list_all_todos().unwrap();

    s.delete_todo(a).unwrap();
    s.add_project("임시").unwrap();
    assert!(s.list_todos(pid).unwrap().is_empty());

    let data_version = s.data_version().unwrap();
    assert_eq!(
        s.restore_if_unchanged(&projects, &todos, data_version)
            .unwrap(),
        RestoreOutcome::Restored
    );
    assert_eq!(texts(&s, pid), ["a", "a1"]);
    assert_eq!(s.list_projects().unwrap(), projects);
}

#[test]
fn replace_all_handles_parent_with_larger_id() {
    let s = mem_store();
    let pid = default_project(&s);
    let a = s.add_todo("a", None, pid).unwrap();
    let b = s.add_todo("b", None, pid).unwrap();
    s.set_todo_positions(&[b, a]).unwrap();
    s.indent(a, b, ParentCompletion::Reopen).unwrap();

    let projects = s.list_projects().unwrap();
    let todos = s.list_all_todos().unwrap();
    let data_version = s.data_version().unwrap();
    assert_eq!(
        s.restore_if_unchanged(&projects, &todos, data_version)
            .unwrap(),
        RestoreOutcome::Restored
    );
    assert_eq!(texts(&s, pid), ["b", "a"]);
}

#[test]
fn blank_text_is_rejected_and_text_is_trimmed() {
    let s = mem_store();
    let pid = default_project(&s);
    assert!(s.add_todo("  ", None, pid).is_err());
    assert!(s.add_project("\t").is_err());

    let id = s.add_todo("  장보기  ", None, pid).unwrap();
    assert!(s.update_todo_text(id, " ").is_err());
    assert_eq!(texts(&s, pid), ["장보기"]);
}

#[test]
fn v4_migration_adds_settings_without_touching_existing_data() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "PRAGMA user_version = 3;
        CREATE TABLE projects (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            position INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO projects (id, name, position) VALUES (1, '기본', 1), (2, '업무', 2);
        CREATE TABLE todos (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            text TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            done INTEGER NOT NULL DEFAULT 0,
            position INTEGER NOT NULL DEFAULT 0,
            parent_id INTEGER REFERENCES todos(id) ON DELETE CASCADE,
            collapsed INTEGER NOT NULL DEFAULT 0,
            project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE
        );
        INSERT INTO todos (id, text, created_at, done, position, parent_id, collapsed, project_id)
            VALUES (1, '부모', 100, 0, 1, NULL, 1, 2), (2, '자식', 200, 1, 2, 1, 0, 2);",
    )
    .unwrap();

    let store = Store::from_connection(conn).unwrap();

    let version: i64 = store
        .conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 4);
    assert_eq!(store.list_projects().unwrap().len(), 2);
    let todos = store.list_todos(ProjectId(2)).unwrap();
    assert_eq!(texts(&store, ProjectId(2)), ["부모", "자식"]);
    assert!(todos[0].collapsed);
    assert!(todos[1].done);
    assert_eq!(todos[1].parent_id, Some(TodoId(1)));

    assert_eq!(store.appearance().unwrap(), None);
    assert!(!store.hides_done().unwrap());
}

#[test]
fn view_settings_round_trip() {
    let s = mem_store();
    s.save_appearance(Appearance::Light).unwrap();
    s.set_hides_done(true).unwrap();
    assert_eq!(s.appearance().unwrap(), Some(Appearance::Light));
    assert!(s.hides_done().unwrap());

    s.set_hides_done(false).unwrap();
    assert!(!s.hides_done().unwrap());
}

#[test]
fn restoring_a_snapshot_keeps_the_settings() {
    let s = mem_store();
    let projects = s.list_projects().unwrap();
    let todos = s.list_all_todos().unwrap();
    s.set_hides_done(true).unwrap();

    let data_version = s.data_version().unwrap();
    assert_eq!(
        s.restore_if_unchanged(&projects, &todos, data_version)
            .unwrap(),
        RestoreOutcome::Restored
    );
    assert!(s.hides_done().unwrap());
    assert_eq!(s.data_version().unwrap(), data_version);
}
