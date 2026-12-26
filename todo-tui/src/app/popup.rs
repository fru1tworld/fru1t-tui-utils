use tui_input::Input;

use super::App;
use super::projects::project_limit_message;
use crate::dialog::{Popup, PopupKind};
use crate::domain::{self, TodoId};
use crate::error::{Error, Result};
use crate::tree;

impl App {
    fn open_popup(&mut self, kind: PopupKind, initial_text: String) {
        self.status = "Enter 저장  Esc 취소".into();
        self.popup = Some(Popup {
            kind,
            input: Input::new(initial_text),
        });
    }

    pub(super) fn open_edit(&mut self) {
        if let Some(selected) = self.selected() {
            self.open_popup(
                PopupKind::EditTodo { id: selected.id },
                selected.text.clone(),
            );
        }
    }

    pub(super) fn open_subtask(&mut self) {
        let Some(selected) = self.selected() else {
            return;
        };
        // At the deepest level the new item becomes a sibling of the selection instead.
        let parent_id = if tree::accepts_child(&self.todos, selected.id) {
            selected.id
        } else {
            selected.parent_id.unwrap_or(selected.id)
        };
        self.open_popup(PopupKind::AddSubtask { parent_id }, String::new());
    }

    pub(super) fn open_new_project(&mut self) {
        if !self.has_room_for_project() {
            self.status = project_limit_message();
            return;
        }
        self.open_popup(PopupKind::NewProject, String::new());
    }

    pub(super) fn open_rename_project(&mut self) {
        let name = self.active_project().name.clone();
        let id = self.active_project_id;
        self.open_popup(PopupKind::RenameProject { id }, name);
    }

    pub(super) fn popup_cancel(&mut self) {
        self.status = "취소됨".into();
        self.popup = None;
    }

    /// Commits the popup's text; an invalid input keeps the popup open with the reason in the status.
    pub(super) fn popup_commit(&mut self) -> Result<()> {
        let Some(popup) = self.popup.take() else {
            return Ok(());
        };
        let text = popup.input.value();
        let committed = match popup.kind {
            PopupKind::EditTodo { id } => self.commit_edit(id, text),
            PopupKind::AddSubtask { parent_id } => self.commit_subtask(parent_id, text),
            PopupKind::NewProject => self.commit_new_project(text),
            PopupKind::RenameProject { id } => self.commit_rename_project(id, text),
        };
        match committed {
            Err(Error::Invalid(message)) => {
                self.status = message;
                self.popup = Some(popup);
                Ok(())
            }
            other => other,
        }
    }

    pub(super) fn commit_subtask(&mut self, parent_id: TodoId, text: &str) -> Result<()> {
        let text = domain::todo_text(text)?;
        self.push_undo()?;
        let id = self.store.add_subtask(text, parent_id)?;
        self.reload()?;
        self.status = format!("하위 목표 추가됨{}", self.reveal(id));
        Ok(())
    }

    pub(super) fn commit_edit(&mut self, id: TodoId, text: &str) -> Result<()> {
        let text = domain::todo_text(text)?;
        self.push_undo()?;
        self.store.update_todo_text(id, text)?;
        self.reload()?;
        self.status = format!("수정됨{}", self.reveal(id));
        Ok(())
    }
}
