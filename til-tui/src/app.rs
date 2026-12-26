mod date_jump;
mod history;
mod search;

use std::collections::HashSet;

use chrono::{Duration, NaiveDate};
use ratatui::widgets::ListState;
use tui_input::Input;
use tui_kit::appearance::Appearance;
use tui_kit::clipboard;
use tui_kit::mode::Mode;
use tui_kit::undo::UndoHistory;

use self::history::UndoOperation;
pub(crate) use self::search::SearchDialog;
use crate::action::{Action, Flow};
use crate::appearance::DEFAULT_APPEARANCE;
use crate::db::SqliteTilRepository;
use crate::domain::{DateGroup, EntryId, TilEntry, group_by_date, today, validate_content};
use crate::error::{Error, Result};
use crate::output;
use crate::week::CalendarWeek;

const UNDO_LIMIT: usize = 5;

pub(crate) struct EditDialog {
    pub(crate) entry_id: EntryId,
    pub(crate) input: Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VisibleRow {
    Date {
        group_index: usize,
    },
    Entry {
        group_index: usize,
        entry_index: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKey {
    Date(NaiveDate),
    Entry(EntryId),
}

pub(crate) struct App {
    repository: SqliteTilRepository,
    pub(crate) selected_date: NaiveDate,
    pub(crate) date_groups: Vec<DateGroup>,
    pub(crate) visible_rows: Vec<VisibleRow>,
    pub(crate) selection: ListState,
    pub(crate) mode: Mode,
    pub(crate) input: Input,
    pub(crate) edit_dialog: Option<EditDialog>,
    pub(crate) date_jump: Option<Input>,
    pub(crate) search: Option<SearchDialog>,
    pub(crate) status: String,
    pub(crate) appearance: Appearance,
    collapsed_dates: HashSet<NaiveDate>,
    undo_history: UndoHistory<UndoOperation>,
    data_version: i64,
}

impl App {
    pub(crate) fn new(repository: SqliteTilRepository) -> Result<Self> {
        let today = today();
        let appearance = repository.appearance()?.unwrap_or(DEFAULT_APPEARANCE);
        let mut app = Self {
            repository,
            selected_date: today,
            date_groups: Vec::new(),
            visible_rows: Vec::new(),
            selection: ListState::default(),
            mode: Mode::Insert,
            input: Input::default(),
            edit_dialog: None,
            date_jump: None,
            search: None,
            status: String::new(),
            appearance,
            collapsed_dates: HashSet::new(),
            undo_history: UndoHistory::new(UNDO_LIMIT),
            data_version: 0,
        };
        app.refresh(Some(RowKey::Date(today)))?;
        Ok(app)
    }

    #[cfg(test)]
    pub(crate) fn repository_for_tests(&self) -> &SqliteTilRepository {
        &self.repository
    }

    pub(crate) fn sync_external_changes(&mut self) -> Result<()> {
        let current_version = self.repository.data_version()?;
        if current_version != self.data_version {
            self.refresh(self.selected_row_key())?;
        }
        Ok(())
    }

    pub(crate) fn apply(&mut self, action: Action) -> Result<Flow> {
        match action {
            Action::Quit => return Ok(Flow::Quit),
            Action::Output => return Ok(Flow::Output(self.formatted_output())),
            Action::EnterInsert => self.mode = Mode::Insert,
            Action::EnterNormal => self.mode = Mode::Normal,
            Action::Input(request) => {
                self.input.handle(request);
            }
            Action::CommitInsert => {
                if let Some(output) = self.commit_input()? {
                    return Ok(Flow::Output(output));
                }
            }
            Action::Select(offset) => self.move_selection(offset),
            Action::ToggleCollapse => self.toggle_selected_date(),
            Action::BrowseWeek(offset) => self.browse_week(offset)?,
            Action::MoveEntryByDays(offset) => self.move_selected_entry_by_days(offset)?,
            Action::BrowseToday => self.browse_today()?,
            Action::ToggleAppearance => self.toggle_appearance(),
            Action::OpenEdit => self.open_edit_dialog(),
            Action::Delete => self.delete_selected_entry()?,
            Action::Undo => self.undo()?,
            Action::Redo => self.redo()?,
            Action::Yank => self.copy_day_to_clipboard(),
            Action::YankWeek => self.copy_week_to_clipboard(),
            Action::EditDialogInput(request) => {
                if let Some(dialog) = &mut self.edit_dialog {
                    dialog.input.handle(request);
                }
            }
            Action::CommitEditDialog => self.commit_edit_dialog()?,
            Action::CancelEditDialog => {
                self.edit_dialog = None;
                self.status = "취소됨".into();
            }
            Action::OpenDateJump => self.open_date_jump(),
            Action::DateJumpInput(request) => {
                if let Some(input) = &mut self.date_jump {
                    input.handle(request);
                }
            }
            Action::CommitDateJump => self.commit_date_jump()?,
            Action::CancelDateJump => self.cancel_date_jump(),
            Action::OpenSearch => self.open_search(),
            Action::SearchKey(key) => self.handle_search_key(key)?,
            Action::SearchSelect(offset) => self.move_search_selection(offset),
            Action::CommitSearch => self.commit_search()?,
            Action::CancelSearch => self.cancel_search(),
        }
        Ok(Flow::Continue)
    }

    fn toggle_appearance(&mut self) {
        self.appearance = self.appearance.toggled();
        let name = self.appearance.display_name();
        self.status = match self.repository.save_appearance(self.appearance) {
            Ok(()) => format!("{name} 테마"),
            Err(error) => format!("{name} 테마 · 저장 실패: {error}"),
        };
    }

    pub(crate) fn is_collapsed(&self, date: NaiveDate) -> bool {
        self.collapsed_dates.contains(&date)
    }

    pub(crate) fn selected_date_entries(&self) -> &[TilEntry] {
        self.date_groups
            .iter()
            .find(|group| group.date == self.selected_date)
            .map_or(&[], |group| group.entries.as_slice())
    }

    pub(crate) fn calendar_week(&self) -> CalendarWeek {
        CalendarWeek::containing(self.selected_date)
    }

    pub(crate) fn week_entry_count(&self) -> usize {
        self.date_groups
            .iter()
            .map(|group| group.entries.len())
            .sum()
    }

    fn selected_row(&self) -> Option<VisibleRow> {
        self.selection
            .selected()
            .and_then(|index| self.visible_rows.get(index))
            .copied()
    }

    fn selected_row_key(&self) -> Option<RowKey> {
        self.row_key(self.selected_row()?)
    }

    fn row_key(&self, row: VisibleRow) -> Option<RowKey> {
        match row {
            VisibleRow::Date { group_index } => self
                .date_groups
                .get(group_index)
                .map(|group| RowKey::Date(group.date)),
            VisibleRow::Entry {
                group_index,
                entry_index,
            } => self
                .entry_at(group_index, entry_index)
                .map(|entry| RowKey::Entry(entry.id)),
        }
    }

    fn row_index(&self, key: RowKey) -> Option<usize> {
        self.visible_rows
            .iter()
            .position(|row| self.row_key(*row) == Some(key))
    }

    fn entry_at(&self, group_index: usize, entry_index: usize) -> Option<&TilEntry> {
        self.date_groups.get(group_index)?.entries.get(entry_index)
    }

    fn find_entry(&self, id: EntryId) -> Option<&TilEntry> {
        self.date_groups
            .iter()
            .flat_map(|group| &group.entries)
            .find(|entry| entry.id == id)
    }

    fn selected_entry(&self) -> Option<&TilEntry> {
        let VisibleRow::Entry {
            group_index,
            entry_index,
        } = self.selected_row()?
        else {
            return None;
        };
        self.entry_at(group_index, entry_index)
    }

    fn refresh(&mut self, preferred_row: Option<RowKey>) -> Result<()> {
        let visible_week = self.calendar_week();
        self.date_groups = self.load_date_groups(visible_week)?;
        self.collapsed_dates
            .retain(|date| visible_week.contains(*date));
        self.rebuild_visible_rows();
        self.data_version = self.repository.data_version()?;
        self.select_row_or_selected_date(preferred_row);
        Ok(())
    }

    fn load_date_groups(&self, week: CalendarWeek) -> Result<Vec<DateGroup>> {
        let entries = self.repository.entries_between(week.start(), week.end())?;
        let mut recorded_groups = group_by_date(entries)?.into_iter().peekable();
        Ok(week
            .dates()
            .map(|date| {
                recorded_groups
                    .next_if(|group| group.date == date)
                    .unwrap_or_else(|| DateGroup {
                        date,
                        entries: Vec::new(),
                    })
            })
            .collect())
    }

    fn rebuild_visible_rows(&mut self) {
        self.visible_rows.clear();
        for (group_index, group) in self.date_groups.iter().enumerate() {
            self.visible_rows.push(VisibleRow::Date { group_index });
            if self.collapsed_dates.contains(&group.date) {
                continue;
            }
            let entry_rows = (0..group.entries.len()).map(|entry_index| VisibleRow::Entry {
                group_index,
                entry_index,
            });
            self.visible_rows.extend(entry_rows);
        }
    }

    fn select_row_or_selected_date(&mut self, preferred_row: Option<RowKey>) {
        let selected_date_row = RowKey::Date(self.selected_date);
        let selected_index = self
            .row_index(preferred_row.unwrap_or(selected_date_row))
            .or_else(|| self.row_index(selected_date_row))
            .or((!self.visible_rows.is_empty()).then_some(0));
        self.selection.select(selected_index);
        self.update_selected_date();
    }

    fn update_selected_date(&mut self) {
        if let Some(VisibleRow::Date { group_index } | VisibleRow::Entry { group_index, .. }) =
            self.selected_row()
            && let Some(group) = self.date_groups.get(group_index)
        {
            self.selected_date = group.date;
        }
    }

    fn move_selection(&mut self, offset: isize) {
        if self.visible_rows.is_empty() {
            return;
        }
        let row_count = self.visible_rows.len() as isize;
        let current_index = self.selection.selected().unwrap_or(0) as isize;
        let next_index = (current_index + offset).rem_euclid(row_count) as usize;
        self.selection.select(Some(next_index));
        self.update_selected_date();
    }

    fn toggle_selected_date(&mut self) {
        let Some(VisibleRow::Date { group_index }) = self.selected_row() else {
            return;
        };
        let date = self.date_groups[group_index].date;
        let was_collapsed = self.collapsed_dates.remove(&date);
        if !was_collapsed {
            self.collapsed_dates.insert(date);
        }
        self.rebuild_visible_rows();
        if let Some(index) = self.row_index(RowKey::Date(date)) {
            self.selection.select(Some(index));
        }
        self.status = if was_collapsed {
            format!("{date} 펼침")
        } else {
            format!("{date} 접음")
        };
    }

    fn browse_week(&mut self, offset: i64) -> Result<()> {
        let week = self.calendar_week();
        let day_offset = self.selected_date - week.start();
        self.selected_date = week.shifted(offset).start() + day_offset;
        self.refresh(Some(RowKey::Date(self.selected_date)))?;
        self.status = self.calendar_week().label();
        Ok(())
    }

    fn browse_today(&mut self) -> Result<()> {
        let today = today();
        self.show_date(today, RowKey::Date(today))?;
        self.status = "오늘".into();
        Ok(())
    }

    /// `date`가 속한 주로 이동해 그 날짜를 펼치고 `preferred_row`를 선택한다.
    fn show_date(&mut self, date: NaiveDate, preferred_row: RowKey) -> Result<()> {
        self.selected_date = date;
        self.collapsed_dates.remove(&date);
        self.refresh(Some(preferred_row))
    }

    fn move_selected_entry_by_days(&mut self, offset: i64) -> Result<()> {
        let Some(entry_id) = self.selected_entry().map(|entry| entry.id) else {
            self.status = "옮길 기록을 선택하세요".into();
            return Ok(());
        };
        let source_date = self.selected_date;
        let target_date = source_date + Duration::days(offset);
        let recorded_at = self.repository.move_to_date(entry_id, target_date)?;
        self.undo_history
            .remember(UndoOperation::RestoreRecordedAt {
                entry_id,
                recorded_at,
                date_to_show: source_date,
            });

        self.selected_date = target_date;
        self.collapsed_dates.remove(&target_date);
        self.refresh(Some(RowKey::Entry(entry_id)))?;
        self.status = format!("{target_date}로 옮김 (u 되돌리기)");
        Ok(())
    }

    fn commit_input(&mut self) -> Result<Option<String>> {
        let input = self.input.value().trim().to_owned();
        self.input.reset();
        if input.is_empty() {
            return Ok(None);
        }
        if input == "out" {
            return Ok(Some(self.formatted_output()));
        }

        let entry = self.repository.create_on(self.selected_date, &input)?;
        self.undo_history
            .remember(UndoOperation::DeleteCreated { entry_id: entry.id });
        self.collapsed_dates.remove(&self.selected_date);
        self.refresh(Some(RowKey::Entry(entry.id)))?;
        self.status = format!("{}에 추가됨", self.selected_date);
        Ok(None)
    }

    fn open_edit_dialog(&mut self) {
        let Some(entry) = self.selected_entry() else {
            self.status = "편집할 기록을 선택하세요".into();
            return;
        };
        self.edit_dialog = Some(EditDialog {
            entry_id: entry.id,
            input: Input::new(entry.content.clone()),
        });
        self.status = "Enter 저장 · Shift+Enter 개행 · Esc 취소".into();
    }

    fn commit_edit_dialog(&mut self) -> Result<()> {
        let Some(dialog) = self.edit_dialog.take() else {
            return Ok(());
        };
        let content = match validate_content(dialog.input.value()) {
            Ok(content) => content.to_owned(),
            Err(Error::InvalidInput(message)) => {
                self.status = message;
                self.edit_dialog = Some(dialog);
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let original_content = self
            .find_entry(dialog.entry_id)
            .ok_or(Error::EntryNotFound(dialog.entry_id))?
            .content
            .clone();

        self.repository.update_content(dialog.entry_id, &content)?;
        self.undo_history.remember(UndoOperation::RestoreContent {
            entry_id: dialog.entry_id,
            content: original_content,
        });
        self.refresh(Some(RowKey::Entry(dialog.entry_id)))?;
        self.status = "수정됨 (u 되돌리기)".into();
        Ok(())
    }

    fn delete_selected_entry(&mut self) -> Result<()> {
        let Some(entry_id) = self.selected_entry().map(|entry| entry.id) else {
            self.status = "삭제할 기록을 선택하세요".into();
            return Ok(());
        };
        let date = self.selected_date;
        let deleted_entry = self.repository.delete(entry_id)?;
        self.undo_history.remember(UndoOperation::RestoreDeleted {
            entry: deleted_entry,
        });
        self.refresh(Some(RowKey::Date(date)))?;
        self.status = "삭제됨 (u 되돌리기)".into();
        Ok(())
    }

    fn copy_day_to_clipboard(&mut self) {
        let output = self.formatted_output();
        let entry_count = self.selected_date_entries().len();
        self.status = match clipboard::copy(&output) {
            Ok(()) => format!("{} 기록 {}개 복사됨", self.selected_date, entry_count),
            Err(message) => message,
        };
    }

    fn copy_week_to_clipboard(&mut self) {
        let entry_count = self.week_entry_count();
        if entry_count == 0 {
            self.status = "복사할 기록이 없어요".into();
            return;
        }
        let label = self.calendar_week().label();
        self.status = match clipboard::copy(&self.formatted_week_output()) {
            Ok(()) => format!("{label} 기록 {entry_count}개 복사됨"),
            Err(message) => message,
        };
    }

    fn formatted_week_output(&self) -> String {
        output::format_days_as_markdown(&self.date_groups)
    }

    fn formatted_output(&self) -> String {
        output::format_day_as_markdown(self.selected_date, self.selected_date_entries())
    }
}

#[cfg(test)]
mod tests;
