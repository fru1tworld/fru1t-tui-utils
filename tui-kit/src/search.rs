//! Case-insensitive substring filtering and the query box that drives it.

use ratatui::crossterm::event::KeyEvent;
use tui_input::Input;

use crate::keys::text_edit_request;

/// Whether `text` contains `query`, ignoring letter case. An empty query matches everything.
pub fn contains_ignore_case(text: &str, query: &str) -> bool {
    contains_folded(text, &query.to_lowercase())
}

fn contains_folded(text: &str, folded_query: &str) -> bool {
    folded_query.is_empty() || text.to_lowercase().contains(folded_query)
}

/// Editable search query that filters text by case-insensitive substring.
///
/// Draw [`input`](Self::input) with [`input_box`](crate::input::input_box) and
/// [`input_cursor`](crate::input::input_cursor) while the user is typing.
#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    input: Input,
    folded: String,
}

impl SearchQuery {
    pub fn new() -> Self {
        Self::default()
    }

    /// The query as typed.
    pub fn text(&self) -> &str {
        self.input.value()
    }

    /// The text box state, for rendering and cursor placement.
    pub fn input(&self) -> &Input {
        &self.input
    }

    /// Whether no query is set, in which case everything matches.
    pub fn is_empty(&self) -> bool {
        self.folded.is_empty()
    }

    /// Replaces the query and moves the cursor to its end.
    pub fn set(&mut self, text: impl Into<String>) {
        self.input = Input::new(text.into());
        self.refold();
    }

    /// Removes the query so everything matches again.
    pub fn clear(&mut self) {
        self.input.reset();
        self.folded.clear();
    }

    /// Applies a readline-style editing key and reports whether the query text changed.
    ///
    /// Keys that are not text edits, such as Enter and Esc, are left to the caller.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        let Some(request) = text_edit_request(key) else {
            return false;
        };
        let changed = self
            .input
            .handle(request)
            .is_some_and(|change| change.value);
        if changed {
            self.refold();
        }
        changed
    }

    /// Whether `text` contains the query, ignoring letter case.
    pub fn matches(&self, text: &str) -> bool {
        contains_folded(text, &self.folded)
    }

    /// Whether any of `texts` contains the query, for items searched across several fields.
    pub fn matches_any<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        self.is_empty() || texts.into_iter().any(|text| self.matches(text))
    }

    fn refold(&mut self) {
        self.folded = self.input.value().to_lowercase();
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use super::*;

    fn press(query: &mut SearchQuery, code: KeyCode) -> bool {
        query.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn substring_match_ignores_case_and_handles_hangul() {
        assert!(contains_ignore_case("Fix README.md", "readme"));
        assert!(contains_ignore_case("결제 API 점검", "api 점"));
        assert!(contains_ignore_case("ÉCOLE", "école"));
        assert!(!contains_ignore_case("결제 API 점검", "정산"));
        assert!(contains_ignore_case("anything", ""));
    }

    #[test]
    fn empty_query_matches_everything() {
        let query = SearchQuery::new();
        assert!(query.is_empty());
        assert!(query.matches("무엇이든"));
        assert!(query.matches_any([]));
    }

    #[test]
    fn typing_updates_the_query_and_reports_changes() {
        let mut query = SearchQuery::new();
        assert!(press(&mut query, KeyCode::Char('R')));
        assert!(press(&mut query, KeyCode::Char('u')));
        assert!(press(&mut query, KeyCode::Char('x')));
        assert!(press(&mut query, KeyCode::Backspace));
        assert_eq!(query.text(), "Ru");
        assert!(query.matches("learn rust"));
        assert!(!query.matches("learn go"));

        assert!(!press(&mut query, KeyCode::Left));
        assert!(!press(&mut query, KeyCode::Enter));
        assert!(!press(&mut query, KeyCode::Esc));
        assert_eq!(query.text(), "Ru");
    }

    #[test]
    fn set_and_clear_replace_the_query() {
        let mut query = SearchQuery::new();
        query.set("한글");
        assert_eq!(query.text(), "한글");
        assert_eq!(query.input().cursor(), 2);
        assert!(query.matches("한글 검색"));

        query.clear();
        assert!(query.is_empty());
        assert_eq!(query.text(), "");
        assert!(query.matches("아무 글"));
    }

    #[test]
    fn matches_any_checks_every_field() {
        let mut query = SearchQuery::new();
        query.set("메모");
        assert!(query.matches_any(["제목", "본문 메모"]));
        assert!(!query.matches_any(["제목", "본문"]));
        assert!(!query.matches_any([]));
    }
}
