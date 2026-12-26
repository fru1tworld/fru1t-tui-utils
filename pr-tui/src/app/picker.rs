//! 불러온 PR에서 뽑은 조직이나 레포를 골라 범위를 바꾸는 선택 창.

use std::collections::BTreeMap;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tui_kit::search::SearchQuery;

use super::{App, Flow};
use crate::pr::{PullRequest, Repository, Scope};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickerKind {
    Organization,
    Repository,
}

impl PickerKind {
    pub(crate) fn noun(self) -> &'static str {
        match self {
            Self::Organization => "조직",
            Self::Repository => "레포",
        }
    }

    fn label_of(self, repository: &Repository) -> String {
        match self {
            Self::Organization => repository.owner.clone(),
            Self::Repository => repository.name_with_owner(),
        }
    }

    fn scope(self, label: &str) -> Scope {
        match self {
            Self::Organization => Scope::Organization(label.to_owned()),
            Self::Repository => Scope::Repository(Repository::from_name_with_owner(label)),
        }
    }
}

/// 고를 수 있는 조직이나 레포 하나와 거기에 열린 내 PR 수.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    pub label: String,
    pub count: usize,
}

pub(crate) struct Picker {
    pub kind: PickerKind,
    choices: Vec<Choice>,
    /// 항목을 이름으로 좁히는 입력.
    pub query: SearchQuery,
    /// 좁혀진 항목 중 몇 번째인지.
    pub selected: usize,
}

impl Picker {
    /// 항목은 이름순이다.
    fn new(kind: PickerKind, pull_requests: &[PullRequest]) -> Self {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for pull_request in pull_requests {
            *counts
                .entry(kind.label_of(&pull_request.repository))
                .or_default() += 1;
        }
        Self {
            kind,
            choices: counts
                .into_iter()
                .map(|(label, count)| Choice { label, count })
                .collect(),
            query: SearchQuery::new(),
            selected: 0,
        }
    }

    /// 입력과 무관한 전체 항목 수.
    pub(crate) fn choice_count(&self) -> usize {
        self.choices.len()
    }

    /// 입력에 걸리는 항목.
    pub(crate) fn matches(&self) -> impl Iterator<Item = &Choice> {
        self.choices
            .iter()
            .filter(|choice| self.query.matches(&choice.label))
    }

    fn move_selection(&mut self, delta: isize) {
        let last = self.matches().count().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
    }

    fn picked_scope(&self) -> Option<Scope> {
        let choice = self.matches().nth(self.selected)?;
        Some(self.kind.scope(&choice.label))
    }
}

impl App {
    /// 고를 것이 없으면 창을 열지 않는다.
    pub(super) fn open_picker(&mut self, kind: PickerKind) {
        if self.pull_requests.is_empty() {
            self.status = "열린 PR이 없어 고를 것이 없어요".into();
            return;
        }
        self.picker = Some(Picker::new(kind, &self.pull_requests));
    }

    /// 선택 창이 열려 있는 동안의 키. 글자는 모두 입력으로 들어가고 단축키로 넘기지 않는다.
    pub(super) fn handle_picker_key(&mut self, key: KeyEvent) -> Flow {
        let Some(picker) = &mut self.picker else {
            return Flow::Continue;
        };
        if picker.query.handle_key(key) {
            picker.selected = 0;
            return Flow::Continue;
        }
        match key.code {
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Flow::Quit;
            }
            KeyCode::Up => picker.move_selection(-1),
            KeyCode::Down => picker.move_selection(1),
            KeyCode::Enter => self.confirm_picker(),
            KeyCode::Esc => self.picker = None,
            _ => {}
        }
        Flow::Continue
    }

    /// 입력에 걸리는 항목이 없으면 창을 열어 둔다.
    fn confirm_picker(&mut self) {
        let Some(scope) = self.picker.as_ref().and_then(Picker::picked_scope) else {
            return;
        };
        self.picker = None;
        self.set_scope(scope);
    }
}

#[cfg(test)]
mod tests {
    use tui_kit::appearance::Appearance;

    use super::*;
    use crate::app::tests::{
        app_with, organization, press, repository, sample, selected_number, type_text,
        visible_numbers,
    };

    fn choices(app: &App) -> Vec<(&str, usize)> {
        let picker = app.picker.as_ref().expect("선택 창이 닫혀 있음");
        picker
            .matches()
            .map(|choice| (choice.label.as_str(), choice.count))
            .collect()
    }

    #[test]
    fn the_organization_picker_lists_owners_with_their_pull_request_counts() {
        let mut app = sample();

        press(&mut app, KeyCode::Char('2'));

        assert_eq!(
            choices(&app),
            [("acme", 3), ("acme-global", 1), ("octocat", 1)]
        );
        assert_eq!(app.scope, Scope::All);
    }

    #[test]
    fn the_repository_picker_lists_every_repository_whatever_the_scope() {
        let mut app = sample();
        app.set_scope(organization("acme"));

        press(&mut app, KeyCode::Char('3'));

        assert_eq!(
            choices(&app),
            [
                ("acme-global/recon", 1),
                ("acme/api", 2),
                ("acme/web", 1),
                ("octocat/hello-world", 1)
            ]
        );
    }

    #[test]
    fn typing_narrows_the_choices_and_enter_picks_the_selected_one() {
        let mut app = sample();
        press(&mut app, KeyCode::Char('3'));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);

        type_text(&mut app, "ACME/");
        assert_eq!(choices(&app), [("acme/api", 2), ("acme/web", 1)]);
        assert_eq!(app.picker.as_ref().unwrap().selected, 0);

        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);

        assert!(app.picker.is_none());
        assert_eq!(app.scope, repository("acme/web"));
        assert_eq!(app.status, "레포 acme/web 보기");
        assert_eq!(visible_numbers(&app), [3]);
    }

    #[test]
    fn enter_on_an_organization_scopes_the_list_to_it() {
        let mut app = sample();
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Char('2'));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Up);

        press(&mut app, KeyCode::Enter);

        assert_eq!(app.scope, organization("acme"));
        assert_eq!(app.status, "조직 acme 보기");
        assert_eq!(visible_numbers(&app), [1, 2, 3]);
        assert_eq!(selected_number(&app), Some(1));
    }

    #[test]
    fn escape_closes_the_picker_without_changing_the_scope_or_quitting() {
        let mut app = sample();
        app.set_scope(organization("acme"));
        press(&mut app, KeyCode::Char('3'));
        type_text(&mut app, "octo");

        let flow = app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

        assert!(matches!(flow, Flow::Continue));
        assert!(app.picker.is_none());
        assert_eq!(app.scope, organization("acme"));
        assert!(app.search.is_empty());
    }

    #[test]
    fn enter_without_a_matching_choice_keeps_the_picker_open() {
        let mut app = sample();
        press(&mut app, KeyCode::Char('2'));
        type_text(&mut app, "없는조직");

        press(&mut app, KeyCode::Enter);

        assert!(choices(&app).is_empty());
        assert_eq!(app.scope, Scope::All);

        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        assert_eq!(choices(&app).len(), 3);
    }

    #[test]
    fn typing_in_the_picker_does_not_trigger_shortcuts() {
        let mut app = sample();
        press(&mut app, KeyCode::Char('2'));

        for character in "qjk123/fTry".chars() {
            let flow = app.handle_key(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE));
            assert!(matches!(flow, Flow::Continue));
        }

        let picker = app.picker.as_ref().unwrap();
        assert_eq!(picker.query.text(), "qjk123/fTry");
        assert_eq!(picker.kind, PickerKind::Organization);
        assert_eq!(app.scope, Scope::All);
        assert!(!app.searching);
        assert_eq!(app.appearance, Appearance::Dark);
        assert!(!app.is_loading());
        assert_eq!(selected_number(&app), Some(7));
        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Flow::Quit
        ));
    }

    #[test]
    fn the_picker_does_not_open_without_pull_requests() {
        let mut app = app_with(Vec::new());

        for key in ['2', '3'] {
            press(&mut app, KeyCode::Char(key));

            assert!(app.picker.is_none());
            assert_eq!(app.status, "열린 PR이 없어 고를 것이 없어요");
        }
    }
}
