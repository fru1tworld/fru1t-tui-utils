mod app;
mod appearance;
mod diff_view;
mod file_tree;
mod git;
#[cfg(test)]
mod git_tests;
mod matching;
mod refresh;
mod settings;
mod syntax;
mod ui;
mod wrap;

use anyhow::{Result, bail, ensure};
use clap::Parser;
use ratatui::crossterm::event::{self, Event, KeyEvent, KeyEventKind};
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
    time::{Duration, Instant},
};

use crate::{
    app::{App, KeyOutcome, ReviewScope, TestFiles},
    diff_view::ViewMode,
    git::{BranchBase, ContextLines, Mode, Repository, escape_controls},
    settings::Settings,
};

const POLL_INTERVAL: Duration = Duration::from_secs(1);
const REFRESH_CHECK_WHILE_READING: Duration = Duration::from_millis(16);
const MAX_INPUT_WAIT: Duration = Duration::from_millis(250);
const MERGE_BASE_RANGE: &str = "...";
const TIP_RANGE: &str = "..";
const DEFAULT_REVISION: &str = "HEAD";

#[derive(Parser, Debug)]
#[command(
    version,
    about = "테스트 파일을 기본으로 숨기고 Git diff를 리뷰합니다",
    after_help = "예시:\n  diff-tui                     HEAD 대비 작업 중인 변경을 나란히 보기\n  diff-tui main                main에서 갈라진 뒤 현재 HEAD에 생긴 변경\n  diff-tui main feature        체크아웃 없이 merge-base 기준으로 비교\n  diff-tui --tips main feature 두 브랜치 끝을 직접 비교 (main..feature와 같음)\n  diff-tui -U 10               변경 앞뒤 문맥을 10줄씩 표시\n  diff-tui --unified           통합 보기로 시작\n  diff-tui --unstaged          git diff와 같은 비교\n  diff-tui --staged            git diff --cached와 같은 비교\n  diff-tui -C /path/to/repo    다른 저장소 리뷰\n\nTUI 안에서: v 보기 전환, b 브랜치 선택, m merge-base/tip 전환, x 리뷰 완료 표시, +/- 문맥 줄 수, w 작업 중인 변경으로 복귀, t 테스트 표시 전환, T 다크/라이트 테마."
)]
struct Cli {
    /// 비교할 브랜치, 태그 또는 커밋 (TO 기본값은 HEAD). FROM...TO, FROM..TO 표기도 받는다
    #[arg(value_names = ["FROM", "TO"], num_args = 1..=2)]
    revisions: Vec<String>,
    /// merge-base 대신 두 브랜치 끝을 직접 비교
    #[arg(long, conflicts_with_all = ["staged", "unstaged"])]
    tips: bool,
    /// 변경 앞뒤로 보여 줄 문맥 줄 수, all이면 파일 전체 (기본값 3)
    #[arg(short = 'U', long, value_name = "N")]
    context: Option<ContextLines>,
    /// 저장소 디렉터리 (기본값은 현재 디렉터리)
    #[arg(short = 'C', long, default_value = ".")]
    repo: PathBuf,
    /// HEAD와 index 비교
    #[arg(long, conflicts_with_all = ["unstaged", "revisions"])]
    staged: bool,
    /// index와 작업 트리 비교
    #[arg(long, conflicts_with = "revisions")]
    unstaged: bool,
    /// 테스트 파일을 보이게 하고 시작
    #[arg(short = 't', long)]
    show_tests: bool,
    /// 기본 나란히 보기 대신 통합 보기로 시작
    #[arg(long)]
    unified: bool,
}

impl Cli {
    fn mode(&self) -> Result<Mode> {
        let base = if self.tips {
            BranchBase::Tip
        } else {
            BranchBase::MergeBase
        };
        Ok(match self.revisions.as_slice() {
            [range] if range.contains(MERGE_BASE_RANGE) => {
                if self.tips {
                    bail!("{range} 표기는 merge-base 비교라서 --tips와 함께 쓸 수 없습니다");
                }
                branch_range(range, MERGE_BASE_RANGE, BranchBase::MergeBase)
            }
            [range] if range.contains(TIP_RANGE) => branch_range(range, TIP_RANGE, BranchBase::Tip),
            [from] => branches(from, DEFAULT_REVISION, base),
            [from, to] => branches(from, to, base),
            _ if self.staged => Mode::Staged,
            _ if self.unstaged => Mode::Unstaged,
            _ => Mode::Working,
        })
    }
}

fn branches(from: &str, to: &str, base: BranchBase) -> Mode {
    Mode::Branches {
        from: from.into(),
        to: to.into(),
        base,
    }
}

/// `FROM...TO`나 `FROM..TO`를 나눈다. Git처럼 비워 둔 쪽은 HEAD다.
fn branch_range(range: &str, separator: &str, base: BranchBase) -> Mode {
    let (from, to) = range.split_once(separator).unwrap_or((range, ""));
    let revision = |name: &str| {
        if name.is_empty() {
            DEFAULT_REVISION.to_owned()
        } else {
            name.to_owned()
        }
    };
    Mode::Branches {
        from: revision(from),
        to: revision(to),
        base,
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let repo = Repository::open(&cli.repo)?;
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "diff-tui는 대화형 터미널이 필요합니다. 사용법은 diff-tui --help를 참고하세요."
    );
    let test_files = if cli.show_tests {
        TestFiles::Shown
    } else {
        TestFiles::Hidden
    };
    let mut app = App::new(repo, cli.mode()?, test_files)?;
    if cli.unified {
        app.display.mode = ViewMode::Unified;
    }
    if let Some(context) = cli.context {
        app.set_context(context);
    }
    let settings = load_settings(&mut app);
    let mut terminal = ratatui::try_init()?;
    let result = run(&mut terminal, &mut app, settings.as_ref());
    ratatui::restore();
    result
}

/// 저장된 테마와 리뷰 완료 표시를 적용한다. 설정을 열 수 없으면 오류를 화면에 남기고 저장 없이 진행한다.
fn load_settings(app: &mut App) -> Option<Settings> {
    let loaded = Settings::open_default().and_then(|settings| {
        if let Some(appearance) = settings.appearance()? {
            app.set_appearance(appearance);
        }
        app.load_reviews(settings.reviews(&app.review_scope())?);
        Ok(settings)
    });
    match loaded {
        Ok(settings) => Some(settings),
        Err(error) => {
            app.error = Some(error_text(&error));
            None
        }
    }
}

fn error_text(error: &anyhow::Error) -> String {
    escape_controls(&format!("{error:#}"))
}

fn run(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    settings: Option<&Settings>,
) -> Result<()> {
    let mut poller = refresh::Poller::new(app.repo.root.clone())?;
    let mut next_poll = Instant::now() + POLL_INTERVAL;
    loop {
        if let Some((request, update)) = poller.take_ready()? {
            app.apply_refresh(request, update);
        }
        if Instant::now() >= next_poll && !poller.is_reading() {
            poller.request(app.refresh_request())?;
            next_poll = Instant::now() + POLL_INTERVAL;
        }
        terminal.draw(|frame| ui::draw(frame, app))?;
        let input_wait = if poller.is_reading() {
            REFRESH_CHECK_WHILE_READING
        } else {
            next_poll
                .saturating_duration_since(Instant::now())
                .min(MAX_INPUT_WAIT)
        };
        if event::poll(input_wait)?
            && let Event::Key(key) = event::read()?
            && key.kind != KeyEventKind::Release
            && let KeyOutcome::Quit = handle_key(app, key, settings)
        {
            return Ok(());
        }
    }
}

fn handle_key(app: &mut App, key: KeyEvent, settings: Option<&Settings>) -> KeyOutcome {
    let appearance = app.display.appearance;
    let review_scope = app.review_scope();
    match app.handle(key) {
        Ok(KeyOutcome::Quit) => return KeyOutcome::Quit,
        Ok(KeyOutcome::Continue) => {}
        Err(error) => app.error = Some(error_text(&error)),
    }
    if app.display.appearance != appearance
        && let Some(settings) = settings
        && let Err(error) = settings.save_appearance(app.display.appearance)
    {
        app.error = Some(format!("테마를 저장할 수 없습니다: {}", error_text(&error)));
    }
    if let Some(settings) = settings
        && let Err(error) = sync_reviews(app, settings, &review_scope)
    {
        app.error = Some(format!(
            "리뷰 완료 표시를 저장하거나 읽을 수 없습니다: {}",
            error_text(&error)
        ));
    }
    KeyOutcome::Continue
}

/// 방금 바꾼 표시를 저장하고, 비교 대상이 바뀌었으면 그 비교의 표시를 읽어 온다.
fn sync_reviews(app: &mut App, settings: &Settings, previous: &ReviewScope) -> Result<()> {
    if let Some(change) = app.take_review_change() {
        settings.save_review(previous, &change)?;
    }
    let scope = app.review_scope();
    if scope != *previous {
        app.load_reviews(settings.reviews(&scope)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_arguments_are_unambiguous() {
        assert!(Cli::try_parse_from(["diff-tui"]).is_ok());
        assert!(Cli::try_parse_from(["diff-tui", "main", "feature"]).is_ok());
        assert!(Cli::try_parse_from(["diff-tui", "main"]).is_ok());
        assert!(Cli::try_parse_from(["diff-tui", "main", "feature", "third"]).is_err());
        assert!(Cli::try_parse_from(["diff-tui", "--staged", "main", "feature"]).is_err());
        assert!(Cli::try_parse_from(["diff-tui", "--staged", "--unstaged"]).is_err());
    }

    fn mode_of(args: &[&str]) -> Result<Mode> {
        Cli::try_parse_from([&["diff-tui"], args].concat())?.mode()
    }

    #[test]
    fn branch_arguments_default_to_merge_base_and_accept_git_ranges() {
        let merge_base = |from, to| branches(from, to, BranchBase::MergeBase);
        let tip = |from, to| branches(from, to, BranchBase::Tip);
        assert_eq!(mode_of(&["main"]).unwrap(), merge_base("main", "HEAD"));
        assert_eq!(
            mode_of(&["main", "feature"]).unwrap(),
            merge_base("main", "feature")
        );
        assert_eq!(
            mode_of(&["main...feature"]).unwrap(),
            merge_base("main", "feature")
        );
        assert_eq!(mode_of(&["main..."]).unwrap(), merge_base("main", "HEAD"));
        assert_eq!(mode_of(&["main..feature"]).unwrap(), tip("main", "feature"));
        assert_eq!(mode_of(&["..feature"]).unwrap(), tip("HEAD", "feature"));
        assert_eq!(
            mode_of(&["--tips", "main", "feature"]).unwrap(),
            tip("main", "feature")
        );
        assert_eq!(mode_of(&["--tips", "main"]).unwrap(), tip("main", "HEAD"));
        assert!(mode_of(&["--tips", "main...feature"]).is_err());
        assert!(mode_of(&["--tips", "--staged"]).is_err());
        assert_eq!(mode_of(&[]).unwrap(), Mode::Working);
    }

    #[test]
    fn context_flag_accepts_line_counts_and_whole_file() {
        let context = |args: &[&str]| {
            Cli::try_parse_from([&["diff-tui"], args].concat())
                .unwrap()
                .context
        };
        assert_eq!(context(&[]), None);
        assert_eq!(context(&["-U", "10"]), Some(ContextLines::Lines(10)));
        assert_eq!(context(&["-U10"]), Some(ContextLines::Lines(10)));
        assert_eq!(
            context(&["--context", "all"]),
            Some(ContextLines::WholeFile)
        );
        assert!(Cli::try_parse_from(["diff-tui", "-U", "many"]).is_err());
        assert!(
            Cli::try_parse_from(["diff-tui", "--unified"])
                .unwrap()
                .unified
        );
    }
}
