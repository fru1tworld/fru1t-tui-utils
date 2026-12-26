//! 상세 패널에 나열한 참조를 고르고, 그 대상으로 건너뛴다.

use super::{App, open_in_browser};
use crate::pr::{PullRequest, ReferenceState, Scope};

const NO_REFERENCES: &str = "이 PR에는 참조가 없어요";

impl App {
    /// 선택한 PR의 참조 중 고른 것이 몇 번째인지. 따로 고르지 않았으면 첫 참조다.
    pub(crate) fn focused_reference(&self) -> usize {
        let Some(pull_request) = self.selected() else {
            return 0;
        };
        match &self.reference_focus {
            Some((url, index)) if *url == pull_request.url => {
                (*index).min(pull_request.reference_count().saturating_sub(1))
            }
            _ => 0,
        }
    }

    /// 마지막 참조 다음은 첫 참조다.
    pub(super) fn cycle_reference(&mut self, delta: isize) {
        let Some(pull_request) = self.selected() else {
            return;
        };
        let count = pull_request.reference_count();
        if count == 0 {
            self.status = NO_REFERENCES.into();
            return;
        }
        let next = (self.focused_reference() as isize + delta).rem_euclid(count as isize);
        self.reference_focus = Some((pull_request.url.clone(), next as usize));
    }

    /// 고른 참조가 내 열린 PR이면 목록에서 그 PR을 선택하고, 아니면 브라우저로 연다.
    pub(super) fn follow_reference(&mut self) {
        let Some(pull_request) = self.selected() else {
            return;
        };
        let Some(reference) = pull_request.references().nth(self.focused_reference()) else {
            self.status = NO_REFERENCES.into();
            return;
        };
        let (name, url) = (reference.short_name(), reference.url.clone());
        if reference.state == ReferenceState::Mine && self.select_anywhere(&url) {
            self.status = format!("{name} 로 이동했어요");
            return;
        }
        self.status = match open_in_browser(&url, self.launch) {
            Ok(()) => format!("{name} 브라우저에서 엶"),
            Err(reason) => format!("브라우저를 열 수 없어요: {reason}"),
        };
    }

    /// 주소가 `url`인 PR을 선택한다. 지금 범위나 검색어에 가려져 있으면 범위를 전체로 바꾸고 검색을 해제한다.
    fn select_anywhere(&mut self, url: &str) -> bool {
        let is_target = |pull_request: &PullRequest| pull_request.url == url;
        let Some(index) = self.pull_requests.iter().position(is_target) else {
            return false;
        };
        if !self.scope.contains(&self.pull_requests[index].repository) {
            self.scope = Scope::All;
        }
        if !self.matches(&self.pull_requests[index]) {
            self.search.clear();
        }
        self.rebuild_rows();
        self.select_url(Some(url));
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use ratatui::crossterm::event::KeyCode;

    use super::*;
    use crate::app::tests::{
        app_with, launched, organization, press, pull_request, selected_number, visible_numbers,
    };
    use crate::pr::Reference;

    /// `pull_request`를 가리키는 참조.
    pub(crate) fn reference_to(pull_request: &PullRequest, state: ReferenceState) -> Reference {
        Reference {
            repository: pull_request.repository.clone(),
            number: pull_request.number,
            url: pull_request.url.clone(),
            title: Some(pull_request.title.clone()),
            state,
        }
    }

    /// acme/api #1이 내 PR acme/web #3과 남의 PR을 언급하고, 내 PR octocat/hello-world #9에게 언급된다.
    fn linked() -> App {
        let web = pull_request("acme/web", 3);
        let hello = pull_request("octocat/hello-world", 9);
        let outside = pull_request("octocat/spoon-knife", 40);
        let mut api = pull_request("acme/api", 1);
        api.mentions = vec![
            reference_to(&web, ReferenceState::Mine),
            reference_to(&outside, ReferenceState::Merged),
        ];
        api.mentioned_by = vec![reference_to(&hello, ReferenceState::Mine)];
        app_with(vec![api, web, hello])
    }

    #[test]
    fn the_first_reference_is_focused_until_tab_moves_on_and_wraps() {
        let mut app = linked();
        assert_eq!(app.focused_reference(), 0);

        press(&mut app, KeyCode::Tab);
        assert_eq!(app.focused_reference(), 1);
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Tab);
        assert_eq!(app.focused_reference(), 0);

        press(&mut app, KeyCode::BackTab);
        assert_eq!(app.focused_reference(), 2);
    }

    #[test]
    fn the_focus_starts_over_on_another_pull_request() {
        let mut app = linked();
        press(&mut app, KeyCode::Tab);

        press(&mut app, KeyCode::Down);
        assert_eq!(app.focused_reference(), 0);

        press(&mut app, KeyCode::Tab);
        assert_eq!(app.status, "이 PR에는 참조가 없어요");
    }

    #[test]
    fn following_a_reference_to_my_pull_request_selects_it() {
        let mut app = linked();

        press(&mut app, KeyCode::Char('f'));

        assert_eq!(selected_number(&app), Some(3));
        assert_eq!(app.status, "acme/web#3 로 이동했어요");
        assert!(launched().is_empty());
    }

    #[test]
    fn following_out_of_the_scope_and_the_filter_shows_every_pull_request() {
        let mut app = linked();
        app.set_scope(organization("acme"));
        app.search.set("PR 1");
        app.refilter();
        assert_eq!(visible_numbers(&app), [1]);
        press(&mut app, KeyCode::BackTab);

        press(&mut app, KeyCode::Char('f'));

        assert_eq!(app.scope, Scope::All);
        assert!(app.search.is_empty());
        assert_eq!(selected_number(&app), Some(9));
        assert_eq!(visible_numbers(&app), [1, 3, 9]);
    }

    #[test]
    fn following_inside_the_scope_keeps_the_scope() {
        let mut app = linked();
        app.set_scope(organization("acme"));

        press(&mut app, KeyCode::Char('f'));

        assert_eq!(app.scope, organization("acme"));
        assert_eq!(selected_number(&app), Some(3));
    }

    #[test]
    fn following_a_reference_to_somewhere_else_opens_the_browser() {
        let mut app = linked();
        press(&mut app, KeyCode::Tab);

        press(&mut app, KeyCode::Char('f'));

        assert_eq!(
            launched(),
            ["https://github.com/octocat/spoon-knife/pull/40"]
        );
        assert_eq!(app.status, "octocat/spoon-knife#40 브라우저에서 엶");
        assert_eq!(selected_number(&app), Some(1));
    }

    #[test]
    fn following_without_references_says_so() {
        let mut app = app_with(vec![pull_request("acme/api", 1)]);

        press(&mut app, KeyCode::Char('f'));

        assert_eq!(app.status, "이 PR에는 참조가 없어요");
        assert!(launched().is_empty());
    }

    #[test]
    fn a_refresh_that_drops_references_clamps_the_focus() {
        let mut app = linked();
        press(&mut app, KeyCode::BackTab);
        let mut api = app.pull_requests[0].clone();
        api.mentioned_by.clear();
        api.mentions.truncate(1);

        app.finish_refresh(Ok(vec![api]));

        assert_eq!(app.focused_reference(), 0);
    }
}
