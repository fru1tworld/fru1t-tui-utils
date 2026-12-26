use chrono::NaiveDate;

use super::{App, RowKey};
use crate::domain::{EntryId, TilEntry};
use crate::error::{Error, Result};

pub(super) enum UndoOperation {
    DeleteCreated {
        entry_id: EntryId,
    },
    RestoreDeleted {
        entry: TilEntry,
    },
    RestoreContent {
        entry_id: EntryId,
        content: String,
    },
    RestoreRecordedAt {
        entry_id: EntryId,
        recorded_at: i64,
        date_to_show: NaiveDate,
    },
}

/// 연산을 적용한 결과: 그 연산을 다시 뒤집는 역연산과 화면에서 보여 줄 위치.
struct Applied {
    inverse: UndoOperation,
    preferred_row: RowKey,
    date_to_show: Option<NaiveDate>,
}

impl App {
    pub(super) fn undo(&mut self) -> Result<()> {
        let Some(operation) = self.undo_history.latest() else {
            self.status = "되돌릴 작업이 없어요".into();
            return Ok(());
        };
        let applied = self.apply_operation(operation)?;
        self.undo_history.undo(applied.inverse);
        self.show_applied(applied.preferred_row, applied.date_to_show)?;
        self.status = format!("되돌림 (남은 {}개)", self.undo_history.len());
        Ok(())
    }

    pub(super) fn redo(&mut self) -> Result<()> {
        let Some(operation) = self.undo_history.latest_redo() else {
            self.status = "다시 실행할 작업이 없어요".into();
            return Ok(());
        };
        let applied = self.apply_operation(operation)?;
        self.undo_history.redo(applied.inverse);
        self.show_applied(applied.preferred_row, applied.date_to_show)?;
        self.status = format!("다시 실행 (남은 {}개)", self.undo_history.redo_len());
        Ok(())
    }

    /// 역연산은 적용 전의 상태로 만들어야 하므로, 덮어쓸 값은 적용하기 전에 읽어 둔다.
    fn apply_operation(&self, operation: &UndoOperation) -> Result<Applied> {
        match *operation {
            UndoOperation::DeleteCreated { entry_id } => {
                let entry = self.repository.delete(entry_id)?;
                Ok(Applied {
                    inverse: UndoOperation::RestoreDeleted { entry },
                    preferred_row: RowKey::Date(self.selected_date),
                    date_to_show: None,
                })
            }
            UndoOperation::RestoreDeleted { ref entry } => {
                self.repository.restore(entry)?;
                Ok(Applied {
                    inverse: UndoOperation::DeleteCreated { entry_id: entry.id },
                    preferred_row: RowKey::Entry(entry.id),
                    date_to_show: None,
                })
            }
            UndoOperation::RestoreContent {
                entry_id,
                ref content,
            } => {
                let current = self.repository.find(entry_id)?;
                self.repository.update_content(entry_id, content)?;
                Ok(Applied {
                    inverse: UndoOperation::RestoreContent {
                        entry_id,
                        content: current.content,
                    },
                    preferred_row: RowKey::Entry(entry_id),
                    date_to_show: None,
                })
            }
            UndoOperation::RestoreRecordedAt {
                entry_id,
                recorded_at,
                date_to_show,
            } => {
                let current = self.repository.find(entry_id)?;
                let current_date = current
                    .recorded_date()
                    .ok_or(Error::UnrepresentableRecordedAt(entry_id))?;
                self.repository.set_recorded_at(entry_id, recorded_at)?;
                Ok(Applied {
                    inverse: UndoOperation::RestoreRecordedAt {
                        entry_id,
                        recorded_at: current.recorded_at,
                        date_to_show: current_date,
                    },
                    preferred_row: RowKey::Entry(entry_id),
                    date_to_show: Some(date_to_show),
                })
            }
        }
    }

    fn show_applied(
        &mut self,
        preferred_row: RowKey,
        date_to_show: Option<NaiveDate>,
    ) -> Result<()> {
        if let Some(date) = date_to_show {
            self.selected_date = date;
        }
        self.refresh(Some(preferred_row))
    }
}

#[cfg(test)]
mod tests {
    use tui_input::Input;

    use super::*;
    use crate::action::Action;
    use crate::db::SqliteTilRepository;

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 9, day).unwrap()
    }

    fn app_on(date: NaiveDate) -> App {
        let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
        app.selected_date = date;
        app.refresh(Some(RowKey::Date(date))).unwrap();
        app
    }

    /// 기록을 추가하고 그 기록을 선택한 상태로 둔다.
    fn create(app: &mut App, content: &str) -> EntryId {
        app.input = Input::new(content.into());
        app.apply(Action::CommitInsert).unwrap();
        let Some(RowKey::Entry(entry_id)) = app.selected_row_key() else {
            panic!("추가한 기록이 선택되어야 한다");
        };
        entry_id
    }

    fn contents_on(app: &App, date: NaiveDate) -> Vec<String> {
        app.repository
            .entries_on(date)
            .unwrap()
            .into_iter()
            .map(|entry| entry.content)
            .collect()
    }

    #[test]
    fn create_is_undone_redone_and_undone_again() {
        let mut app = app_on(date(1));
        let entry_id = create(&mut app, "새 기록");

        app.apply(Action::Undo).unwrap();
        assert!(contents_on(&app, date(1)).is_empty());

        app.apply(Action::Redo).unwrap();
        assert_eq!(contents_on(&app, date(1)), ["새 기록"]);
        assert_eq!(app.selected_row_key(), Some(RowKey::Entry(entry_id)));
        assert_eq!(app.status, "다시 실행 (남은 0개)");

        app.apply(Action::Undo).unwrap();
        assert!(contents_on(&app, date(1)).is_empty());
    }

    #[test]
    fn edit_is_undone_redone_and_undone_again() {
        let mut app = app_on(date(1));
        create(&mut app, "처음 내용");
        app.apply(Action::OpenEdit).unwrap();
        app.edit_dialog.as_mut().unwrap().input = Input::new("고친 내용".into());
        app.apply(Action::CommitEditDialog).unwrap();

        app.apply(Action::Undo).unwrap();
        assert_eq!(contents_on(&app, date(1)), ["처음 내용"]);

        app.apply(Action::Redo).unwrap();
        assert_eq!(contents_on(&app, date(1)), ["고친 내용"]);

        app.apply(Action::Undo).unwrap();
        assert_eq!(contents_on(&app, date(1)), ["처음 내용"]);
    }

    #[test]
    fn delete_is_undone_redone_and_undone_again() {
        let mut app = app_on(date(1));
        let entry_id = create(&mut app, "지울 기록");
        let original = app.repository.find(entry_id).unwrap();
        app.apply(Action::Delete).unwrap();

        app.apply(Action::Undo).unwrap();
        assert_eq!(app.repository.find(entry_id).unwrap(), original);

        app.apply(Action::Redo).unwrap();
        assert!(contents_on(&app, date(1)).is_empty());

        app.apply(Action::Undo).unwrap();
        assert_eq!(app.repository.find(entry_id).unwrap(), original);
        assert_eq!(app.selected_row_key(), Some(RowKey::Entry(entry_id)));
    }

    #[test]
    fn move_is_undone_redone_and_undone_again() {
        let mut app = app_on(date(1));
        let entry_id = create(&mut app, "옮길 기록");
        let original = app.repository.find(entry_id).unwrap();
        app.apply(Action::MoveEntryByDays(1)).unwrap();
        let moved = app.repository.find(entry_id).unwrap();

        app.apply(Action::Undo).unwrap();
        assert_eq!(app.repository.find(entry_id).unwrap(), original);
        assert_eq!(app.selected_date, date(1));

        app.apply(Action::Redo).unwrap();
        assert_eq!(app.repository.find(entry_id).unwrap(), moved);
        assert_eq!(app.selected_date, date(2));
        assert_eq!(app.selected_row_key(), Some(RowKey::Entry(entry_id)));

        app.apply(Action::Undo).unwrap();
        assert_eq!(app.repository.find(entry_id).unwrap(), original);
        assert_eq!(app.selected_date, date(1));
    }

    #[test]
    fn several_undos_are_redone_in_reverse_order() {
        let mut app = app_on(date(1));
        create(&mut app, "첫째");
        create(&mut app, "둘째");
        app.apply(Action::Undo).unwrap();
        app.apply(Action::Undo).unwrap();

        app.apply(Action::Redo).unwrap();
        assert_eq!(contents_on(&app, date(1)), ["첫째"]);
        assert_eq!(app.status, "다시 실행 (남은 1개)");

        app.apply(Action::Redo).unwrap();
        assert_eq!(contents_on(&app, date(1)), ["첫째", "둘째"]);
    }

    #[test]
    fn a_new_change_discards_what_could_be_redone() {
        let mut app = app_on(date(1));
        create(&mut app, "되돌릴 기록");
        app.apply(Action::Undo).unwrap();
        create(&mut app, "새 변경");

        app.apply(Action::Redo).unwrap();

        assert_eq!(contents_on(&app, date(1)), ["새 변경"]);
        assert_eq!(app.status, "다시 실행할 작업이 없어요");
    }

    #[test]
    fn redo_without_an_undo_changes_nothing() {
        let mut app = app_on(date(1));
        create(&mut app, "기록");

        app.apply(Action::Redo).unwrap();

        assert_eq!(contents_on(&app, date(1)), ["기록"]);
        assert_eq!(app.status, "다시 실행할 작업이 없어요");
    }
}
