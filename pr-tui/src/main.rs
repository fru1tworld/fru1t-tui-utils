mod app;
mod appearance;
mod config;
mod github;
mod pr;
mod reference;
mod ui;

use std::sync::Arc;
use std::time::Duration;

use app::{App, Flow};
use clap::Parser;
use clap::builder::NonEmptyStringValueParser;
use config::Config;
use pr::{Repository, Scope};
use ratatui::{
    DefaultTerminal,
    crossterm::event::{self, Event, KeyEventKind},
};
use tui_kit::settings::Settings;

/// 설정 파일 위치를 바꾸는 환경 변수.
const SETTINGS_ENV_VAR: &str = "PR_TUI_DB";
/// 데이터 디렉터리 아래 설정을 두는 폴더 이름.
const APP_NAME: &str = "pr-tui";
/// 불러오는 동안 끝났는지 확인하는 간격.
const LOADING_POLL_INTERVAL: Duration = Duration::from_millis(100);
/// 기다리는 작업이 없을 때 키 입력을 기다리는 시간.
const IDLE_POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Parser)]
#[command(name = "pr-tui", about = "내가 연 GitHub PR을 한 화면에서 보는 TUI")]
struct Cli {
    /// 이 조직의 PR만 보는 범위로 시작
    #[arg(long, value_name = "조직", value_parser = NonEmptyStringValueParser::new(), conflicts_with = "repo")]
    org: Option<String>,
    /// 이 레포의 PR만 보는 범위로 시작
    #[arg(long, value_name = "OWNER/NAME", value_parser = parse_repository)]
    repo: Option<Repository>,
}

impl Cli {
    /// 범위를 주지 않으면 모든 열린 PR을 본다.
    fn scope(self) -> Scope {
        match (self.org, self.repo) {
            (Some(organization), _) => Scope::Organization(organization),
            (None, Some(repository)) => Scope::Repository(repository),
            (None, None) => Scope::All,
        }
    }
}

fn parse_repository(text: &str) -> Result<Repository, String> {
    match text.split('/').collect::<Vec<_>>().as_slice() {
        [owner, name] if !owner.is_empty() && !name.is_empty() => {
            Ok(Repository::from_name_with_owner(text))
        }
        _ => Err("owner/name 형식으로 적어 주세요".into()),
    }
}

fn main() -> anyhow::Result<()> {
    let scope = Cli::parse().scope();
    let config = Config::read(&config::path()?)?;
    let settings = Settings::open_default(SETTINGS_ENV_VAR, APP_NAME);
    let fetch = Arc::new(move || github::fetch_my_open_pull_requests(&config.bot_logins));
    let mut app = App::new(fetch, scope, settings);
    tui_kit::terminal::run(|terminal| run(terminal, &mut app))?
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> anyhow::Result<()> {
    loop {
        app.poll_refresh();
        terminal.draw(|frame| ui::render(frame, app))?;

        let wait = if app.is_loading() {
            LOADING_POLL_INTERVAL
        } else {
            IDLE_POLL_INTERVAL
        };
        if !event::poll(wait)? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        if let Flow::Quit = app.handle_key(key) {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use clap::error::ErrorKind;

    use super::*;

    fn scope(arguments: &[&str]) -> Scope {
        Cli::try_parse_from(arguments).unwrap().scope()
    }

    fn error(arguments: &[&str]) -> clap::Error {
        Cli::try_parse_from(arguments).err().unwrap()
    }

    #[test]
    fn the_command_line_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn every_open_pull_request_is_the_default_scope() {
        assert_eq!(scope(&["pr-tui"]), Scope::All);
    }

    #[test]
    fn an_organization_or_a_repository_can_be_the_starting_scope() {
        assert_eq!(
            scope(&["pr-tui", "--org", "acme"]),
            Scope::Organization("acme".into())
        );
        assert_eq!(
            scope(&["pr-tui", "--repo", "acme/api"]),
            Scope::Repository(Repository::from_name_with_owner("acme/api"))
        );
    }

    #[test]
    fn an_organization_and_a_repository_cannot_be_given_together() {
        let error = error(&["pr-tui", "--org", "acme", "--repo", "acme/api"]);

        assert_eq!(error.kind(), ErrorKind::ArgumentConflict);
    }

    #[test]
    fn a_repository_must_be_an_owner_and_a_name() {
        for value in ["api", "acme/", "/api", "acme/api/extra", ""] {
            let error = error(&["pr-tui", "--repo", value]);

            assert_eq!(error.kind(), ErrorKind::ValueValidation, "{value}");
            assert!(error.to_string().contains("owner/name 형식"), "{error}");
        }
        assert_eq!(
            error(&["pr-tui", "--org", ""]).kind(),
            ErrorKind::InvalidValue
        );
    }

    #[test]
    fn the_removed_flag_is_rejected() {
        assert_eq!(error(&["pr-tui", "-m"]).kind(), ErrorKind::UnknownArgument);
    }
}
