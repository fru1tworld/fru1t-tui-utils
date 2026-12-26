use tui_kit::clipboard;

use super::{App, rotate};
use crate::db::ParentCompletion;
use crate::domain::{Todo, TodoId};
use crate::error::Result;
use crate::tree::{self, MAX_DEPTH};

impl App {
    fn sibling_ids(&self, parent_id: Option<TodoId>) -> Vec<TodoId> {
        self.todos
            .iter()
            .filter(|todo| todo.parent_id == parent_id)
            .map(|todo| todo.id)
            .collect()
    }

    pub(super) fn commit_insert(&mut self) -> Result<()> {
        let text = self.input.value().trim().to_string();
        if !text.is_empty() {
            self.push_undo()?;
            let id = self.store.add_todo(&text, None, self.active_project_id)?;
            self.reload()?;
            self.status = format!("추가됨{}", self.reveal(id));
        }
        self.input.reset();
        Ok(())
    }

    pub(super) fn move_selected(&mut self, delta: isize) -> Result<()> {
        let Some(selected) = self.selected() else {
            return Ok(());
        };
        // Done items sink below open ones, so only siblings with the same state trade places.
        let reorder_group: Vec<TodoId> = self
            .todos
            .iter()
            .filter(|todo| todo.parent_id == selected.parent_id && todo.done == selected.done)
            .map(|todo| todo.id)
            .collect();
        let Some(order) = rotate(&reorder_group, selected.id, delta) else {
            return Ok(());
        };

        self.push_undo()?;
        self.store.set_todo_positions(&order)?;
        self.reload()?;
        self.status = "순서 이동됨".into();
        Ok(())
    }

    pub(super) fn toggle_done(&mut self) -> Result<()> {
        let Some(selected) = self.selected() else {
            return Ok(());
        };
        let updates = tree::completion_updates(&self.todos, selected.id, !selected.done);

        self.push_undo()?;
        self.store.set_done_many(&updates)?;
        self.reload()?;
        Ok(())
    }

    pub(super) fn set_collapsed(&mut self, collapsed: bool) -> Result<()> {
        let Some(selected) = self.selected() else {
            return Ok(());
        };
        let id = selected.id;
        let has_children = tree::children(&self.todos, id).next().is_some();
        if !has_children || selected.collapsed == collapsed {
            return Ok(());
        }
        self.store.set_collapsed(id, collapsed)?;
        self.reload()
    }

    pub(super) fn indent_selected(&mut self) -> Result<()> {
        let Some(selected) = self.selected() else {
            return Ok(());
        };
        let (id, done) = (selected.id, selected.done);

        let siblings = self.sibling_ids(selected.parent_id);
        let Some(sibling_index) = siblings.iter().position(|&sibling| sibling == id) else {
            return Ok(());
        };
        let Some(&new_parent) = sibling_index
            .checked_sub(1)
            .and_then(|above| siblings.get(above))
        else {
            self.status = "위에 넣을 형제 항목이 없어요".into();
            return Ok(());
        };
        let deepest_depth_after_indent = self.depth_of(id) + tree::subtree_height(&self.todos, id);
        if deepest_depth_after_indent >= MAX_DEPTH {
            self.status = format!("{MAX_DEPTH}단계까지만 넣을 수 있어요");
            return Ok(());
        }
        let parent_completion = if done {
            ParentCompletion::Keep
        } else {
            ParentCompletion::Reopen
        };

        self.push_undo()?;
        self.store.indent(id, new_parent, parent_completion)?;
        self.reload()?;
        self.select_id_or_keep(Some(id));
        self.status = "하위로 넣음".into();
        Ok(())
    }

    pub(super) fn outdent_selected(&mut self) -> Result<()> {
        let Some(selected) = self.selected() else {
            return Ok(());
        };
        let Some(parent_id) = selected.parent_id else {
            self.status = "이미 최상위 항목이에요".into();
            return Ok(());
        };
        let id = selected.id;
        let grandparent_id = self.find(parent_id).and_then(|parent| parent.parent_id);

        let mut order = self.sibling_ids(grandparent_id);
        let Some(parent_index) = order.iter().position(|&sibling| sibling == parent_id) else {
            return Ok(());
        };
        order.insert(parent_index + 1, id);

        self.push_undo()?;
        self.store.outdent(id, grandparent_id, &order)?;
        self.reload()?;
        self.select_id_or_keep(Some(id));
        self.status = "한 단계 위로 뺌".into();
        Ok(())
    }

    pub(super) fn delete_selected(&mut self) -> Result<()> {
        let Some(id) = self.selected_id() else {
            return Ok(());
        };
        self.push_undo()?;
        self.store.delete_todo(id)?;
        self.reload()?;
        self.status = "삭제됨 (u 되돌리기)".into();
        Ok(())
    }

    pub(super) fn yank_selected(&mut self) {
        let Some(id) = self.selected_id() else {
            self.status = "복사할 항목이 없어요".into();
            return;
        };
        let text = self.yank_text(id);
        let line_count = text.lines().count();
        self.status = match clipboard::copy(&text) {
            Ok(()) => format!("복사됨 ({line_count}줄)"),
            Err(message) => message,
        };
    }

    pub(super) fn yank_text(&self, id: TodoId) -> String {
        let base_depth = self.depth_of(id);
        tree::subtree_ids(&self.todos, id)
            .into_iter()
            .filter_map(|id| self.find(id))
            .map(|todo| self.yank_line(todo, base_depth))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn yank_line(&self, todo: &Todo, base_depth: usize) -> String {
        let indent = "  ".repeat(self.depth_of(todo.id).saturating_sub(base_depth));
        let check = todo.check_mark();
        let text = todo.text.replace(['\n', '\r'], " ");
        format!("{indent}- [{check}] {text}")
    }
}
