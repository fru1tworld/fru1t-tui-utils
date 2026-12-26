use tui_input::Input;

use super::{App, RowKey};
use crate::domain::parse_date;
use crate::error::{Error, Result};

impl App {
    pub(super) fn open_date_jump(&mut self) {
        self.date_jump = Some(Input::default());
        self.status = "YYYY-MM-DD, today, yesterday · Enter 이동 · Esc 취소".into();
    }

    pub(super) fn commit_date_jump(&mut self) -> Result<()> {
        let Some(input) = self.date_jump.take() else {
            return Ok(());
        };
        let date = match parse_date(input.value()) {
            Ok(date) => date,
            Err(Error::InvalidInput(message)) => {
                self.status = message;
                self.date_jump = Some(input);
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        self.show_date(date, RowKey::Date(date))?;
        self.status = format!("{date}로 이동");
        Ok(())
    }

    pub(super) fn cancel_date_jump(&mut self) {
        self.date_jump = None;
        self.status = "취소됨".into();
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::action::Action;
    use crate::db::SqliteTilRepository;
    use crate::domain::today;

    fn jump(app: &mut App, text: &str) {
        app.apply(Action::OpenDateJump).unwrap();
        app.date_jump = Some(Input::new(text.into()));
        app.apply(Action::CommitDateJump).unwrap();
    }

    #[test]
    fn jumping_to_a_date_shows_its_week_and_selects_the_day() {
        let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
        let date = NaiveDate::from_ymd_opt(2026, 9, 2).unwrap();

        jump(&mut app, " 2026-09-02 ");

        assert!(app.date_jump.is_none());
        assert_eq!(app.selected_date, date);
        assert_eq!(app.selected_row_key(), Some(RowKey::Date(date)));
        assert_eq!(app.calendar_week().label(), "2026년 9월 1주차");
        assert_eq!(app.status, "2026-09-02로 이동");
    }

    #[test]
    fn jumping_expands_a_collapsed_target_date() {
        let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
        let today = today();
        app.apply(Action::ToggleCollapse).unwrap();
        assert!(app.is_collapsed(today));

        jump(&mut app, "오늘");

        assert!(!app.is_collapsed(today));
        assert_eq!(app.selected_date, today);
    }

    #[test]
    fn invalid_date_keeps_the_dialog_open_and_explains_the_format() {
        let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
        let before = app.selected_date;

        jump(&mut app, "2026-13-40");

        assert_eq!(app.date_jump.as_ref().unwrap().value(), "2026-13-40");
        assert_eq!(app.selected_date, before);
        assert_eq!(
            app.status,
            "날짜는 today, yesterday 또는 YYYY-MM-DD로 입력하세요"
        );
    }

    #[test]
    fn cancelling_closes_the_dialog_without_moving() {
        let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
        let before = app.selected_date;
        app.apply(Action::OpenDateJump).unwrap();

        app.apply(Action::CancelDateJump).unwrap();

        assert!(app.date_jump.is_none());
        assert_eq!(app.selected_date, before);
    }
}
