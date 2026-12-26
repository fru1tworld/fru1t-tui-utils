use ratatui::crossterm::event::KeyEvent;
use ratatui::widgets::ListState;
use tui_kit::search::SearchQuery;

use super::{App, RowKey};
use crate::domain::TilEntry;
use crate::error::{Error, Result};

/// 전체 기록 검색 창. 입력할 때마다 결과를 다시 조회한다.
#[derive(Default)]
pub(crate) struct SearchDialog {
    pub(crate) query: SearchQuery,
    pub(crate) results: Vec<TilEntry>,
    pub(crate) selection: ListState,
}

impl SearchDialog {
    fn selected_entry(&self) -> Option<&TilEntry> {
        self.results.get(self.selection.selected()?)
    }
}

impl App {
    pub(super) fn open_search(&mut self) {
        self.search = Some(SearchDialog::default());
        self.status = "검색어 입력 · ↑↓ 결과 선택 · Enter 이동 · Esc 취소".into();
    }

    pub(super) fn handle_search_key(&mut self, key: KeyEvent) -> Result<()> {
        let Some(dialog) = &mut self.search else {
            return Ok(());
        };
        if !dialog.query.handle_key(key) {
            return Ok(());
        }
        dialog.results = self.repository.search(dialog.query.text())?;
        let first_result = (!dialog.results.is_empty()).then_some(0);
        dialog.selection.select(first_result);
        Ok(())
    }

    pub(super) fn move_search_selection(&mut self, offset: isize) {
        let Some(dialog) = &mut self.search else {
            return;
        };
        if dialog.results.is_empty() {
            return;
        }
        let result_count = dialog.results.len() as isize;
        let current_index = dialog.selection.selected().unwrap_or(0) as isize;
        let next_index = (current_index + offset).rem_euclid(result_count) as usize;
        dialog.selection.select(Some(next_index));
    }

    pub(super) fn commit_search(&mut self) -> Result<()> {
        let Some(dialog) = self.search.take() else {
            return Ok(());
        };
        let Some(entry) = dialog.selected_entry() else {
            self.status = "검색 결과가 없어요".into();
            self.search = Some(dialog);
            return Ok(());
        };
        let date = entry
            .recorded_date()
            .ok_or(Error::UnrepresentableRecordedAt(entry.id))?;
        self.show_date(date, RowKey::Entry(entry.id))?;
        self.status = format!("{date} 기록으로 이동");
        Ok(())
    }

    pub(super) fn cancel_search(&mut self) {
        self.search = None;
        self.status = "취소됨".into();
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use super::*;
    use crate::action::{Action, map_key};
    use crate::db::SqliteTilRepository;
    use tui_kit::mode::Mode;

    fn press(app: &mut App, code: KeyCode) {
        let key = KeyEvent::new(code, KeyModifiers::NONE);
        if let Some(action) = map_key(app, key) {
            app.apply(action).unwrap();
        }
    }

    fn type_text(app: &mut App, text: &str) {
        for character in text.chars() {
            press(app, KeyCode::Char(character));
        }
    }

    fn app_in_normal_mode() -> App {
        let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
        app.mode = Mode::Normal;
        app
    }

    fn result_contents(app: &App) -> Vec<&str> {
        app.search
            .as_ref()
            .unwrap()
            .results
            .iter()
            .map(|entry| entry.content.as_str())
            .collect()
    }

    #[test]
    fn typing_searches_all_weeks_and_app_shortcuts_become_query_text() {
        let mut app = app_in_normal_mode();
        let old_date = NaiveDate::from_ymd_opt(2025, 1, 6).unwrap();
        app.repository
            .create_on(old_date, "Query 플랜 읽기")
            .unwrap();
        app.repository
            .create_on(app.selected_date, "관계없는 기록")
            .unwrap();

        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "query");

        assert_eq!(app.search.as_ref().unwrap().query.text(), "query");
        assert_eq!(result_contents(&app), ["Query 플랜 읽기"]);
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn confirming_a_result_shows_its_week_and_selects_the_entry() {
        let mut app = app_in_normal_mode();
        let old_date = NaiveDate::from_ymd_opt(2025, 1, 8).unwrap();
        let entry = app
            .repository
            .create_on(old_date, "서로게이트 페어")
            .unwrap();

        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "서로게이트");
        press(&mut app, KeyCode::Enter);

        assert!(app.search.is_none());
        assert_eq!(app.selected_date, old_date);
        assert_eq!(app.selected_row_key(), Some(RowKey::Entry(entry.id)));
        assert_eq!(app.status, "2025-01-08 기록으로 이동");
    }

    #[test]
    fn arrows_choose_among_results_and_wrap_around() {
        let mut app = app_in_normal_mode();
        let older = NaiveDate::from_ymd_opt(2025, 1, 6).unwrap();
        let newer = NaiveDate::from_ymd_opt(2025, 3, 3).unwrap();
        let older_entry = app.repository.create_on(older, "락 순서 1").unwrap();
        app.repository.create_on(newer, "락 순서 2").unwrap();

        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "락");
        assert_eq!(result_contents(&app), ["락 순서 2", "락 순서 1"]);
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Enter);

        assert_eq!(app.selected_row_key(), Some(RowKey::Entry(older_entry.id)));
    }

    #[test]
    fn confirming_without_results_keeps_the_search_open() {
        let mut app = app_in_normal_mode();
        let before = app.selected_date;

        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "없는 내용");
        press(&mut app, KeyCode::Enter);

        assert!(app.search.is_some());
        assert_eq!(app.selected_date, before);
        assert_eq!(app.status, "검색 결과가 없어요");
    }

    #[test]
    fn escape_cancels_the_search_without_moving() {
        let mut app = app_in_normal_mode();
        let before = app.selected_row_key();
        app.repository
            .create_on(NaiveDate::from_ymd_opt(2025, 1, 6).unwrap(), "기록")
            .unwrap();

        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "기록");
        press(&mut app, KeyCode::Esc);

        assert!(app.search.is_none());
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.selected_row_key(), before);
    }

    #[test]
    fn a_collapsed_date_is_expanded_to_reveal_the_result() {
        let mut app = app_in_normal_mode();
        let date = app.selected_date;
        let entry = app.repository.create_on(date, "접힌 날의 기록").unwrap();
        app.sync_external_changes().unwrap();
        app.apply(Action::ToggleCollapse).unwrap();

        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "접힌");
        press(&mut app, KeyCode::Enter);

        assert!(!app.is_collapsed(date));
        assert_eq!(app.selected_row_key(), Some(RowKey::Entry(entry.id)));
    }
}
