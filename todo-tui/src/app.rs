mod history;
mod popup;
mod projects;
#[cfg(test)]
mod tests;
mod todos;
mod view;

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::widgets::ListState;
use tui_input::Input;
use tui_kit::appearance::Appearance;
use tui_kit::mode::Mode;
use tui_kit::search::SearchQuery;
use tui_kit::undo::UndoHistory;

use self::history::Snapshot;
use crate::action::{Action, Flow, map_key};
use crate::db::Store;
use crate::dialog::Popup;
use crate::domain::{Project, ProjectId, Todo, TodoId};
use crate::error::Result;
use crate::filter::FilteredRows;
use crate::theme::DEFAULT_APPEARANCE;
use crate::tree;

const UNDO_LIMIT: usize = 5;
const PROJECT_LIMIT: usize = 5;

pub(crate) struct App {
    store: Store,
    pub(crate) projects: Vec<Project>,
    pub(crate) active_project_id: ProjectId,
    pub(crate) todos: Vec<Todo>,
    pub(crate) rows: FilteredRows,
    pub(crate) list_state: ListState,
    pub(crate) mode: Mode,
    pub(crate) input: Input,
    pub(crate) popup: Option<Popup>,
    pub(crate) status: String,
    pub(crate) tab_held: bool,
    pub(crate) search: SearchQuery,
    pub(crate) searching: bool,
    pub(crate) hide_done: bool,
    pub(crate) appearance: Appearance,
    undo_history: UndoHistory<Snapshot>,
    data_version: i64,
}

/// Steps `index` by `delta` within `0..len`, wrapping around at both ends.
fn wrap_index(index: usize, delta: isize, len: usize) -> usize {
    (index as isize + delta).rem_euclid(len as isize) as usize
}

/// Moves `id` by `delta` places within `order`, wrapping around at both ends.
fn rotate<Id: Copy + PartialEq>(order: &[Id], id: Id, delta: isize) -> Option<Vec<Id>> {
    if order.len() < 2 {
        return None;
    }
    let from = order.iter().position(|&other| other == id)?;
    let to = wrap_index(from, delta, order.len());
    let mut rotated: Vec<Id> = order.iter().copied().filter(|&other| other != id).collect();
    rotated.insert(to, id);
    Some(rotated)
}

impl App {
    pub(crate) fn new(store: Store) -> Result<Self> {
        let appearance = store.appearance()?.unwrap_or(DEFAULT_APPEARANCE);
        let hide_done = store.hides_done()?;
        let mut app = Self {
            store,
            projects: Vec::new(),
            active_project_id: ProjectId(0),
            todos: Vec::new(),
            rows: FilteredRows::default(),
            list_state: ListState::default(),
            mode: Mode::Insert,
            input: Input::default(),
            popup: None,
            status: String::new(),
            tab_held: false,
            search: SearchQuery::new(),
            searching: false,
            hide_done,
            appearance,
            undo_history: UndoHistory::new(UNDO_LIMIT),
            data_version: 0,
        };
        app.reload()?;
        Ok(app)
    }

    pub(crate) fn sync(&mut self) -> Result<()> {
        let current_data_version = self.store.data_version()?;
        if current_data_version != self.data_version {
            self.undo_history.clear();
            self.reload()?;
            self.status = "외부 변경 동기화됨 · 되돌리기 기록 초기화".into();
        }
        Ok(())
    }

    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Result<Flow> {
        if self.searching {
            self.handle_search_key(key);
            return Ok(Flow::Continue);
        }
        let action = map_key(self, key);
        let keeps_tab_held = matches!(key.code, KeyCode::Tab | KeyCode::Left | KeyCode::Right);
        if !keeps_tab_held {
            self.tab_held = false;
        }
        match action {
            Some(action) => self.apply(action),
            None => Ok(Flow::Continue),
        }
    }

    fn hold_tab(&mut self) {
        self.tab_held = true;
        self.status = "←→ 메모를 옆 탭으로 보내기 · 다른 키를 누르면 해제".into();
    }

    pub(crate) fn apply(&mut self, action: Action) -> Result<Flow> {
        match action {
            Action::Quit => return Ok(Flow::Quit),
            Action::HoldTab => self.hold_tab(),
            Action::EnterInsert => self.mode = Mode::Insert,
            Action::EnterNormal => self.mode = Mode::Normal,
            Action::Input(request) => {
                self.input.handle(request);
            }
            Action::CommitInsert => self.commit_insert()?,
            Action::Select(delta) => self.move_selection(delta),
            Action::Reorder(_)
            | Action::Indent
            | Action::Outdent
            | Action::Collapse
            | Action::Expand
                if self.blocked_by_search() => {}
            Action::Reorder(delta) => self.move_selected(delta)?,
            Action::Indent => self.indent_selected()?,
            Action::Outdent => self.outdent_selected()?,
            Action::Collapse => self.set_collapsed(true)?,
            Action::Expand => self.set_collapsed(false)?,
            Action::ToggleDone => self.toggle_done()?,
            Action::Delete => self.delete_selected()?,
            Action::Undo => self.undo()?,
            Action::Redo => self.redo()?,
            Action::OpenSearch => self.open_search(),
            Action::ClearSearch => self.clear_search(),
            Action::ToggleHideDone => self.toggle_hide_done()?,
            Action::ToggleAppearance => self.toggle_appearance()?,
            Action::Yank => self.yank_selected(),
            Action::SelectProject(index) => self.select_project(index)?,
            Action::MoveProject(delta) => self.move_project(delta)?,
            Action::MoveToProject(delta) => self.move_to_project(delta)?,
            Action::OpenEdit => self.open_edit(),
            Action::OpenSubtask => self.open_subtask(),
            Action::OpenNewProject => self.open_new_project(),
            Action::OpenRenameProject => self.open_rename_project(),
            Action::DeleteProject => self.delete_project()?,
            Action::PopupInput(request) => {
                if let Some(popup) = &mut self.popup {
                    popup.input.handle(request);
                }
            }
            Action::PopupCommit => self.popup_commit()?,
            Action::PopupCancel => self.popup_cancel(),
        }
        Ok(Flow::Continue)
    }

    fn find(&self, id: TodoId) -> Option<&Todo> {
        tree::find(&self.todos, id)
    }

    pub(crate) fn depth_of(&self, id: TodoId) -> usize {
        tree::depth(&self.todos, id)
    }

    fn reload(&mut self) -> Result<()> {
        self.projects = self.store.list_projects()?;
        if self.projects.is_empty() {
            self.store.add_project("기본")?;
            self.projects = self.store.list_projects()?;
        }
        let active_project_exists = self
            .projects
            .iter()
            .any(|project| project.id == self.active_project_id);
        if !active_project_exists {
            self.active_project_id = self.projects[0].id;
        }
        let previously_selected = self.selected_id();
        self.todos = self.store.list_todos(self.active_project_id)?;
        self.data_version = self.store.data_version()?;
        self.rebuild_visible();
        self.select_id_or_keep(previously_selected);
        Ok(())
    }

    /// Selects the row showing `id`; without one, keeps the cursor where it was, clamped to the list.
    fn select_id_or_keep(&mut self, id: Option<TodoId>) {
        let row = id
            .and_then(|id| self.row_of(id))
            .or_else(|| self.clamped_selection());
        self.list_state.select(row);
    }

    fn row_of(&self, id: TodoId) -> Option<usize> {
        self.rows
            .visible
            .iter()
            .position(|&index| self.todos[index].id == id)
    }

    fn clamped_selection(&self) -> Option<usize> {
        let last_row = self.rows.visible.len().checked_sub(1)?;
        Some(self.list_state.selected().unwrap_or(0).min(last_row))
    }

    fn selected(&self) -> Option<&Todo> {
        let row = self.list_state.selected()?;
        let &index = self.rows.visible.get(row)?;
        self.todos.get(index)
    }

    fn selected_id(&self) -> Option<TodoId> {
        self.selected().map(|todo| todo.id)
    }

    fn move_selection(&mut self, delta: isize) {
        if self.rows.visible.is_empty() {
            return;
        }
        let current = self.list_state.selected().unwrap_or(0);
        self.list_state
            .select(Some(wrap_index(current, delta, self.rows.visible.len())));
    }
}
