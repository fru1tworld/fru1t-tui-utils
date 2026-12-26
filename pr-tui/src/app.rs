use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tui_kit::appearance::Appearance;
use tui_kit::search::SearchQuery;
use tui_kit::settings::Settings;

mod picker;
pub(crate) mod references;

pub(crate) use picker::{Picker, PickerKind};

use crate::appearance;
use crate::pr::{PullRequest, Scope};

/// PR을 불러오는 함수. 다른 스레드에서 부르고, 테스트에서는 `gh` 대신 다른 것을 넣는다.
pub(crate) type Fetch = Arc<dyn Fn() -> anyhow::Result<Vec<PullRequest>> + Send + Sync>;
type Fetched = Result<Vec<PullRequest>, String>;
/// 주소를 시스템 기본 브라우저로 넘기는 함수.
type Launch = fn(&str) -> io::Result<()>;

pub(crate) enum Flow {
    Continue,
    Quit,
}

/// 목록 한 줄. 레포 이름 아래에 그 레포의 PR이 이어진다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Row {
    Repository(String),
    /// `App::pull_requests`의 인덱스.
    PullRequest(usize),
}

pub(crate) struct App {
    pub pull_requests: Vec<PullRequest>,
    pub scope: Scope,
    pub rows: Vec<Row>,
    /// 목록에 보이는 PR 중 몇 번째인지.
    pub selected: usize,
    pub status: String,
    /// 마지막으로 불러오다 난 오류. 다시 불러오는 데 성공하면 지워진다.
    pub error: Option<String>,
    pub appearance: Appearance,
    /// 지금 범위의 PR을 거르는 검색어. 비어 있으면 모두 보인다.
    pub search: SearchQuery,
    /// 검색어를 입력하는 중인지. 입력 중에는 단축키가 글자로 들어간다.
    pub searching: bool,
    /// 조직이나 레포를 고르는 창. 열려 있는 동안 키는 모두 이 창으로 간다.
    pub picker: Option<Picker>,
    /// 상세 패널에서 고른 참조. 어느 PR의(주소) 몇 번째 참조인지.
    reference_focus: Option<(String, usize)>,
    fetch: Fetch,
    launch: Launch,
    pending: Option<Receiver<Fetched>>,
    /// 테마를 저장하는 곳. 열지 못했으면 없고, 테마는 이번 실행에만 적용된다.
    settings: Option<Settings>,
    /// 불러오기가 끝나 상태 줄이 바뀔 때 한 번 더 보여 줄 경고.
    warning: Option<String>,
}

impl App {
    /// 만들자마자 PR을 불러오기 시작한다.
    pub(crate) fn new(fetch: Fetch, scope: Scope, settings: io::Result<Settings>) -> Self {
        let mut app = Self::idle(fetch, scope, launch_browser);
        app.refresh();
        app.load_settings(settings);
        app
    }

    fn idle(fetch: Fetch, scope: Scope, launch: Launch) -> Self {
        Self {
            pull_requests: Vec::new(),
            scope,
            rows: Vec::new(),
            selected: 0,
            status: String::new(),
            error: None,
            appearance: appearance::DEFAULT,
            search: SearchQuery::new(),
            searching: false,
            picker: None,
            reference_focus: None,
            fetch,
            launch,
            pending: None,
            settings: None,
            warning: None,
        }
    }

    /// 저장된 테마를 적용한다. 설정을 쓸 수 없으면 기본 테마로 두고 상태 줄에 알린다.
    fn load_settings(&mut self, settings: io::Result<Settings>) {
        let loaded =
            settings
                .map_err(|error| error.to_string())
                .and_then(|settings| match settings.appearance() {
                    Ok(saved) => Ok((settings, saved)),
                    Err(error) => Err(error.to_string()),
                });
        match loaded {
            Ok((settings, saved)) => {
                self.appearance = saved.unwrap_or(appearance::DEFAULT);
                self.settings = Some(settings);
            }
            Err(error) => {
                let warning = format!("설정을 열 수 없어 기본 테마로 시작해요: {error}");
                self.status.clone_from(&warning);
                self.warning = Some(warning);
            }
        }
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.pending.is_some()
    }

    /// 화면이 멈추지 않게 다른 스레드에서 불러온다. 이미 불러오는 중이면 아무것도 하지 않는다.
    fn refresh(&mut self) {
        if self.is_loading() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let fetch = Arc::clone(&self.fetch);
        thread::spawn(move || {
            let _ = sender.send(fetch().map_err(|error| format!("{error:#}")));
        });
        self.pending = Some(receiver);
        self.status = "불러오는 중…".into();
    }

    /// 불러오기가 끝났으면 결과를 반영한다. 화면을 그리기 전에 매번 부른다.
    pub(crate) fn poll_refresh(&mut self) {
        let Some(receiver) = &self.pending else {
            return;
        };
        let fetched = match receiver.try_recv() {
            Ok(fetched) => fetched,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("PR을 불러오던 작업이 중단됐어요".into()),
        };
        self.pending = None;
        self.finish_refresh(fetched);
    }

    fn finish_refresh(&mut self, fetched: Fetched) {
        match fetched {
            Ok(pull_requests) => {
                let selected_url = self.selected().map(|pull_request| pull_request.url.clone());
                self.pull_requests = pull_requests;
                self.error = None;
                self.rebuild_rows();
                self.select_url(selected_url.as_deref());
                self.status = format!("열린 PR {}개를 불러왔어요", self.pull_requests.len());
                if let Some(warning) = self.warning.take() {
                    self.status.push_str(&format!(" · {warning}"));
                }
            }
            Err(error) => {
                self.error = Some(error);
                self.status = "불러오지 못했어요 · r 다시 시도".into();
            }
        }
    }

    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Flow {
        if self.picker.is_some() {
            return self.handle_picker_key(key);
        }
        if self.searching {
            return self.handle_search_key(key);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return match key.code {
                KeyCode::Char('c') => Flow::Quit,
                _ => Flow::Continue,
            };
        }
        match key.code {
            KeyCode::Char('q') => return Flow::Quit,
            KeyCode::Esc if self.search.is_empty() => return Flow::Quit,
            KeyCode::Esc => self.clear_search(),
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Char('T') => self.toggle_appearance(),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Home | KeyCode::Char('g') => self.select(0),
            KeyCode::End | KeyCode::Char('G') => self.select(usize::MAX),
            KeyCode::Char('1') => self.set_scope(Scope::All),
            KeyCode::Char('2') => self.open_picker(PickerKind::Organization),
            KeyCode::Char('3') => self.open_picker(PickerKind::Repository),
            KeyCode::Tab => self.cycle_reference(1),
            KeyCode::BackTab => self.cycle_reference(-1),
            KeyCode::Char('f') => self.follow_reference(),
            KeyCode::Char('r') => self.refresh(),
            KeyCode::Enter | KeyCode::Char('o') => self.open_selected(),
            KeyCode::Char('y') => self.copy_selected_url(),
            _ => {}
        }
        Flow::Continue
    }

    /// 검색어 입력 중의 키. 글자 편집이 먼저이고, 나머지 키는 단축키로 넘기지 않는다.
    fn handle_search_key(&mut self, key: KeyEvent) -> Flow {
        if self.search.handle_key(key) {
            self.refilter();
            return Flow::Continue;
        }
        match key.code {
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Flow::Quit;
            }
            KeyCode::Enter => self.keep_search(),
            KeyCode::Esc => self.clear_search(),
            _ => {}
        }
        Flow::Continue
    }

    fn keep_search(&mut self) {
        self.searching = false;
        if !self.search.is_empty() {
            self.status = format!("'{}' 검색 중 · Esc 해제", self.search.text());
        }
    }

    fn clear_search(&mut self) {
        self.searching = false;
        self.search.clear();
        self.refilter();
        self.status = "검색을 해제했어요".into();
    }

    /// 검색어가 바뀐 뒤 목록을 다시 만든다. 선택한 PR이 남아 있으면 그대로 선택해 둔다.
    fn refilter(&mut self) {
        let selected_url = self.selected().map(|pull_request| pull_request.url.clone());
        self.selected = 0;
        self.rebuild_rows();
        self.select_url(selected_url.as_deref());
    }

    fn toggle_appearance(&mut self) {
        self.appearance = self.appearance.toggled();
        let name = self.appearance.display_name();
        let saved = self
            .settings
            .as_ref()
            .map(|settings| settings.save_appearance(self.appearance));
        self.status = match saved {
            Some(Ok(())) => format!("{name} 테마"),
            Some(Err(error)) => format!("{name} 테마 · 저장 실패: {error}"),
            None => format!("{name} 테마 · 설정을 열 수 없어 저장하지 못했어요"),
        };
    }

    pub(crate) fn selected(&self) -> Option<&PullRequest> {
        self.visible()
            .nth(self.selected)
            .map(|index| &self.pull_requests[index])
    }

    /// 선택한 PR이 목록의 몇 번째 줄인지.
    pub(crate) fn selected_row(&self) -> Option<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| matches!(row, Row::PullRequest(_)))
            .nth(self.selected)
            .map(|(row, _)| row)
    }

    /// 지금 범위에 들어가는 PR 수. 검색어와는 무관하다.
    pub(crate) fn count(&self) -> usize {
        self.pull_requests
            .iter()
            .filter(|pull_request| self.scope.contains(&pull_request.repository))
            .count()
    }

    /// 지금 범위의 PR 중 검색어에 걸려 목록에 보이는 수.
    pub(crate) fn matched_count(&self) -> usize {
        self.visible().count()
    }

    /// 범위에 들어가고, 제목·화면에 보이는 레포 이름·`#번호` 중 하나가 검색어를 담고 있는지.
    fn matches(&self, pull_request: &PullRequest) -> bool {
        if !self.scope.contains(&pull_request.repository) {
            return false;
        }
        let repository = self.scope.repository_label(&pull_request.repository);
        let number = format!("#{}", pull_request.number);
        self.search
            .matches_any([pull_request.title.as_str(), &repository, &number])
    }

    fn visible(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows.iter().filter_map(|row| match row {
            Row::PullRequest(index) => Some(*index),
            Row::Repository(_) => None,
        })
    }

    fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        let mut current_repository = None;
        for (index, pull_request) in self.pull_requests.iter().enumerate() {
            if !self.matches(pull_request) {
                continue;
            }
            if current_repository != Some(&pull_request.repository) {
                current_repository = Some(&pull_request.repository);
                rows.push(Row::Repository(
                    self.scope.repository_label(&pull_request.repository),
                ));
            }
            rows.push(Row::PullRequest(index));
        }
        self.rows = rows;
        self.select(self.selected);
    }

    fn select(&mut self, position: usize) {
        self.selected = position.min(self.visible().count().saturating_sub(1));
    }

    fn move_selection(&mut self, delta: isize) {
        self.select(self.selected.saturating_add_signed(delta));
    }

    fn select_url(&mut self, url: Option<&str>) {
        let position = url.and_then(|url| {
            self.visible()
                .position(|index| self.pull_requests[index].url == url)
        });
        if let Some(position) = position {
            self.selected = position;
        }
    }

    /// 고른 범위에 열린 PR이 없어도 범위는 그대로 둔다.
    fn set_scope(&mut self, scope: Scope) {
        self.status = format!("{} 보기", scope.label());
        self.scope = scope;
        self.selected = 0;
        self.rebuild_rows();
    }

    fn open_selected(&mut self) {
        let Some(pull_request) = self.selected() else {
            return;
        };
        self.status = match open_in_browser(&pull_request.url, self.launch) {
            Ok(()) => format!("#{} 브라우저에서 엶", pull_request.number),
            Err(reason) => format!("브라우저를 열 수 없어요: {reason}"),
        };
    }

    fn copy_selected_url(&mut self) {
        let Some(pull_request) = self.selected() else {
            return;
        };
        self.status = match tui_kit::clipboard::copy(&pull_request.url) {
            Ok(()) => format!("#{} 주소를 복사했어요", pull_request.number),
            Err(reason) => format!("복사할 수 없어요: {reason}"),
        };
    }
}

fn open_in_browser(url: &str, launch: Launch) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("https 주소가 아니에요".into());
    }
    launch(url).map_err(|error| error.to_string())
}

fn launch_browser(url: &str) -> io::Result<()> {
    open::that(url)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::pr::Repository;

    /// 테스트에서 백그라운드 불러오기를 기다리는 한도.
    const REFRESH_TIMEOUT: Duration = Duration::from_secs(5);

    thread_local! {
        /// 테스트에서 브라우저 대신 열려던 주소를 모아 둔다.
        static LAUNCHED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn record_launch(url: &str) -> io::Result<()> {
        LAUNCHED.with_borrow_mut(|launched| launched.push(url.to_owned()));
        Ok(())
    }

    pub(crate) fn launched() -> Vec<String> {
        LAUNCHED.with_borrow(Clone::clone)
    }

    pub(crate) fn pull_request(repository: &str, number: u64) -> PullRequest {
        PullRequest {
            url: format!("https://github.com/{repository}/pull/{number}"),
            number,
            title: format!("PR {number}"),
            repository: Repository::from_name_with_owner(repository),
            stack: None,
            human_comments: 0,
            commenters: Vec::new(),
            open_threads: 0,
            mentions: Vec::new(),
            mentioned_by: Vec::new(),
        }
    }

    pub(crate) fn organization(name: &str) -> Scope {
        Scope::Organization(name.into())
    }

    pub(crate) fn repository(name_with_owner: &str) -> Scope {
        Scope::Repository(Repository::from_name_with_owner(name_with_owner))
    }

    fn idle(fetch: Fetch) -> App {
        App::idle(fetch, Scope::All, record_launch)
    }

    /// 모든 열린 PR을 보는 범위로 시작한 앱.
    pub(crate) fn app_with(pull_requests: Vec<PullRequest>) -> App {
        app_scoped(Scope::All, pull_requests)
    }

    pub(crate) fn app_scoped(scope: Scope, pull_requests: Vec<PullRequest>) -> App {
        let mut app = App::idle(Arc::new(|| Ok(Vec::new())), scope, record_launch);
        app.finish_refresh(Ok(pull_requests));
        app
    }

    fn sample_pull_requests() -> Vec<PullRequest> {
        vec![
            pull_request("acme-global/recon", 7),
            pull_request("acme/api", 1),
            pull_request("acme/api", 2),
            pull_request("acme/web", 3),
            pull_request("octocat/hello-world", 9),
        ]
    }

    pub(crate) fn sample() -> App {
        app_with(sample_pull_requests())
    }

    /// `acme` 조직 범위로 시작한 앱. 보이는 PR은 #1, #2, #3이다.
    fn sample_organization() -> App {
        app_scoped(organization("acme"), sample_pull_requests())
    }

    fn wait_for_refresh(app: &mut App) {
        let started = Instant::now();
        while app.is_loading() {
            assert!(
                started.elapsed() < REFRESH_TIMEOUT,
                "불러오기가 끝나지 않음"
            );
            thread::sleep(Duration::from_millis(1));
            app.poll_refresh();
        }
    }

    pub(crate) fn press(app: &mut App, code: KeyCode) {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    pub(crate) fn type_text(app: &mut App, text: &str) {
        for character in text.chars() {
            press(app, KeyCode::Char(character));
        }
    }

    pub(crate) fn visible_numbers(app: &App) -> Vec<u64> {
        app.visible()
            .map(|index| app.pull_requests[index].number)
            .collect()
    }

    /// 테스트마다 다른 임시 설정 파일 경로.
    fn settings_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir()
            .join(format!("pr-tui-{name}-{}", std::process::id()))
            .join("settings.db")
    }

    pub(crate) fn selected_number(app: &App) -> Option<u64> {
        app.selected().map(|pull_request| pull_request.number)
    }

    #[test]
    fn every_open_pull_request_is_grouped_under_its_owner_and_repository() {
        let app = sample();

        assert_eq!(
            app.rows,
            [
                Row::Repository("acme-global/recon".into()),
                Row::PullRequest(0),
                Row::Repository("acme/api".into()),
                Row::PullRequest(1),
                Row::PullRequest(2),
                Row::Repository("acme/web".into()),
                Row::PullRequest(3),
                Row::Repository("octocat/hello-world".into()),
                Row::PullRequest(4),
            ]
        );
        assert_eq!(app.count(), 5);
    }

    #[test]
    fn an_organization_scope_shows_its_pull_requests_under_repository_names() {
        let app = sample_organization();

        assert_eq!(
            app.rows,
            [
                Row::Repository("api".into()),
                Row::PullRequest(1),
                Row::PullRequest(2),
                Row::Repository("web".into()),
                Row::PullRequest(3),
            ]
        );
        assert_eq!(app.count(), 3);
    }

    #[test]
    fn a_repository_scope_shows_only_that_repository() {
        let app = app_scoped(repository("acme/api"), sample_pull_requests());

        assert_eq!(
            app.rows,
            [
                Row::Repository("acme/api".into()),
                Row::PullRequest(1),
                Row::PullRequest(2),
            ]
        );
        assert_eq!(app.count(), 2);
    }

    #[test]
    fn the_one_key_returns_to_every_pull_request() {
        let mut app = sample_organization();
        press(&mut app, KeyCode::Down);

        press(&mut app, KeyCode::Char('1'));

        assert_eq!(app.scope, Scope::All);
        assert_eq!(app.status, "전체 보기");
        assert_eq!(visible_numbers(&app), [7, 1, 2, 3, 9]);
        assert_eq!(selected_number(&app), Some(7));
    }

    #[test]
    fn the_removed_tab_and_view_keys_do_nothing() {
        let mut app = sample_organization();
        let status = app.status.clone();

        for code in [
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Char('h'),
            KeyCode::Char('l'),
            KeyCode::Char('m'),
            KeyCode::Char('4'),
            KeyCode::Char('9'),
        ] {
            press(&mut app, code);
        }

        assert_eq!(app.scope, organization("acme"));
        assert_eq!(app.status, status);
        assert_eq!(selected_number(&app), Some(1));
    }

    #[test]
    fn a_scope_without_pull_requests_is_kept_and_empty() {
        let mut app = app_scoped(organization("nobody"), sample_pull_requests());
        assert!(app.rows.is_empty());
        assert_eq!((app.count(), selected_number(&app)), (0, None));

        app.finish_refresh(Ok(sample_pull_requests()));
        assert_eq!(app.scope, organization("nobody"));

        let gone = app_scoped(repository("acme/gone"), sample_pull_requests());
        assert!(gone.rows.is_empty());
        assert_eq!(gone.scope, repository("acme/gone"));
    }

    #[test]
    fn a_refresh_keeps_the_scope_when_its_pull_requests_disappear() {
        let mut app = app_scoped(repository("acme/api"), sample_pull_requests());
        assert_eq!(visible_numbers(&app), [1, 2]);

        app.finish_refresh(Ok(vec![pull_request("acme/web", 3)]));
        assert_eq!(app.scope, repository("acme/api"));
        assert!(app.rows.is_empty());

        app.finish_refresh(Ok(sample_pull_requests()));
        assert_eq!(visible_numbers(&app), [1, 2]);
    }

    #[test]
    fn selection_skips_repository_rows_and_stops_at_the_ends() {
        let mut app = sample_organization();
        assert_eq!(
            (selected_number(&app), app.selected_row()),
            (Some(1), Some(1))
        );

        press(&mut app, KeyCode::Up);
        assert_eq!(selected_number(&app), Some(1));

        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!(
            (selected_number(&app), app.selected_row()),
            (Some(3), Some(4))
        );

        press(&mut app, KeyCode::Down);
        assert_eq!(selected_number(&app), Some(3));

        press(&mut app, KeyCode::Char('g'));
        assert_eq!(selected_number(&app), Some(1));
        press(&mut app, KeyCode::Char('G'));
        assert_eq!(selected_number(&app), Some(3));
    }

    #[test]
    fn a_refresh_keeps_the_selected_pull_request() {
        let mut app = sample_organization();
        press(&mut app, KeyCode::Down);
        assert_eq!(selected_number(&app), Some(2));

        app.finish_refresh(Ok(vec![
            pull_request("acme/aaa", 8),
            pull_request("acme/api", 2),
        ]));

        assert_eq!(selected_number(&app), Some(2));
    }

    #[test]
    fn a_failed_refresh_keeps_the_previous_list() {
        let mut app = sample();

        app.finish_refresh(Err("gh api graphql 실패: 네트워크".into()));

        assert_eq!(app.pull_requests.len(), 5);
        assert_eq!(app.error.as_deref(), Some("gh api graphql 실패: 네트워크"));

        app.finish_refresh(Ok(Vec::new()));
        assert!(app.error.is_none());
        assert_eq!(selected_number(&app), None);
    }

    #[test]
    fn quit_keys_end_the_app() {
        let mut app = sample();

        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            Flow::Quit
        ));
        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Flow::Quit
        ));
        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE)),
            Flow::Continue
        ));
    }

    #[test]
    fn enter_opens_the_selected_pull_request_through_the_launcher() {
        let mut app = sample_organization();
        press(&mut app, KeyCode::Down);

        press(&mut app, KeyCode::Enter);

        assert_eq!(launched(), ["https://github.com/acme/api/pull/2"]);
        assert_eq!(app.status, "#2 브라우저에서 엶");
    }

    #[test]
    fn only_https_addresses_reach_the_launcher() {
        let mut insecure = pull_request("acme/api", 1);
        insecure.url = "file:///etc/passwd".into();
        let mut app = app_with(vec![insecure]);

        press(&mut app, KeyCode::Char('o'));

        assert!(launched().is_empty());
        assert_eq!(app.status, "브라우저를 열 수 없어요: https 주소가 아니에요");
    }

    #[test]
    fn a_launcher_failure_is_reported_in_the_status() {
        let mut app = sample();
        app.launch = |_| Err(io::Error::other("브라우저 없음"));

        press(&mut app, KeyCode::Enter);

        assert_eq!(app.status, "브라우저를 열 수 없어요: 브라우저 없음");
    }

    #[test]
    fn search_filters_the_current_scope_by_title_repository_and_number() {
        let mut app = sample_organization();
        app.pull_requests[2].title = "결제 취소 Fix".into();

        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "fix");
        assert_eq!(visible_numbers(&app), [2]);
        assert_eq!(app.rows[0], Row::Repository("api".into()));

        app.search.set("WEB");
        app.refilter();
        assert_eq!(visible_numbers(&app), [3]);

        app.search.set("#1");
        app.refilter();
        assert_eq!(visible_numbers(&app), [1]);

        app.search.set("recon");
        app.refilter();
        assert!(app.rows.is_empty());
        assert_eq!(selected_number(&app), None);
        assert_eq!((app.matched_count(), app.count()), (0, 3));

        app.set_scope(Scope::All);
        assert_eq!(visible_numbers(&app), [7]);
        assert_eq!((app.matched_count(), app.count()), (1, 5));
    }

    #[test]
    fn the_owner_is_searchable_only_where_it_is_shown() {
        let mut app = sample();
        app.search.set("acme/");
        app.refilter();
        assert_eq!(visible_numbers(&app), [1, 2, 3]);

        app.set_scope(organization("acme"));
        assert!(app.rows.is_empty());
    }

    #[test]
    fn typing_a_query_does_not_trigger_shortcuts() {
        let mut app = sample_organization();
        press(&mut app, KeyCode::Char('/'));

        for character in "qjk123fTry".chars() {
            let flow = app.handle_key(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE));
            assert!(matches!(flow, Flow::Continue));
        }

        assert_eq!(app.search.text(), "qjk123fTry");
        assert_eq!(app.scope, organization("acme"));
        assert!(app.picker.is_none());
        assert_eq!(app.appearance, Appearance::Dark);
        assert!(!app.is_loading());
        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Flow::Quit
        ));
    }

    #[test]
    fn enter_keeps_the_filter_and_escape_clears_it() {
        let mut app = sample_organization();
        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "web");

        press(&mut app, KeyCode::Enter);
        assert!(!app.searching);
        assert_eq!(visible_numbers(&app), [3]);

        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.search.text(), "web");

        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Flow::Continue
        ));
        assert!(app.search.is_empty());
        assert_eq!(visible_numbers(&app), [1, 2, 3]);
        assert_eq!(selected_number(&app), Some(3));

        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Flow::Quit
        ));
    }

    #[test]
    fn escape_while_typing_clears_the_filter_without_quitting() {
        let mut app = sample_organization();
        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "web");

        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Flow::Continue
        ));

        assert!(!app.searching);
        assert_eq!(visible_numbers(&app), [1, 2, 3]);
    }

    #[test]
    fn the_filter_and_the_scope_survive_a_refresh() {
        let mut app = sample_organization();
        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "re");
        press(&mut app, KeyCode::Enter);
        assert!(app.rows.is_empty());

        app.set_scope(organization("acme-global"));
        assert_eq!(visible_numbers(&app), [7]);

        app.finish_refresh(Ok(vec![
            pull_request("acme-global/recon", 7),
            pull_request("acme-global/web", 8),
            pull_request("acme/recon", 4),
        ]));
        assert_eq!(app.scope, organization("acme-global"));
        assert_eq!(app.search.text(), "re");
        assert_eq!(visible_numbers(&app), [7]);
    }

    #[test]
    fn the_theme_toggles_without_settings() {
        let mut app = sample();
        assert_eq!(app.appearance, Appearance::Dark);

        press(&mut app, KeyCode::Char('T'));

        assert_eq!(app.appearance, Appearance::Light);
        assert!(app.status.starts_with("라이트 테마"), "{}", app.status);

        press(&mut app, KeyCode::Char('T'));
        assert_eq!(app.appearance, Appearance::Dark);
    }

    #[test]
    fn the_toggled_theme_is_saved_to_the_settings() {
        let mut app = sample();
        app.load_settings(Settings::in_memory().map_err(io::Error::other));
        assert_eq!(app.appearance, Appearance::Dark);

        press(&mut app, KeyCode::Char('T'));

        assert_eq!(app.status, "라이트 테마");
        let settings = app.settings.as_ref().unwrap();
        assert_eq!(settings.appearance().unwrap(), Some(Appearance::Light));
    }

    #[test]
    fn the_saved_theme_is_used_on_the_next_launch() {
        let path = settings_path("theme");
        let mut first = sample();
        first.load_settings(Settings::open(&path));
        press(&mut first, KeyCode::Char('T'));
        drop(first);

        let mut second = sample();
        second.load_settings(Settings::open(&path));

        assert_eq!(second.appearance, Appearance::Light);
        drop(second);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn unusable_settings_fall_back_to_the_default_theme_with_a_warning() {
        let mut app = idle(Arc::new(|| Ok(Vec::new())));

        app.load_settings(Err(io::Error::other("읽기 전용")));

        assert_eq!(app.appearance, Appearance::Dark);
        assert_eq!(
            app.status,
            "설정을 열 수 없어 기본 테마로 시작해요: 읽기 전용"
        );

        app.finish_refresh(Ok(vec![pull_request("acme/api", 1)]));
        assert_eq!(
            app.status,
            "열린 PR 1개를 불러왔어요 · 설정을 열 수 없어 기본 테마로 시작해요: 읽기 전용"
        );

        app.finish_refresh(Ok(Vec::new()));
        assert_eq!(app.status, "열린 PR 0개를 불러왔어요");
    }

    #[test]
    fn a_refresh_runs_the_injected_fetch_on_another_thread() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let caller = thread::current().id();
        let mut app = idle(Arc::new(move || {
            assert_ne!(thread::current().id(), caller);
            let call = counted.fetch_add(1, Ordering::SeqCst) as u64 + 1;
            Ok(vec![pull_request("acme/api", call)])
        }));

        press(&mut app, KeyCode::Char('r'));
        assert!(app.is_loading());
        wait_for_refresh(&mut app);
        assert_eq!(visible_numbers(&app), [1]);

        press(&mut app, KeyCode::Char('r'));
        wait_for_refresh(&mut app);
        assert_eq!(visible_numbers(&app), [2]);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_failing_fetch_is_reported_after_the_refresh() {
        let mut app = idle(Arc::new(|| {
            Err(anyhow::anyhow!("gh api graphql 실패: 네트워크"))
        }));

        press(&mut app, KeyCode::Char('r'));
        wait_for_refresh(&mut app);

        assert_eq!(app.error.as_deref(), Some("gh api graphql 실패: 네트워크"));
    }
}
