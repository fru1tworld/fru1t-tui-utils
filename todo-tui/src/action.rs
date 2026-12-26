use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tui_input::InputRequest;
use tui_kit::keys::{is_shift_enter, text_edit_request};
use tui_kit::mode::Mode;

use crate::app::App;
use crate::dialog::PopupKind;

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Quit,
    HoldTab,
    EnterInsert,
    EnterNormal,
    Input(InputRequest),
    CommitInsert,
    Select(isize),
    Reorder(isize),
    Indent,
    Outdent,
    Collapse,
    Expand,
    ToggleDone,
    Delete,
    Undo,
    Redo,
    OpenSearch,
    ClearSearch,
    ToggleHideDone,
    ToggleAppearance,
    Yank,
    SelectProject(usize),
    MoveProject(isize),
    MoveToProject(isize),
    OpenEdit,
    OpenSubtask,
    OpenNewProject,
    OpenRenameProject,
    DeleteProject,
    PopupInput(InputRequest),
    PopupCommit,
    PopupCancel,
}

pub(crate) enum Flow {
    Continue,
    Quit,
}

pub(crate) fn map_key(app: &App, key: KeyEvent) -> Option<Action> {
    if let Some(popup) = &app.popup {
        return popup_action(popup.kind, key);
    }
    if key.code == KeyCode::Tab {
        return Some(Action::HoldTab);
    }
    held_tab_action(app, key)
        .or_else(|| navigation_action(app, key))
        .or_else(|| mode_action(app, key))
}

fn popup_action(kind: PopupKind, key: KeyEvent) -> Option<Action> {
    use Action::*;

    match key.code {
        KeyCode::Esc => Some(PopupCancel),
        KeyCode::Enter if is_shift_enter(key) && kind.is_multiline() => {
            Some(PopupInput(InputRequest::InsertChar('\n')))
        }
        KeyCode::Enter => Some(PopupCommit),
        _ => text_edit_request(key).map(PopupInput),
    }
}

fn held_tab_action(app: &App, key: KeyEvent) -> Option<Action> {
    if !app.tab_held {
        return None;
    }
    match key.code {
        KeyCode::Left => Some(Action::MoveToProject(-1)),
        KeyCode::Right => Some(Action::MoveToProject(1)),
        _ => None,
    }
}

/// Arrow keys, which work the same in both modes.
fn navigation_action(app: &App, key: KeyEvent) -> Option<Action> {
    use Action::*;
    use KeyCode::{Down, Left, Right, Up};

    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let arrows_move_cursor = app.mode == Mode::Insert && !app.input.value().is_empty();

    match key.code {
        Left if ctrl && shift => Some(MoveToProject(-1)),
        Right if ctrl && shift => Some(MoveToProject(1)),
        Up if shift => Some(Reorder(-1)),
        Down if shift => Some(Reorder(1)),
        Left if shift && !arrows_move_cursor => Some(Indent),
        Right if shift && !arrows_move_cursor => Some(Outdent),
        Up => Some(Select(-1)),
        Down => Some(Select(1)),
        Left if !arrows_move_cursor => Some(Collapse),
        Right if !arrows_move_cursor => Some(Expand),
        _ => None,
    }
}

fn mode_action(app: &App, key: KeyEvent) -> Option<Action> {
    match app.mode {
        Mode::Insert => insert_mode_action(key),
        Mode::Normal => normal_mode_action(app, key),
    }
}

fn insert_mode_action(key: KeyEvent) -> Option<Action> {
    match key.code {
        KeyCode::Esc => Some(Action::EnterNormal),
        KeyCode::Enter => Some(Action::CommitInsert),
        _ => text_edit_request(key).map(Action::Input),
    }
}

fn normal_mode_action(app: &App, key: KeyEvent) -> Option<Action> {
    use Action::*;
    use KeyCode::{Char, Esc};

    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    Some(match key.code {
        Char('r') if ctrl => Redo,
        Esc if app.is_filtering() => ClearSearch,
        Char('/') => OpenSearch,
        Char('c') => ToggleHideDone,
        Char('T') => ToggleAppearance,
        Char('q') => Quit,
        Char('i' | 'a') | Esc => EnterInsert,
        Char('e') => OpenEdit,
        Char('s') => OpenSubtask,
        Char('d') => Delete,
        Char('u') => Undo,
        Char('y') => Yank,
        Char('n') => OpenNewProject,
        Char('r') => OpenRenameProject,
        Char('x') => DeleteProject,
        Char('<' | ',') => MoveToProject(-1),
        Char('>' | '.') => MoveToProject(1),
        Char('{' | '[') => MoveProject(-1),
        Char('}' | ']') => MoveProject(1),
        Char(digit @ '1'..='5') => SelectProject(digit as usize - '1' as usize),
        Char(' ') => ToggleDone,
        Char('j') => Select(1),
        Char('k') => Select(-1),
        Char('l') => Expand,
        Char('h') => Collapse,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use tui_input::Input;

    use super::*;
    use crate::db::Store;
    use crate::dialog::Popup;
    use crate::domain::ProjectId;

    fn app_with_popup(kind: PopupKind) -> App {
        let mut app = App::new(Store::open(std::path::Path::new(":memory:")).unwrap()).unwrap();
        app.popup = Some(Popup {
            kind,
            input: Input::default(),
        });
        app
    }

    #[test]
    fn shift_enter_adds_a_newline_only_in_multiline_popups() {
        let shift_enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT);

        let app = app_with_popup(PopupKind::NewProject);
        assert!(matches!(
            map_key(&app, shift_enter),
            Some(Action::PopupCommit)
        ));

        let app = app_with_popup(PopupKind::RenameProject { id: ProjectId(1) });
        assert!(matches!(
            map_key(&app, shift_enter),
            Some(Action::PopupCommit)
        ));

        let app = app_with_popup(PopupKind::AddSubtask {
            parent_id: crate::domain::TodoId(1),
        });
        assert!(matches!(
            map_key(&app, shift_enter),
            Some(Action::PopupInput(InputRequest::InsertChar('\n')))
        ));
    }
}
