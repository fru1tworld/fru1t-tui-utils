use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tui_input::InputRequest;
use tui_kit::keys::text_edit_request;
use tui_kit::mode::Mode;

use crate::app::App;

pub(crate) enum Flow {
    Continue,
    Quit,
    Output(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Quit,
    Output,
    EnterInsert,
    EnterNormal,
    Input(InputRequest),
    CommitInsert,
    Select(isize),
    ToggleCollapse,
    BrowseWeek(i64),
    MoveEntryByDays(i64),
    BrowseToday,
    ToggleAppearance,
    OpenEdit,
    Delete,
    Undo,
    Redo,
    Yank,
    YankWeek,
    EditDialogInput(InputRequest),
    CommitEditDialog,
    CancelEditDialog,
    OpenDateJump,
    DateJumpInput(InputRequest),
    CommitDateJump,
    CancelDateJump,
    OpenSearch,
    SearchKey(KeyEvent),
    SearchSelect(isize),
    CommitSearch,
    CancelSearch,
}

pub(crate) fn map_key(app: &App, key: KeyEvent) -> Option<Action> {
    use Action::*;
    use KeyCode::{Char, Down, Enter, Esc, Left, Right, Up};

    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if app.edit_dialog.is_some() {
        return match key.code {
            Esc => Some(CancelEditDialog),
            Enter if shift => Some(EditDialogInput(InputRequest::InsertChar('\n'))),
            Enter => Some(CommitEditDialog),
            _ => text_edit_request(key).map(EditDialogInput),
        };
    }

    if app.date_jump.is_some() {
        return match key.code {
            Esc => Some(CancelDateJump),
            Enter => Some(CommitDateJump),
            _ => text_edit_request(key).map(DateJumpInput),
        };
    }
    if app.search.is_some() {
        return Some(match key.code {
            Esc => CancelSearch,
            Enter => CommitSearch,
            Up => SearchSelect(-1),
            Down => SearchSelect(1),
            _ => SearchKey(key),
        });
    }

    let has_draft = !app.input.value().is_empty();
    match app.mode {
        Mode::Insert => match key.code {
            Esc => Some(EnterNormal),
            Enter if shift => Some(Input(InputRequest::InsertChar('\n'))),
            Enter => Some(CommitInsert),
            Up => Some(Select(-1)),
            Down => Some(Select(1)),
            Left if !has_draft => Some(BrowseWeek(-1)),
            Right if !has_draft => Some(BrowseWeek(1)),
            _ => text_edit_request(key).map(Input),
        },
        Mode::Normal => Some(match key.code {
            Char('q') => Quit,
            Char('o') => Output,
            Char('i' | 'a') | Esc => EnterInsert,
            Char('e') => OpenEdit,
            Char('d') => Delete,
            Char('u') => Undo,
            Char('r') if ctrl => Redo,
            Char('y') => Yank,
            Char('Y') => YankWeek,
            Char('g') => OpenDateJump,
            Char('/') => OpenSearch,
            Char('t') => BrowseToday,
            Char('T') => ToggleAppearance,
            Enter | Char(' ') => ToggleCollapse,
            Up | Char('k') => Select(-1),
            Down | Char('j') => Select(1),
            Left if shift => MoveEntryByDays(-1),
            Right if shift => MoveEntryByDays(1),
            Left | Char('h') => BrowseWeek(-1),
            Right | Char('l') => BrowseWeek(1),
            _ => return None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::SqliteTilRepository;

    fn app() -> App {
        App::new(SqliteTilRepository::in_memory()).unwrap()
    }

    #[test]
    fn shift_enter_inserts_a_newline_instead_of_committing() {
        let app = app();
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT);

        assert_eq!(
            map_key(&app, key),
            Some(Action::Input(InputRequest::InsertChar('\n')))
        );
    }

    #[test]
    fn arrows_browse_weeks_when_insert_input_is_empty() {
        let app = app();

        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)),
            Some(Action::BrowseWeek(-1))
        );
        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Right, KeyModifiers::NONE)),
            Some(Action::BrowseWeek(1))
        );
    }

    #[test]
    fn arrows_browse_weeks_in_normal_mode() {
        let mut app = app();
        app.mode = Mode::Normal;

        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)),
            Some(Action::BrowseWeek(-1))
        );
        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Right, KeyModifiers::NONE)),
            Some(Action::BrowseWeek(1))
        );
    }

    #[test]
    fn normal_mode_keys_open_redo_week_copy_date_jump_and_search() {
        let mut app = app();
        app.mode = Mode::Normal;
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);

        assert_eq!(
            map_key(
                &app,
                KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL)
            ),
            Some(Action::Redo)
        );
        assert_eq!(map_key(&app, plain(KeyCode::Char('r'))), None);
        assert_eq!(map_key(&app, plain(KeyCode::Char('y'))), Some(Action::Yank));
        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT)),
            Some(Action::YankWeek)
        );
        assert_eq!(
            map_key(&app, plain(KeyCode::Char('g'))),
            Some(Action::OpenDateJump)
        );
        assert_eq!(
            map_key(&app, plain(KeyCode::Char('/'))),
            Some(Action::OpenSearch)
        );
    }

    #[test]
    fn insert_mode_types_the_new_shortcut_characters() {
        let app = app();

        for character in ['/', 'g', 'Y'] {
            assert_eq!(
                map_key(
                    &app,
                    KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)
                ),
                Some(Action::Input(InputRequest::InsertChar(character)))
            );
        }
    }

    #[test]
    fn search_input_takes_keys_before_app_shortcuts() {
        let mut app = app();
        app.mode = Mode::Normal;
        app.apply(Action::OpenSearch).unwrap();
        let quit_key = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);

        assert_eq!(map_key(&app, quit_key), Some(Action::SearchKey(quit_key)));
        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
            Some(Action::SearchSelect(1))
        );
        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            Some(Action::CommitSearch)
        );
        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Action::CancelSearch)
        );
    }

    #[test]
    fn date_jump_input_takes_keys_before_app_shortcuts() {
        let mut app = app();
        app.mode = Mode::Normal;
        app.apply(Action::OpenDateJump).unwrap();

        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE)),
            Some(Action::DateJumpInput(InputRequest::InsertChar('2')))
        );
        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            Some(Action::CommitDateJump)
        );
        assert_eq!(
            map_key(&app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Action::CancelDateJump)
        );
    }
}
