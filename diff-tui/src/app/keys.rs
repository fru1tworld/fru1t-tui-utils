use anyhow::Result;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{
    App, BranchPicker, Dialog, ExpandedDirectory, Focus, HunkDirection, KeyOutcome,
    review::ReviewDirection,
};
use crate::git::Mode;

const HORIZONTAL_SCROLL_STEP: u16 = 8;

impl App {
    pub fn handle(&mut self, key: KeyEvent) -> Result<KeyOutcome> {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            return Ok(KeyOutcome::Quit);
        }
        self.error = None;
        self.notice = None;
        if let Some(dialog) = self.dialog.take() {
            self.handle_dialog(dialog, key)?;
        } else if self.searching {
            self.handle_search_key(key)?;
        } else if control {
            self.handle_control_key(key.code)?;
        } else {
            return self.handle_key(key.code);
        }
        Ok(KeyOutcome::Continue)
    }

    fn handle_search_key(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Esc => {
                self.searching = false;
                self.query.clear();
            }
            KeyCode::Enter => {
                self.searching = false;
                return Ok(());
            }
            KeyCode::Backspace => {
                self.query.pop();
            }
            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.query.push(ch);
            }
            _ => return Ok(()),
        }
        self.refilter()
    }

    fn handle_control_key(&mut self, code: KeyCode) -> Result<()> {
        match code {
            KeyCode::Char('d') => self.move_vertical(self.half_page()),
            KeyCode::Char('u') => self.move_vertical(-self.half_page()),
            _ => Ok(()),
        }
    }

    fn handle_key(&mut self, code: KeyCode) -> Result<KeyOutcome> {
        let files_focused = self.focus == Focus::Files;
        match code {
            KeyCode::Char('q') => return Ok(KeyOutcome::Quit),
            KeyCode::Tab | KeyCode::BackTab => self.focus = self.focus.toggled(),
            KeyCode::Enter if files_focused => {
                self.open_tree_entry(ExpandedDirectory::Collapse)?;
            }
            KeyCode::Right | KeyCode::Char('l') if files_focused => {
                self.open_tree_entry(ExpandedDirectory::Descend)?;
            }
            KeyCode::Left | KeyCode::Char('h') if files_focused => self.collapse_tree_entry(),
            KeyCode::Char('h') => self.focus = Focus::Files,
            KeyCode::Down | KeyCode::Char('j') => self.move_vertical(1)?,
            KeyCode::Up | KeyCode::Char('k') => self.move_vertical(-1)?,
            KeyCode::PageDown | KeyCode::Char(' ') => self.move_vertical(self.page())?,
            KeyCode::PageUp => self.move_vertical(-self.page())?,
            KeyCode::Char('n') => self.move_file(1)?,
            KeyCode::Char('p') => self.move_file(-1)?,
            KeyCode::Char('x') => self.toggle_reviewed(),
            KeyCode::Char('N') => self.jump_unreviewed(ReviewDirection::Next)?,
            KeyCode::Char('P') => self.jump_unreviewed(ReviewDirection::Previous)?,
            KeyCode::Char('y') => self.copy_path(),
            KeyCode::Home | KeyCode::Char('g') => self.move_vertical(isize::MIN)?,
            KeyCode::End | KeyCode::Char('G') => self.move_vertical(isize::MAX)?,
            KeyCode::Left => {
                self.horizontal_scroll = self
                    .horizontal_scroll
                    .saturating_sub(HORIZONTAL_SCROLL_STEP);
            }
            KeyCode::Right => {
                self.horizontal_scroll = self
                    .horizontal_scroll
                    .saturating_add(HORIZONTAL_SCROLL_STEP);
            }
            KeyCode::Char(']') => self.jump_hunk(HunkDirection::Next),
            KeyCode::Char('[') => self.jump_hunk(HunkDirection::Previous),
            KeyCode::Char('v') => self.display.mode = self.display.mode.toggled(),
            KeyCode::Char('i') => {
                self.display.indentation = self.display.indentation.toggled();
                self.horizontal_scroll = 0;
            }
            KeyCode::Char('I') => self.display.guides = self.display.guides.toggled(),
            KeyCode::Char('t') => {
                self.test_files = self.test_files.toggled();
                self.refilter()?;
            }
            KeyCode::Char('T') => self.set_appearance(self.display.appearance.toggled()),
            KeyCode::Char('/') => self.start_search()?,
            KeyCode::Esc => self.clear_query()?,
            KeyCode::Char('r') => self.reload(),
            KeyCode::Char('W') => {
                self.whitespace = self.whitespace.toggled();
                self.reload();
            }
            KeyCode::Char('+' | '=') => self.set_context(self.context.widened()),
            KeyCode::Char('-') => self.set_context(self.context.narrowed()),
            KeyCode::Char('m') => self.toggle_branch_base()?,
            KeyCode::Char('w') => self.switch_mode(Mode::Working)?,
            KeyCode::Char('s') => self.switch_mode(Mode::Staged)?,
            KeyCode::Char('u') => self.switch_mode(Mode::Unstaged)?,
            KeyCode::Char('b') => {
                let picker = BranchPicker::new(self.repo.branches()?, self.branch_base);
                self.dialog = Some(Dialog::Branches(picker));
            }
            KeyCode::Char('?') => self.dialog = Some(Dialog::Help),
            _ => {}
        }
        Ok(KeyOutcome::Continue)
    }

    fn handle_dialog(&mut self, dialog: Dialog, key: KeyEvent) -> Result<()> {
        match dialog {
            Dialog::Help => {
                let closes_help = matches!(
                    key.code,
                    KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter
                );
                if !closes_help {
                    self.dialog = Some(Dialog::Help);
                }
                Ok(())
            }
            Dialog::Branches(picker) => self.handle_branch_picker(picker, key),
        }
    }

    fn handle_branch_picker(&mut self, mut picker: BranchPicker, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Esc => return Ok(()),
            KeyCode::Down => picker.move_selection(1),
            KeyCode::Up => picker.move_selection(-1),
            KeyCode::Enter => {
                if let Some(mode) = picker.confirm() {
                    return self.switch_mode(mode);
                }
            }
            KeyCode::Backspace => picker.pop_query(),
            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                picker.push_query(ch);
            }
            _ => {}
        }
        self.dialog = Some(Dialog::Branches(picker));
        Ok(())
    }

    fn start_search(&mut self) -> Result<()> {
        self.focus = Focus::Files;
        self.searching = true;
        self.clear_query()
    }

    fn clear_query(&mut self) -> Result<()> {
        self.query.clear();
        self.refilter()
    }

    fn page(&self) -> isize {
        self.page_height as isize
    }

    fn half_page(&self) -> isize {
        (self.page_height / 2).max(1) as isize
    }
}
