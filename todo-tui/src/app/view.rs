use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use crate::domain::TodoId;
use crate::error::Result;
use crate::filter::filter_rows;

const SEARCH_CLEARED_NOTE: &str = " · 검색을 지웠어요";

impl App {
    pub(crate) fn is_filtering(&self) -> bool {
        !self.search.is_empty()
    }

    pub(super) fn rebuild_visible(&mut self) {
        self.rows = filter_rows(&self.todos, &self.search, self.hide_done);
    }

    /// Recomputes the rows after a filter change, keeping the cursor on the same to-do if it stays.
    fn refilter(&mut self) {
        let previously_selected = self.selected_id();
        self.rebuild_visible();
        self.select_id_or_keep(previously_selected);
    }

    pub(super) fn open_search(&mut self) {
        self.searching = true;
    }

    pub(super) fn clear_search(&mut self) {
        self.searching = false;
        self.search.clear();
        self.refilter();
        self.status = "검색을 지웠어요".into();
    }

    fn keep_search(&mut self) {
        self.searching = false;
        self.status = if self.is_filtering() {
            format!("검색 유지 중 ({}건) · Esc로 지워요", self.rows.match_count)
        } else {
            String::new()
        };
    }

    /// Keys typed into the search box edit the query before any app shortcut sees them.
    pub(super) fn handle_search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => self.keep_search(),
            KeyCode::Esc => self.clear_search(),
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Down => self.move_selection(1),
            _ => {
                if self.search.handle_key(key) {
                    self.refilter();
                }
            }
        }
    }

    /// Refuses actions that rearrange the tree while a search hides part of it.
    pub(super) fn blocked_by_search(&mut self) -> bool {
        if self.is_filtering() {
            self.status = "검색 중에는 구조를 바꿀 수 없어요 · Esc로 검색을 지워요".into();
        }
        self.is_filtering()
    }

    /// Selects `id`, dropping the search when it hides that to-do.
    /// Returns a note to append to the status when the search was dropped.
    pub(super) fn reveal(&mut self, id: TodoId) -> &'static str {
        let hidden_by_search = self.is_filtering() && self.row_of(id).is_none();
        if hidden_by_search {
            self.search.clear();
            self.rebuild_visible();
        }
        self.select_id_or_keep(Some(id));
        if hidden_by_search {
            SEARCH_CLEARED_NOTE
        } else {
            ""
        }
    }

    pub(super) fn toggle_hide_done(&mut self) -> Result<()> {
        self.store.set_hides_done(!self.hide_done)?;
        self.hide_done = !self.hide_done;
        self.refilter();
        self.status = if self.hide_done {
            format!("완료 항목 {}개를 숨겼어요", self.rows.hidden_done_count)
        } else {
            "완료 항목을 다시 보여요".into()
        };
        Ok(())
    }

    pub(super) fn toggle_appearance(&mut self) -> Result<()> {
        let appearance = self.appearance.toggled();
        self.store.save_appearance(appearance)?;
        self.appearance = appearance;
        self.status = format!("테마: {}", appearance.display_name());
        Ok(())
    }
}
