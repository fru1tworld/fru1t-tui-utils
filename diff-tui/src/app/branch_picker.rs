use ratatui::widgets::ListState;

use crate::git::{BranchBase, Mode};

pub struct BranchPicker {
    pub branches: Vec<String>,
    pub from: Option<String>,
    pub base: BranchBase,
    pub query: String,
    pub state: ListState,
}

impl BranchPicker {
    pub(super) fn new(branches: Vec<String>, base: BranchBase) -> Self {
        Self {
            branches,
            base,
            from: None,
            query: String::new(),
            state: ListState::default().with_selected(Some(0)),
        }
    }

    pub fn matching(&self) -> impl Iterator<Item = &str> {
        let query = self.query.to_lowercase();
        self.branches
            .iter()
            .filter(move |name| name.to_lowercase().contains(&query))
            .map(String::as_str)
    }

    fn selected_branch(&self) -> Option<String> {
        self.matching()
            .nth(self.state.selected().unwrap_or(0))
            .map(str::to_owned)
    }

    pub(super) fn move_selection(&mut self, delta: isize) {
        let last = self.matching().count().saturating_sub(1);
        self.state.select(Some(
            self.state
                .selected()
                .unwrap_or(0)
                .saturating_add_signed(delta)
                .min(last),
        ));
    }

    fn reset_selection(&mut self) {
        self.state.select(Some(0));
    }

    pub(super) fn push_query(&mut self, ch: char) {
        self.query.push(ch);
        self.reset_selection();
    }

    pub(super) fn pop_query(&mut self) {
        self.query.pop();
        self.reset_selection();
    }

    /// 첫 선택은 FROM으로 기억하고, 두 번째 선택에서 비교할 범위를 돌려준다.
    pub(super) fn confirm(&mut self) -> Option<Mode> {
        let chosen = self.selected_branch()?;
        match self.from.take() {
            Some(from) => Some(Mode::Branches {
                from,
                to: chosen,
                base: self.base,
            }),
            None => {
                self.from = Some(chosen);
                self.query.clear();
                self.reset_selection();
                None
            }
        }
    }
}
