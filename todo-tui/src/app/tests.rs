use ratatui::crossterm::event::KeyModifiers;

use super::*;
use crate::error::Error;

fn app_with_todos(n: usize) -> App {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let pid = store.list_projects().unwrap()[0].id;
    for i in 0..n {
        store.add_todo(&format!("todo {i}"), None, pid).unwrap();
    }
    App::new(store).unwrap()
}

fn app_with_subtasks() -> App {
    let mut app = app_with_todos(2);
    let p0 = app.todos[0].id;
    let pid = app.active_project_id;
    app.store.add_todo("child A", Some(p0), pid).unwrap();
    app.store.add_todo("child B", Some(p0), pid).unwrap();
    app.reload().unwrap();
    app
}

fn texts(app: &App) -> Vec<String> {
    app.todos.iter().map(|t| t.text.clone()).collect()
}

#[test]
fn insert_adds_todo() {
    let mut app = app_with_todos(0);
    app.input = Input::new("장보기".to_string());
    app.commit_insert().unwrap();
    let todos = app.store.list_todos(app.active_project_id).unwrap();
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0].text, "장보기");
    assert!(app.input.value().is_empty());
}

#[test]
fn edit_updates_selected_text() {
    let mut app = app_with_todos(2);
    app.move_selection(1);
    let id = app.selected_id().unwrap();
    app.commit_edit(id, "수정됨").unwrap();
    let todos = app.store.list_todos(app.active_project_id).unwrap();
    assert_eq!(todos[1].text, "수정됨");
}

#[test]
fn move_selected_reorders_and_keeps_selection() {
    let mut app = app_with_todos(3);
    app.list_state.select(Some(0));
    app.move_selected(1).unwrap();
    assert_eq!(texts(&app), ["todo 1", "todo 0", "todo 2"]);
    assert_eq!(app.selected().unwrap().text, "todo 0");
    assert_eq!(app.list_state.selected(), Some(1));
}

#[test]
fn move_selected_wraps_at_edges() {
    let mut app = app_with_todos(3);
    app.list_state.select(Some(0));
    app.move_selected(-1).unwrap();
    assert_eq!(texts(&app), ["todo 1", "todo 2", "todo 0"]);
    assert_eq!(app.selected().unwrap().text, "todo 0");

    app.move_selected(1).unwrap();
    assert_eq!(texts(&app), ["todo 0", "todo 1", "todo 2"]);
    assert_eq!(app.selected().unwrap().text, "todo 0");
}

#[test]
fn toggle_done_sinks_and_restores() {
    let mut app = app_with_todos(3);
    app.list_state.select(Some(0));
    app.toggle_done().unwrap();
    assert_eq!(texts(&app), ["todo 1", "todo 2", "todo 0"]);
    assert_eq!(app.selected().unwrap().text, "todo 0");

    app.toggle_done().unwrap();
    assert_eq!(texts(&app), ["todo 0", "todo 1", "todo 2"]);
    assert_eq!(app.selected().unwrap().text, "todo 0");
}

#[test]
fn reorder_stays_within_done_group() {
    let mut app = app_with_todos(3);
    app.list_state.select(Some(2));
    app.toggle_done().unwrap();
    assert_eq!(app.selected().unwrap().text, "todo 2");

    app.move_selected(-1).unwrap();
    assert_eq!(texts(&app), ["todo 0", "todo 1", "todo 2"]);
}

#[test]
fn toggle_and_delete() {
    let mut app = app_with_todos(1);
    app.toggle_done().unwrap();
    assert!(app.selected().unwrap().done);
    app.delete_selected().unwrap();
    assert!(app.todos.is_empty());
}

#[test]
fn subtask_moves_with_parent() {
    let mut app = app_with_subtasks();
    let p0 = app.todos[0].id;
    app.select_id_or_keep(Some(p0));
    app.move_selected(1).unwrap();
    assert_eq!(texts(&app), ["todo 1", "todo 0", "child A", "child B"]);
    assert_eq!(app.selected().unwrap().text, "todo 0");
}

#[test]
fn subtask_reorders_only_among_siblings() {
    let mut app = app_with_subtasks();
    let a = app.todos.iter().find(|t| t.text == "child A").unwrap().id;
    app.select_id_or_keep(Some(a));
    app.move_selected(1).unwrap();
    assert_eq!(texts(&app), ["todo 0", "child B", "child A", "todo 1"]);
    app.move_selected(1).unwrap();
    assert_eq!(texts(&app), ["todo 0", "child A", "child B", "todo 1"]);
}

#[test]
fn parent_stays_open_when_all_children_done() {
    let mut app = app_with_subtasks();
    let p0 = app.todos[0].id;
    let a = app.todos.iter().find(|t| t.text == "child A").unwrap().id;
    let b = app.todos.iter().find(|t| t.text == "child B").unwrap().id;

    app.select_id_or_keep(Some(a));
    app.toggle_done().unwrap();
    assert!(!app.find(p0).unwrap().done);

    app.select_id_or_keep(Some(b));
    app.toggle_done().unwrap();
    assert!(!app.find(p0).unwrap().done);
}

#[test]
fn unchecking_child_reopens_done_parent() {
    let mut app = app_with_subtasks();
    let p0 = app.todos[0].id;
    let a = app.todos.iter().find(|t| t.text == "child A").unwrap().id;

    app.select_id_or_keep(Some(p0));
    app.toggle_done().unwrap();
    assert!(app.find(p0).unwrap().done);

    app.select_id_or_keep(Some(a));
    app.toggle_done().unwrap();
    assert!(!app.find(p0).unwrap().done);
}

#[test]
fn unchecking_grandchild_reopens_ancestor_chain() {
    let mut app = app_with_todos(1);
    let top = app.todos[0].id;
    let pid = app.active_project_id;
    let mid = app.store.add_todo("mid", Some(top), pid).unwrap();
    let leaf = app.store.add_todo("leaf", Some(mid), pid).unwrap();
    app.reload().unwrap();

    app.select_id_or_keep(Some(top));
    app.toggle_done().unwrap();
    assert!(app.todos.iter().all(|t| t.done));

    app.select_id_or_keep(Some(leaf));
    app.toggle_done().unwrap();
    assert!(!app.find(top).unwrap().done);
    assert!(!app.find(mid).unwrap().done);
    assert!(!app.find(leaf).unwrap().done);
}

#[test]
fn toggling_parent_cascades_to_children() {
    let mut app = app_with_subtasks();
    let p0 = app.todos[0].id;
    app.select_id_or_keep(Some(p0));
    app.toggle_done().unwrap();
    assert!(
        app.todos
            .iter()
            .filter(|t| t.parent_id == Some(p0))
            .all(|t| t.done)
    );
    assert!(app.find(p0).unwrap().done);
}

#[test]
fn collapse_hides_children_from_visible() {
    let mut app = app_with_subtasks();
    let p0 = app.todos[0].id;
    assert_eq!(app.rows.visible.len(), 4);
    app.select_id_or_keep(Some(p0));
    app.set_collapsed(true).unwrap();
    assert_eq!(app.rows.visible.len(), 2);
    app.set_collapsed(false).unwrap();
    assert_eq!(app.rows.visible.len(), 4);
}

#[test]
fn collapsed_ancestor_hides_grandchildren() {
    let mut app = app_with_todos(1);
    let top = app.todos[0].id;
    let pid = app.active_project_id;
    let mid = app.store.add_todo("mid", Some(top), pid).unwrap();
    app.store.add_todo("leaf", Some(mid), pid).unwrap();
    app.reload().unwrap();
    assert_eq!(app.rows.visible.len(), 3);

    app.select_id_or_keep(Some(top));
    app.set_collapsed(true).unwrap();
    assert_eq!(app.rows.visible.len(), 1);
}

#[test]
fn indent_nests_under_item_above() {
    let mut app = app_with_todos(2);
    let t1 = app.todos[1].id;
    app.select_id_or_keep(Some(t1));
    app.indent_selected().unwrap();
    assert_eq!(app.find(t1).unwrap().parent_id, Some(app.todos[0].id));
    assert_eq!(texts(&app), ["todo 0", "todo 1"]);
    assert_eq!(app.selected().unwrap().id, t1);
}

#[test]
fn indent_to_third_level_allowed() {
    let mut app = app_with_subtasks();
    let b = app.todos.iter().find(|t| t.text == "child B").unwrap().id;
    app.select_id_or_keep(Some(b));
    app.indent_selected().unwrap();
    let a = app.todos.iter().find(|t| t.text == "child A").unwrap().id;
    assert_eq!(app.find(b).unwrap().parent_id, Some(a));
    assert_eq!(app.depth_of(b), 2);
}

#[test]
fn indent_refused_beyond_third_level() {
    let mut app = app_with_subtasks();
    let b = app.todos.iter().find(|t| t.text == "child B").unwrap().id;
    app.select_id_or_keep(Some(b));
    app.indent_selected().unwrap();
    assert_eq!(app.depth_of(b), 2);

    let a = app.todos.iter().find(|t| t.text == "child A").unwrap().id;
    let pid = app.active_project_id;
    let c = app.store.add_todo("child C", Some(a), pid).unwrap();
    app.reload().unwrap();
    app.select_id_or_keep(Some(c));
    app.indent_selected().unwrap();
    assert_eq!(app.depth_of(c), 2);
    assert_eq!(app.find(c).unwrap().parent_id, Some(a));
}

#[test]
fn indent_refused_at_top_of_siblings() {
    let mut app = app_with_todos(2);
    let t0 = app.todos[0].id;
    app.select_id_or_keep(Some(t0));
    app.indent_selected().unwrap();
    assert!(app.find(t0).unwrap().parent_id.is_none());
}

#[test]
fn indent_refused_when_subtree_would_exceed_depth() {
    let mut app = app_with_todos(2);
    let pid = app.active_project_id;
    let t1 = app.todos[1].id;
    let mid = app.store.add_todo("mid", Some(t1), pid).unwrap();
    app.store.add_todo("leaf", Some(mid), pid).unwrap();
    app.reload().unwrap();

    app.select_id_or_keep(Some(t1));
    app.indent_selected().unwrap();
    assert!(app.find(t1).unwrap().parent_id.is_none());
}

#[test]
fn outdent_promotes_child_after_parent_block() {
    let mut app = app_with_subtasks();
    let a = app.todos.iter().find(|t| t.text == "child A").unwrap().id;
    app.select_id_or_keep(Some(a));
    app.outdent_selected().unwrap();
    assert!(app.find(a).unwrap().parent_id.is_none());
    assert_eq!(texts(&app), ["todo 0", "child B", "child A", "todo 1"]);
    assert_eq!(app.selected().unwrap().id, a);
}

#[test]
fn outdent_grandchild_moves_up_one_level() {
    let mut app = app_with_todos(1);
    let top = app.todos[0].id;
    let pid = app.active_project_id;
    let mid = app.store.add_todo("mid", Some(top), pid).unwrap();
    let leaf = app.store.add_todo("leaf", Some(mid), pid).unwrap();
    app.reload().unwrap();

    app.select_id_or_keep(Some(leaf));
    app.outdent_selected().unwrap();
    assert_eq!(app.find(leaf).unwrap().parent_id, Some(top));
    assert_eq!(texts(&app), ["todo 0", "mid", "leaf"]);
}

#[test]
fn indent_refused_when_done_item_sank_below() {
    let mut app = app_with_todos(2);
    let t0 = app.todos[0].id;
    app.select_id_or_keep(Some(t0));
    app.toggle_done().unwrap();
    assert!(app.find(t0).unwrap().done);
    assert_eq!(app.todos[1].id, t0);

    let t1 = app.todos.iter().find(|t| t.text == "todo 1").unwrap().id;
    app.select_id_or_keep(Some(t1));
    app.indent_selected().unwrap();
    assert!(app.find(t1).unwrap().parent_id.is_none());
}

#[test]
fn adding_subtask_reopens_completed_parent() {
    let mut app = app_with_todos(1);
    let p = app.todos[0].id;
    app.select_id_or_keep(Some(p));
    app.toggle_done().unwrap();
    assert!(app.find(p).unwrap().done);
    app.commit_subtask(p, "새 하위").unwrap();
    assert!(!app.find(p).unwrap().done);
}

#[test]
fn yank_text_includes_subtree_as_checklist() {
    let mut app = app_with_subtasks();
    let parent = app.todos[0].id;
    let child_a = app.todos[1].id;
    app.store.set_done_many(&[(child_a, true)]).unwrap();
    app.store.update_todo_text(parent, "todo 0").unwrap();
    app.reload().unwrap();

    assert_eq!(
        app.yank_text(parent),
        "- [ ] todo 0\n  - [ ] child B\n  - [x] child A"
    );
}

#[test]
fn yank_text_of_child_starts_at_zero_indent() {
    let app = app_with_subtasks();
    let child_a = app.todos[1].id;
    assert_eq!(app.yank_text(child_a), "- [ ] child A");
}

#[test]
fn yank_line_flattens_newlines_in_text() {
    let mut app = app_with_todos(1);
    let id = app.todos[0].id;
    app.store.update_todo_text(id, "첫 줄\n둘째 줄").unwrap();
    app.reload().unwrap();
    assert_eq!(app.yank_text(id), "- [ ] 첫 줄 둘째 줄");
}

#[test]
fn delete_keeps_cursor_position() {
    let mut app = app_with_todos(4);
    app.list_state.select(Some(2));
    app.delete_selected().unwrap();
    assert_eq!(app.list_state.selected(), Some(2));
    assert_eq!(app.selected().unwrap().text, "todo 3");

    app.delete_selected().unwrap();
    assert_eq!(app.list_state.selected(), Some(1));
    assert_eq!(app.selected().unwrap().text, "todo 1");
}

#[test]
fn undo_restores_deleted_todo() {
    let mut app = app_with_subtasks();
    let p0 = app.todos[0].id;
    app.select_id_or_keep(Some(p0));
    app.delete_selected().unwrap();
    assert_eq!(texts(&app), ["todo 1"]);

    app.undo().unwrap();
    assert_eq!(texts(&app), ["todo 0", "child A", "child B", "todo 1"]);
}

#[test]
fn undo_keeps_only_last_five() {
    let mut app = app_with_todos(0);
    for i in 0..7 {
        app.input = Input::new(format!("t{i}"));
        app.commit_insert().unwrap();
    }
    for _ in 0..5 {
        app.undo().unwrap();
    }
    assert_eq!(texts(&app), ["t0", "t1"]);

    app.undo().unwrap();
    assert_eq!(texts(&app), ["t0", "t1"]);
    assert_eq!(app.status, "되돌릴 작업이 없어요");
}

#[test]
fn undo_after_toggle_restores_done_state() {
    let mut app = app_with_todos(1);
    app.toggle_done().unwrap();
    assert!(app.selected().unwrap().done);
    app.undo().unwrap();
    assert!(!app.selected().unwrap().done);
}

#[test]
fn projects_switch_create_delete() {
    let mut app = app_with_todos(1);
    let p1 = app.active_project_id;
    app.commit_new_project("업무").unwrap();
    let p2 = app.active_project_id;
    assert_ne!(p1, p2);
    assert!(app.todos.is_empty());

    app.input = Input::new("회사 일".to_string());
    app.commit_insert().unwrap();
    assert_eq!(texts(&app), ["회사 일"]);

    app.select_project(0).unwrap();
    assert_eq!(app.active_project_id, p1);
    assert_eq!(texts(&app), ["todo 0"]);

    app.select_project(1).unwrap();
    assert_eq!(app.active_project_id, p2);

    app.delete_project().unwrap();
    assert_eq!(app.active_project_id, p1);
    assert_eq!(app.projects.len(), 1);

    app.delete_project().unwrap();
    assert_eq!(app.projects.len(), 1);
}

#[test]
fn project_limit_is_five() {
    let mut app = app_with_todos(0);
    for i in 0..4 {
        app.commit_new_project(&format!("p{i}")).unwrap();
    }
    assert_eq!(app.projects.len(), 5);
    assert!(matches!(
        app.commit_new_project("p5"),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn move_to_project_carries_subtree() {
    let mut app = app_with_subtasks();
    app.commit_new_project("업무").unwrap();
    app.select_project(0).unwrap();
    let p0 = app.todos[0].id;

    app.select_id_or_keep(Some(p0));
    app.move_to_project(1).unwrap();
    assert_eq!(texts(&app), ["todo 1"]);

    app.select_project(1).unwrap();
    assert_eq!(texts(&app), ["todo 0", "child A", "child B"]);

    app.undo().unwrap();
    assert!(app.todos.is_empty());
    app.select_project(0).unwrap();
    assert_eq!(texts(&app), ["todo 0", "child A", "child B", "todo 1"]);
}

#[test]
fn move_project_reorders_tabs_and_wraps() {
    let mut app = app_with_todos(0);
    app.commit_new_project("업무").unwrap();
    app.commit_new_project("사이드").unwrap();
    let names =
        |app: &App| -> Vec<String> { app.projects.iter().map(|p| p.name.clone()).collect() };
    assert_eq!(names(&app), ["기본", "업무", "사이드"]);
    assert_eq!(app.active_project_index(), 2);

    app.move_project(-1).unwrap();
    assert_eq!(names(&app), ["기본", "사이드", "업무"]);
    assert_eq!(app.active_project_index(), 1);

    app.move_project(-1).unwrap();
    assert_eq!(names(&app), ["사이드", "기본", "업무"]);
    app.move_project(-1).unwrap();
    assert_eq!(names(&app), ["기본", "업무", "사이드"]);

    app.undo().unwrap();
    assert_eq!(names(&app), ["사이드", "기본", "업무"]);
}

#[test]
fn undo_restores_deleted_project() {
    let mut app = app_with_todos(1);
    app.commit_new_project("업무").unwrap();
    app.input = Input::new("회사 일".to_string());
    app.commit_insert().unwrap();

    app.delete_project().unwrap();
    assert_eq!(app.projects.len(), 1);

    app.undo().unwrap();
    assert_eq!(app.projects.len(), 2);
    let names: Vec<_> = app.projects.iter().map(|p| p.name.clone()).collect();
    assert!(names.contains(&"업무".to_string()));
}

/// An app on a database file, with a second connection standing in for the CLI.
fn app_with_external_store() -> (App, Store, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let database_path = directory.path().join("todos.db");
    let app = App::new(Store::open(&database_path).unwrap()).unwrap();
    let external_store = Store::open(&database_path).unwrap();
    (app, external_store, directory)
}

fn stored_texts(app: &App) -> Vec<String> {
    let todos = app.store.list_todos(app.active_project_id).unwrap();
    todos.into_iter().map(|todo| todo.text).collect()
}

fn insert(app: &mut App, text: &str) {
    app.input = Input::new(text.into());
    app.commit_insert().unwrap();
}

#[test]
fn undo_is_cancelled_when_an_external_writer_changed_the_database() {
    let (mut app, external_store, _directory) = app_with_external_store();
    let project_id = app.active_project_id;

    insert(&mut app, "TUI 항목");
    external_store
        .add_todo("외부 항목", None, project_id)
        .unwrap();
    app.undo().unwrap();

    assert_eq!(stored_texts(&app), ["TUI 항목", "외부 항목"]);
    assert_eq!(app.status, "외부 변경이 있어 되돌리기를 취소했어요");
}

#[test]
fn redo_restores_what_undo_took_back() {
    let mut app = app_with_subtasks();
    let p0 = app.todos[0].id;
    app.select_id_or_keep(Some(p0));
    app.delete_selected().unwrap();

    app.undo().unwrap();
    assert_eq!(texts(&app), ["todo 0", "child A", "child B", "todo 1"]);
    app.redo().unwrap();
    assert_eq!(texts(&app), ["todo 1"]);
    assert_eq!(app.status, "다시 실행함 (남은 다시 실행 0개)");

    app.redo().unwrap();
    assert_eq!(texts(&app), ["todo 1"]);
    assert_eq!(app.status, "다시 실행할 작업이 없어요");
}

#[test]
fn undo_and_redo_keep_working_back_and_forth() {
    let mut app = app_with_todos(0);
    for text in ["a", "b", "c"] {
        insert(&mut app, text);
    }

    app.undo().unwrap();
    app.undo().unwrap();
    assert_eq!(texts(&app), ["a"]);
    app.redo().unwrap();
    assert_eq!(texts(&app), ["a", "b"]);
    app.undo().unwrap();
    assert_eq!(texts(&app), ["a"]);
    app.redo().unwrap();
    app.redo().unwrap();
    assert_eq!(texts(&app), ["a", "b", "c"]);
    app.undo().unwrap();
    app.undo().unwrap();
    app.undo().unwrap();
    assert!(app.todos.is_empty());
}

#[test]
fn undo_and_redo_keep_working_on_a_database_file() {
    let (mut app, _external_store, _directory) = app_with_external_store();
    insert(&mut app, "a");
    insert(&mut app, "b");

    app.undo().unwrap();
    app.redo().unwrap();
    app.undo().unwrap();
    assert_eq!(stored_texts(&app), ["a"]);
    app.redo().unwrap();
    assert_eq!(stored_texts(&app), ["a", "b"]);
}

#[test]
fn a_new_change_drops_the_redo_history() {
    let mut app = app_with_todos(0);
    insert(&mut app, "a");
    insert(&mut app, "b");
    app.undo().unwrap();

    insert(&mut app, "c");
    app.redo().unwrap();
    assert_eq!(texts(&app), ["a", "c"]);
    assert_eq!(app.status, "다시 실행할 작업이 없어요");

    app.undo().unwrap();
    assert_eq!(texts(&app), ["a"]);
}

#[test]
fn redo_is_cancelled_when_an_external_writer_changed_the_database() {
    let (mut app, external_store, _directory) = app_with_external_store();
    let project_id = app.active_project_id;

    insert(&mut app, "TUI 항목");
    app.undo().unwrap();
    external_store
        .add_todo("외부 항목", None, project_id)
        .unwrap();
    app.redo().unwrap();

    assert_eq!(stored_texts(&app), ["외부 항목"]);
    assert_eq!(app.status, "외부 변경이 있어 다시 실행을 취소했어요");

    app.undo().unwrap();
    assert_eq!(app.status, "되돌릴 작업이 없어요");
    assert_eq!(stored_texts(&app), ["외부 항목"]);
}

#[test]
fn ctrl_r_redoes_instead_of_renaming_the_project() {
    let mut app = app_with_todos(0);
    insert(&mut app, "a");
    app.mode = Mode::Normal;

    app.handle_key(plain_key(KeyCode::Char('u'))).unwrap();
    assert!(app.todos.is_empty());
    app.handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(texts(&app), ["a"]);
    assert!(app.popup.is_none());

    app.handle_key(plain_key(KeyCode::Char('r'))).unwrap();
    assert!(app.popup.is_some());
}

fn plain_key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.handle_key(plain_key(KeyCode::Char(character))).unwrap();
    }
}

fn visible_texts(app: &App) -> Vec<&str> {
    app.rows
        .visible
        .iter()
        .map(|&index| app.todos[index].text.as_str())
        .collect()
}

/// Normal mode, with `todo 0` collapsed over `child A` and `child B`, then `todo 1`.
fn normal_app_with_collapsed_subtasks() -> App {
    let mut app = app_with_subtasks();
    app.mode = Mode::Normal;
    app.list_state.select(Some(0));
    app.set_collapsed(true).unwrap();
    app
}

#[test]
fn search_filters_while_typing_and_shows_matches_under_collapsed_parents() {
    let mut app = normal_app_with_collapsed_subtasks();
    assert_eq!(visible_texts(&app), ["todo 0", "todo 1"]);

    app.handle_key(plain_key(KeyCode::Char('/'))).unwrap();
    assert!(app.searching);
    type_text(&mut app, "CHILD b");
    assert_eq!(visible_texts(&app), ["todo 0", "child B"]);
    assert_eq!(app.rows.match_count, 1);

    app.handle_key(plain_key(KeyCode::Backspace)).unwrap();
    assert_eq!(visible_texts(&app), ["todo 0", "child A", "child B"]);
}

#[test]
fn search_input_takes_keys_before_app_shortcuts() {
    let mut app = normal_app_with_collapsed_subtasks();
    app.handle_key(plain_key(KeyCode::Char('/'))).unwrap();

    type_text(&mut app, "dqx child");
    assert_eq!(app.search.text(), "dqx child");
    assert_eq!(app.todos.len(), 4);
    assert_eq!(app.projects.len(), 1);

    app.handle_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(app.search.text(), "dqx ");
    app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(app.search.text(), "");
    assert!(app.searching);
    assert_eq!(visible_texts(&app), ["todo 0", "todo 1"]);
}

#[test]
fn enter_keeps_the_search_and_esc_clears_it() {
    let mut app = normal_app_with_collapsed_subtasks();
    app.handle_key(plain_key(KeyCode::Char('/'))).unwrap();
    type_text(&mut app, "child");
    app.handle_key(plain_key(KeyCode::Enter)).unwrap();
    assert!(!app.searching);
    assert!(app.is_filtering());
    assert_eq!(visible_texts(&app), ["todo 0", "child A", "child B"]);

    app.handle_key(plain_key(KeyCode::Char('j'))).unwrap();
    assert_eq!(app.selected().unwrap().text, "child A");

    app.handle_key(plain_key(KeyCode::Esc)).unwrap();
    assert!(!app.is_filtering());
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(visible_texts(&app), ["todo 0", "todo 1"]);

    app.handle_key(plain_key(KeyCode::Char('/'))).unwrap();
    type_text(&mut app, "1");
    app.handle_key(plain_key(KeyCode::Esc)).unwrap();
    assert!(!app.searching);
    assert!(!app.is_filtering());
    assert_eq!(visible_texts(&app), ["todo 0", "todo 1"]);
}

#[test]
fn search_blocks_actions_that_rearrange_the_tree() {
    let mut app = app_with_todos(3);
    app.mode = Mode::Normal;
    app.search.set("todo");
    app.rebuild_visible();
    app.list_state.select(Some(1));

    for action in [
        Action::Reorder(1),
        Action::Indent,
        Action::Outdent,
        Action::Collapse,
        Action::Expand,
    ] {
        app.status.clear();
        app.apply(action).unwrap();
        assert_eq!(
            app.status,
            "검색 중에는 구조를 바꿀 수 없어요 · Esc로 검색을 지워요"
        );
    }
    assert_eq!(texts(&app), ["todo 0", "todo 1", "todo 2"]);
    assert!(app.todos.iter().all(|todo| todo.parent_id.is_none()));

    app.apply(Action::ToggleDone).unwrap();
    assert!(app.selected().unwrap().done);
    assert_eq!(app.selected().unwrap().text, "todo 1");
}

#[test]
fn adding_a_todo_the_search_would_hide_clears_the_search() {
    let mut app = app_with_todos(2);
    app.search.set("todo");
    app.rebuild_visible();

    insert(&mut app, "todo 2");
    assert!(app.is_filtering());
    assert_eq!(app.status, "추가됨");

    insert(&mut app, "장보기");
    assert!(!app.is_filtering());
    assert_eq!(app.selected().unwrap().text, "장보기");
    assert_eq!(app.status, "추가됨 · 검색을 지웠어요");
}

#[test]
fn search_stays_across_reloads_and_tabs() {
    let mut app = app_with_todos(2);
    app.commit_new_project("업무").unwrap();
    insert(&mut app, "todo 업무");
    insert(&mut app, "회의");
    app.search.set("todo");
    app.rebuild_visible();
    assert_eq!(visible_texts(&app), ["todo 업무"]);

    app.select_project(0).unwrap();
    assert_eq!(visible_texts(&app), ["todo 0", "todo 1"]);
}

#[test]
fn hiding_done_todos_keeps_open_parents_and_drops_done_children() {
    let mut app = app_with_subtasks();
    app.mode = Mode::Normal;
    let child_a = app.todos.iter().find(|t| t.text == "child A").unwrap().id;
    app.select_id_or_keep(Some(child_a));
    app.toggle_done().unwrap();
    app.select_id_or_keep(Some(app.todos.last().unwrap().id));
    app.toggle_done().unwrap();
    assert_eq!(
        visible_texts(&app),
        ["todo 0", "child B", "child A", "todo 1"]
    );

    app.handle_key(plain_key(KeyCode::Char('c'))).unwrap();
    assert!(app.hide_done);
    assert_eq!(visible_texts(&app), ["todo 0", "child B"]);
    assert_eq!(app.rows.top_level_count, 1);
    assert_eq!(app.rows.hidden_done_count, 2);
    assert_eq!(app.status, "완료 항목 2개를 숨겼어요");
    assert!(app.selected().is_some());

    app.handle_key(plain_key(KeyCode::Char('c'))).unwrap();
    assert!(!app.hide_done);
    assert_eq!(app.rows.visible.len(), 4);
    assert_eq!(app.rows.top_level_count, 2);
}

#[test]
fn completing_a_todo_while_done_is_hidden_removes_its_row_and_undo_brings_it_back() {
    let mut app = app_with_todos(3);
    app.toggle_hide_done().unwrap();
    app.list_state.select(Some(1));

    app.toggle_done().unwrap();
    assert_eq!(visible_texts(&app), ["todo 0", "todo 2"]);
    assert_eq!(app.selected().unwrap().text, "todo 2");

    app.undo().unwrap();
    assert_eq!(visible_texts(&app), ["todo 0", "todo 1", "todo 2"]);
}

#[test]
fn hiding_done_and_searching_apply_together() {
    let mut app = app_with_subtasks();
    let child_a = app.todos.iter().find(|t| t.text == "child A").unwrap().id;
    app.select_id_or_keep(Some(child_a));
    app.toggle_done().unwrap();
    app.search.set("child");
    app.rebuild_visible();
    assert_eq!(visible_texts(&app), ["todo 0", "child B", "child A"]);

    app.toggle_hide_done().unwrap();
    assert_eq!(visible_texts(&app), ["todo 0", "child B"]);
    assert_eq!(app.rows.match_count, 1);

    app.search.set("child A");
    app.rebuild_visible();
    assert!(app.rows.visible.is_empty());

    app.toggle_hide_done().unwrap();
    assert_eq!(visible_texts(&app), ["todo 0", "child A"]);
}

#[test]
fn hide_done_and_theme_survive_a_restart() {
    let directory = tempfile::tempdir().unwrap();
    let database_path = directory.path().join("todos.db");
    let mut app = App::new(Store::open(&database_path).unwrap()).unwrap();
    assert!(!app.hide_done);
    assert_eq!(app.appearance, Appearance::Dark);

    app.mode = Mode::Normal;
    app.handle_key(plain_key(KeyCode::Char('c'))).unwrap();
    app.handle_key(plain_key(KeyCode::Char('T'))).unwrap();
    assert_eq!(app.appearance, Appearance::Light);
    assert_eq!(app.status, "테마: 라이트");
    drop(app);

    let mut app = App::new(Store::open(&database_path).unwrap()).unwrap();
    assert!(app.hide_done);
    assert_eq!(app.appearance, Appearance::Light);

    app.toggle_appearance().unwrap();
    app.toggle_hide_done().unwrap();
    drop(app);
    let app = App::new(Store::open(&database_path).unwrap()).unwrap();
    assert!(!app.hide_done);
    assert_eq!(app.appearance, Appearance::Dark);
}

#[test]
fn view_settings_are_not_touched_by_undo() {
    let mut app = app_with_todos(1);
    app.delete_selected().unwrap();
    app.toggle_appearance().unwrap();
    app.toggle_hide_done().unwrap();

    app.undo().unwrap();
    assert_eq!(texts(&app), ["todo 0"]);
    assert_eq!(app.appearance, Appearance::Light);
    assert!(app.store.hides_done().unwrap());
    assert_eq!(app.store.appearance().unwrap(), Some(Appearance::Light));
}

#[test]
fn tab_then_arrow_sends_the_todo_and_other_keys_release_the_hold() {
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let mut app = app_with_todos(1);
    app.store.add_project("업무").unwrap();
    app.reload().unwrap();
    app.mode = Mode::Normal;

    app.handle_key(key(KeyCode::Tab)).unwrap();
    assert!(app.tab_held);
    app.handle_key(key(KeyCode::Right)).unwrap();
    assert!(app.tab_held);
    assert!(app.todos.is_empty());

    app.handle_key(key(KeyCode::Char('j'))).unwrap();
    assert!(!app.tab_held);
}
