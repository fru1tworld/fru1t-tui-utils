use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, List, ListItem, ListState, Paragraph},
};
use tui_kit::input::{input_box, input_cursor};
use tui_kit::layout::{KeyHint, centered_rect, help_panel, key_hint_lines, render_if_too_small};
use unicode_truncate::UnicodeTruncateStr;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Picker, Row};
use crate::appearance::{self, Palette};
use crate::pr::{PullRequest, Reference, ReferenceState, Scope};

const MIN_SIZE: (u16, u16) = (40, 16);
const TITLE_HEIGHT: u16 = 3;
const MIN_LIST_HEIGHT: u16 = 3;
/// 상세 패널에서 참조 앞에 오는 줄: 제목, 주소, 스택, 코멘트.
const DETAIL_SUMMARY_LINES: u16 = 4;
/// 상세 패널이 참조에 내주는 줄 수의 한도. 넘치면 마지막 줄에 남은 수를 적는다.
const MAX_REFERENCE_LINES: usize = 6;
const PANEL_BORDER_HEIGHT: u16 = 2;
/// 안내 패널에서 키 힌트 외에 차지하는 줄: 위아래 테두리와 상태 줄.
const HELP_PANEL_CHROME_HEIGHT: u16 = 3;
const PANEL_BORDER_WIDTH: usize = 2;
const HIGHLIGHT_SYMBOL: &str = "▶ ";
const PULL_REQUEST_INDENT: &str = "  ";
const MIN_TITLE_WIDTH: usize = 8;
const ELLIPSIS: &str = "…";
const SEARCH_BOX_TITLE: &str = "검색 · Enter 유지 · Esc 해제";
const MENTIONS_LABEL: &str = "언급함  ";
const MENTIONED_BY_LABEL: &str = "언급됨  ";
/// 라벨이 없는 참조 줄을 라벨 폭만큼 들여 쓴다.
const REFERENCE_INDENT: &str = "        ";
const FOCUSED_REFERENCE_MARKER: &str = "▸ ";
const REFERENCE_MARKER_INDENT: &str = "  ";
const PICKER_WIDTH_PERCENT: u16 = 70;
const PICKER_INPUT_HEIGHT: u16 = 3;
/// 선택 창이 한 번에 보여 주는 항목 수. 넘치면 스크롤된다.
const MAX_PICKER_CHOICES: usize = 10;
const NAVIGATION_HINTS: &[KeyHint] = &[
    ("↑↓", "선택"),
    ("1", "전체"),
    ("2", "조직"),
    ("3", "레포"),
    ("/", "검색"),
    ("Tab", "참조 선택"),
    ("f", "참조로 이동"),
];
const ACTION_HINTS: &[KeyHint] = &[
    ("Enter", "브라우저로 열기"),
    ("y", "주소 복사"),
    ("r", "새로고침"),
    ("T", "테마 전환"),
    ("q", "종료"),
];

pub(crate) fn render(frame: &mut Frame, app: &App) {
    if render_if_too_small(frame, MIN_SIZE, "터미널을 40 x 16 이상으로 늘려 주세요") {
        return;
    }
    let inner_width = frame.area().width.saturating_sub(PANEL_BORDER_WIDTH as u16);
    let palette = appearance::palette(app.appearance);
    let hints = key_hint_lines(
        &[NAVIGATION_HINTS, ACTION_HINTS],
        inner_width,
        palette.accent,
    );
    let [top, middle, detail, bottom] = Layout::vertical([
        Constraint::Length(TITLE_HEIGHT),
        Constraint::Min(MIN_LIST_HEIGHT),
        Constraint::Length(detail_height(app.selected())),
        Constraint::Length(hints.len() as u16 + HELP_PANEL_CHROME_HEIGHT),
    ])
    .areas(frame.area());

    frame.render_widget(title(app, palette), top);
    if app.rows.is_empty() {
        frame.render_widget(empty_list(app, palette), middle);
    } else {
        let mut selection = ListState::default().with_selected(app.selected_row());
        frame.render_stateful_widget(
            pull_request_list(app, usize::from(middle.width), palette),
            middle,
            &mut selection,
        );
    }
    frame.render_widget(detail_panel(app, detail, palette), detail);
    if app.searching {
        let input = app.search.input();
        frame.render_widget(
            input_box(SEARCH_BOX_TITLE, input, bottom, palette.notice),
            bottom,
        );
        frame.set_cursor_position(input_cursor(bottom, input));
    } else {
        frame.render_widget(help_panel(hints, &app.status, palette.notice), bottom);
    }
    if let Some(picker) = &app.picker {
        render_picker(frame, picker, palette);
    }
}

/// 화면 가운데에 입력과 항목 목록을 겹쳐 그린다.
fn render_picker(frame: &mut Frame, picker: &Picker, palette: &Palette) {
    let noun = picker.kind.noun();
    let list_height = picker.choice_count().min(MAX_PICKER_CHOICES) as u16 + PANEL_BORDER_HEIGHT;
    let area = centered_rect(
        PICKER_WIDTH_PERCENT,
        PICKER_INPUT_HEIGHT + list_height,
        frame.area(),
    );
    let [input_area, list_area] =
        Layout::vertical([Constraint::Length(PICKER_INPUT_HEIGHT), Constraint::Min(0)]).areas(area);
    let input = picker.query.input();
    let input_title = format!("{noun} 고르기 · ↑↓ 선택 · Enter 확정 · Esc 취소");

    frame.render_widget(Clear, area);
    frame.render_widget(
        input_box(&input_title, input, input_area, palette.notice),
        input_area,
    );
    frame.set_cursor_position(input_cursor(input_area, input));

    let items: Vec<ListItem> = picker
        .matches()
        .map(|choice| ListItem::new(format!("{} ({})", choice.label, choice.count)))
        .collect();
    if items.is_empty() {
        let message = format!("'{}' 검색 결과가 없어요", picker.query.text());
        frame.render_widget(Paragraph::new(message.dim()).block(panel(noun)), list_area);
        return;
    }
    let list = List::new(items)
        .block(panel(noun))
        .highlight_style(Style::new().bold().reversed())
        .highlight_symbol(HIGHLIGHT_SYMBOL);
    let mut selection = ListState::default().with_selected(Some(picker.selected));
    frame.render_stateful_widget(list, list_area, &mut selection);
}

fn panel(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .title(format!(" {title} "))
}

fn title(app: &App, palette: &Palette) -> Paragraph<'static> {
    let scope = format!(" {} ({}) ", app.scope.label(), scope_count(app));
    let mut spans = vec![scope.fg(palette.accent).bold()];
    if app.is_loading() {
        spans.push("  불러오는 중…".fg(palette.notice));
    }
    Paragraph::new(Line::from(spans)).block(Block::bordered().border_type(BorderType::Rounded))
}

/// 범위의 PR 수. 검색 중에는 `걸린 수/전체`로 보여 목록에 보이는 줄 수와 맞춘다.
fn scope_count(app: &App) -> String {
    let total = app.count();
    if app.search.is_empty() {
        return total.to_string();
    }
    format!("{}/{total}", app.matched_count())
}

fn empty_list(app: &App, palette: &Palette) -> Paragraph<'static> {
    let message = if let Some(error) = &app.error {
        Line::from(error.clone().fg(palette.danger))
    } else if app.is_loading() {
        Line::from("GitHub에서 내 열린 PR을 불러오는 중…".dim())
    } else if !app.search.is_empty() {
        Line::from(format!("'{}' 검색 결과가 없어요", app.search.text()).dim())
    } else {
        Line::from(no_pull_requests(&app.scope).dim())
    };
    Paragraph::new(message).block(panel(&list_title(app, None)))
}

fn no_pull_requests(scope: &Scope) -> String {
    match scope {
        Scope::All => "열린 PR이 없어요".into(),
        Scope::Organization(_) | Scope::Repository(_) => {
            format!("{}에 열린 PR이 없어요", scope.label())
        }
    }
}

/// 목록 패널 제목. 걸려 있는 검색어와 새로고침 오류를 덧붙인다.
fn list_title(app: &App, error: Option<&str>) -> String {
    let mut title = "목록".to_owned();
    if !app.search.is_empty() {
        title.push_str(&format!(" · 검색: {} (Esc 해제)", app.search.text()));
    }
    if let Some(error) = error {
        title.push_str(&format!(" · 새로고침 실패: {error}"));
    }
    title
}

fn pull_request_list(app: &App, width: usize, palette: &Palette) -> List<'static> {
    let line_width = width.saturating_sub(PANEL_BORDER_WIDTH + HIGHLIGHT_SYMBOL.width());
    let items = app.rows.iter().map(|row| match row {
        Row::Repository(name) => ListItem::new(Line::from(name.clone().bold())),
        Row::PullRequest(index) => {
            let pull_request = &app.pull_requests[*index];
            ListItem::new(pull_request_line(pull_request, line_width, palette))
        }
    });
    List::new(items)
        .block(panel(&list_title(app, app.error.as_deref())))
        .highlight_style(Style::new().bold().reversed())
        .highlight_symbol(HIGHLIGHT_SYMBOL)
}

/// 번호와 배지는 항상 보이게 두고, 남는 폭에 맞춰 제목을 자른다.
fn pull_request_line(pull_request: &PullRequest, width: usize, palette: &Palette) -> Line<'static> {
    let number = format!("{PULL_REQUEST_INDENT}#{} ", pull_request.number);
    let badges = badges(pull_request, palette);
    let badges_width: usize = badges.iter().map(Span::width).sum();
    let title_width = width
        .saturating_sub(number.width() + badges_width)
        .max(MIN_TITLE_WIDTH);

    let mut spans = vec![
        number.dim(),
        Span::raw(truncate(&pull_request.title, title_width)),
    ];
    spans.extend(badges);
    Line::from(spans)
}

fn badges(pull_request: &PullRequest, palette: &Palette) -> Vec<Span<'static>> {
    let mut badges = Vec::new();
    if let Some(stack) = pull_request.stack {
        badges.push(format!("  스택 {}/{}", stack.position, stack.size).fg(palette.stack));
    }
    if pull_request.human_comments > 0 {
        badges.push(format!("  코멘트 {}", pull_request.human_comments).fg(palette.comment));
    }
    if pull_request.open_threads > 0 {
        badges.push(
            format!("  미해결 {}", pull_request.open_threads)
                .fg(palette.danger)
                .bold(),
        );
    }
    if pull_request.reference_count() > 0 {
        badges.push(format!("  참조 {}", pull_request.reference_count()).fg(palette.reference));
    }
    badges
}

/// `text`가 `max_width` 칸을 넘으면 넘치는 부분을 말줄임표로 바꾼다.
fn truncate(text: &str, max_width: usize) -> String {
    if text.width() <= max_width {
        return text.to_owned();
    }
    let (kept, _) = text.unicode_truncate(max_width.saturating_sub(ELLIPSIS.width()));
    format!("{kept}{ELLIPSIS}")
}

/// 참조가 많을수록 상세 패널이 한도까지 커진다.
fn detail_height(selected: Option<&PullRequest>) -> u16 {
    let references = selected.map_or(0, PullRequest::reference_count);
    DETAIL_SUMMARY_LINES + references.clamp(1, MAX_REFERENCE_LINES) as u16 + PANEL_BORDER_HEIGHT
}

fn detail_panel(app: &App, area: Rect, palette: &Palette) -> Paragraph<'static> {
    let Some(pull_request) = app.selected() else {
        return Paragraph::new("선택한 PR이 없어요".dim()).block(panel("상세"));
    };
    let reference_capacity = area
        .height
        .saturating_sub(DETAIL_SUMMARY_LINES + PANEL_BORDER_HEIGHT);
    let mut lines = vec![
        Line::from(vec![
            format!("#{} ", pull_request.number).dim(),
            pull_request.title.clone().bold(),
        ]),
        Line::from(pull_request.url.clone().underlined()),
        labeled("스택", stack_summary(pull_request)),
        labeled("코멘트", comment_summary(pull_request)),
    ];
    lines.extend(reference_lines(
        pull_request,
        app.focused_reference(),
        usize::from(reference_capacity),
        palette,
    ));
    Paragraph::new(lines).block(panel("상세"))
}

fn labeled(label: &str, value: String) -> Line<'static> {
    Line::from(vec![format!("{label}  ").dim(), Span::raw(value)])
}

fn stack_summary(pull_request: &PullRequest) -> String {
    let Some(stack) = pull_request.stack else {
        return "없음".into();
    };
    let position = format!("{}/{}", stack.position, stack.size);
    match stack.parent {
        Some(parent) => format!("{position} · #{parent} 위에 쌓임"),
        None => format!("{position} · 맨 아래"),
    }
}

fn comment_summary(pull_request: &PullRequest) -> String {
    if pull_request.human_comments == 0 {
        return "없음".into();
    }
    let mut summary = format!("{}개", pull_request.human_comments);
    if pull_request.open_threads > 0 {
        summary.push_str(&format!(" · 미해결 스레드 {}", pull_request.open_threads));
    }
    format!("{summary} · {}", pull_request.commenters.join(", "))
}

/// 참조를 `capacity`줄 안에 나열한다. 넘치면 고른 참조가 보이도록 밀고, 마지막 줄에 가려진 수를 적는다.
fn reference_lines(
    pull_request: &PullRequest,
    focused: usize,
    capacity: usize,
    palette: &Palette,
) -> Vec<Line<'static>> {
    let total = pull_request.reference_count();
    if total == 0 {
        return vec![labeled("참조", "없음".into())];
    }
    let shown = if total > capacity {
        capacity.saturating_sub(1)
    } else {
        total
    };
    let first = (focused + 1).saturating_sub(shown);
    let mentions = pull_request.mentions.len();
    let mut lines: Vec<Line> = pull_request
        .references()
        .enumerate()
        .skip(first)
        .take(shown)
        .map(|(index, reference)| {
            let label = match index {
                _ if index != first && index != mentions => REFERENCE_INDENT,
                _ if index < mentions => MENTIONS_LABEL,
                _ => MENTIONED_BY_LABEL,
            };
            reference_line(reference, label, index == focused, palette)
        })
        .collect();
    if shown < total {
        lines.push(Line::from(
            format!(
                "{REFERENCE_INDENT}{REFERENCE_MARKER_INDENT}외 {}개",
                total - shown
            )
            .dim(),
        ));
    }
    lines
}

/// `owner/name#번호 (상태) 제목`. 본문 표기에서만 알아낸 대상은 제목이 없다.
fn reference_line(
    reference: &Reference,
    label: &'static str,
    focused: bool,
    palette: &Palette,
) -> Line<'static> {
    let name = reference.short_name();
    let mut spans = vec![label.dim()];
    if focused {
        spans.push(FOCUSED_REFERENCE_MARKER.fg(palette.accent));
        spans.push(name.bold());
    } else {
        spans.push(Span::raw(REFERENCE_MARKER_INDENT));
        spans.push(Span::raw(name));
    }
    if let Some((state, color)) = state_tag(reference.state, palette) {
        spans.push(format!(" ({state})").fg(color));
    }
    if let Some(title) = &reference.title {
        spans.push(Span::raw(format!(" {title}")));
    }
    Line::from(spans)
}

/// 열려 있는 남의 PR·이슈와 상태를 모르는 대상에는 표시를 붙이지 않는다.
fn state_tag(state: ReferenceState, palette: &Palette) -> Option<(&'static str, Color)> {
    match state {
        ReferenceState::Mine => Some(("내 PR", palette.accent)),
        ReferenceState::Closed => Some(("닫힘", palette.danger)),
        ReferenceState::Merged => Some(("머지됨", palette.stack)),
        ReferenceState::Open | ReferenceState::Unknown => None,
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::KeyCode;
    use ratatui::style::Color;
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;
    use crate::app::references::tests::reference_to;
    use crate::app::tests::{
        app_scoped, app_with, organization, press, pull_request, repository, type_text,
    };
    use crate::pr::Stack;

    /// 화면 내용을 줄 단위 문자열로 만든다. 전각 문자 뒤의 채움 칸은 건너뛴다.
    fn screen_lines(app: &App, width: u16, height: u16) -> Vec<String> {
        let terminal = draw(app, width, height);
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| {
                let mut line = String::new();
                let mut skip = 0;
                for x in 0..width {
                    if skip > 0 {
                        skip -= 1;
                        continue;
                    }
                    let symbol = buffer[(x, y)].symbol();
                    line.push_str(symbol);
                    skip = symbol.width().saturating_sub(1);
                }
                line
            })
            .collect()
    }

    fn draw(app: &App, width: u16, height: u16) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        terminal
    }

    /// 화면에서 `text`가 시작하는 칸의 글자색.
    fn color_of(app: &App, text: &str) -> Color {
        let (width, height) = (100, 24);
        let terminal = draw(app, width, height);
        let buffer = terminal.backend().buffer();
        let first = text.chars().next().unwrap().to_string();
        let lines = screen_lines(app, width, height);
        let (y, line) = lines
            .iter()
            .enumerate()
            .find(|(_, line)| line.contains(text))
            .unwrap_or_else(|| panic!("{text} 없음"));
        let column = line[..line.find(text).unwrap()].width() as u16;
        let cell = &buffer[(column, y as u16)];
        assert_eq!(cell.symbol(), first);
        cell.fg
    }

    fn reviewed() -> PullRequest {
        PullRequest {
            title: "결제 취소 금액 검증 추가".into(),
            stack: Some(Stack {
                position: 2,
                size: 3,
                parent: Some(11),
            }),
            human_comments: 4,
            commenters: vec!["alice".into(), "bob".into()],
            open_threads: 1,
            ..pull_request("acme/api", 12)
        }
    }

    /// 내 PR 하나와 남의 PR 둘을 언급하고, 이슈 하나에게 언급되는 PR.
    fn linked() -> PullRequest {
        let mut untitled = reference_to(
            &pull_request("octocat/spoon-knife", 8),
            ReferenceState::Unknown,
        );
        untitled.title = None;
        PullRequest {
            mentions: vec![
                reference_to(&pull_request("acme/web", 3), ReferenceState::Mine),
                reference_to(&pull_request("acme/infra", 40), ReferenceState::Merged),
                untitled,
            ],
            mentioned_by: vec![
                reference_to(
                    &pull_request("octocat/hello-world", 5),
                    ReferenceState::Closed,
                ),
                reference_to(
                    &pull_request("octocat/hello-world", 6),
                    ReferenceState::Open,
                ),
            ],
            ..pull_request("acme/api", 12)
        }
    }

    #[test]
    fn shows_the_scope_grouped_rows_badges_and_the_selected_detail() {
        let app = app_with(vec![
            reviewed(),
            pull_request("acme/web", 3),
            pull_request("acme-global/recon", 7),
        ]);

        let screen = screen_lines(&app, 100, 24).join("\n");

        assert!(screen.contains("│ 전체 (3) "), "{screen}");
        assert!(screen.contains("│  acme/api "), "{screen}");
        assert!(screen.contains("▶   #12 결제 취소 금액 검증 추가  스택 2/3  코멘트 4  미해결 1"));
        assert!(screen.contains("#3 PR 3"), "{screen}");
        assert!(screen.contains("acme-global/recon"), "{screen}");
        assert!(screen.contains("https://github.com/acme/api/pull/12"));
        assert!(screen.contains("스택  2/3 · #11 위에 쌓임"), "{screen}");
        assert!(screen.contains("코멘트  4개 · 미해결 스레드 1 · alice, bob"));
        assert!(screen.contains("참조  없음"), "{screen}");
    }

    #[test]
    fn the_title_names_an_organization_or_a_repository_scope() {
        let pull_requests = || {
            vec![
                reviewed(),
                pull_request("acme/web", 3),
                pull_request("acme-global/recon", 7),
            ]
        };

        let screen = screen_lines(&app_scoped(organization("acme"), pull_requests()), 100, 24);
        assert!(screen[1].contains("│ 조직 acme (2) "), "{}", screen[1]);
        assert!(screen[4].starts_with("│  api "), "{}", screen[4]);
        assert!(!screen.join("\n").contains("recon"));

        let screen = screen_lines(
            &app_scoped(repository("acme/api"), pull_requests()),
            100,
            24,
        );
        assert!(screen[1].contains("│ 레포 acme/api (1) "), "{}", screen[1]);
        assert!(screen[4].starts_with("│  acme/api "), "{}", screen[4]);
        assert!(!screen.join("\n").contains("#3 PR 3"));
    }

    #[test]
    fn a_long_title_is_cut_so_that_badges_stay_visible() {
        let mut long = reviewed();
        long.title = "아주 긴 제목 ".repeat(20);
        let app = app_with(vec![long]);

        let lines = screen_lines(&app, 60, 20);

        let row = lines.iter().find(|line| line.contains("#12")).unwrap();
        assert!(row.contains("…  스택 2/3  코멘트 4  미해결 1"), "{row}");
        assert_eq!(row.width(), 60, "{row}");
    }

    #[test]
    fn truncate_counts_wide_characters_as_two_columns() {
        assert_eq!(truncate("abc", 3), "abc");
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("가나다라", 5), "가나…");
        assert_eq!(truncate("가나다라", 8), "가나다라");
    }

    #[test]
    fn an_empty_scope_and_an_error_explain_themselves() {
        let mut app = app_with(Vec::new());
        let screen = screen_lines(&app, 80, 20).join("\n");
        assert!(screen.contains("│ 전체 (0) "), "{screen}");
        assert!(screen.contains("│열린 PR이 없어요"), "{screen}");
        assert!(screen.contains("선택한 PR이 없어요"), "{screen}");

        let scoped = app_scoped(organization("nobody"), vec![reviewed()]);
        let screen = screen_lines(&scoped, 80, 20).join("\n");
        assert!(screen.contains("│ 조직 nobody (0) "), "{screen}");
        assert!(
            screen.contains("조직 nobody에 열린 PR이 없어요"),
            "{screen}"
        );

        let scoped = app_scoped(repository("acme/gone"), vec![reviewed()]);
        let screen = screen_lines(&scoped, 80, 20).join("\n");
        assert!(
            screen.contains("레포 acme/gone에 열린 PR이 없어요"),
            "{screen}"
        );

        app.error = Some("gh api graphql 실패: 로그인 필요".into());
        let screen = screen_lines(&app, 80, 20).join("\n");
        assert!(
            screen.contains("gh api graphql 실패: 로그인 필요"),
            "{screen}"
        );
    }

    #[test]
    fn a_small_terminal_asks_for_more_room() {
        let app = app_with(vec![reviewed()]);

        let screen = screen_lines(&app, 30, 8).join("\n");

        assert!(screen.contains("터미널을 40 x 16 이상으로"), "{screen}");
    }

    #[test]
    fn truncation_never_splits_a_wide_character_or_exceeds_the_width() {
        assert_eq!(truncate("가나다라", 4), "가…");
        assert_eq!(truncate("가나다라", 1), "…");
        assert_eq!(truncate("a가b나", 4), "a가…");
        assert_eq!(truncate("", 0), "");
        for width in 1..12 {
            assert!(truncate("결제 cancel 금액 검증", width).width() <= width);
        }
    }

    #[test]
    fn key_hints_list_the_scope_search_reference_and_theme_keys() {
        let app = app_with(vec![reviewed()]);

        let screen = screen_lines(&app, 100, 24).join("\n");

        for hint in [
            "↑↓ 선택",
            "1 전체",
            "2 조직",
            "3 레포",
            "/ 검색",
            "Tab 참조 선택",
            "f 참조로 이동",
            "T 테마 전환",
        ] {
            assert!(screen.contains(hint), "{hint}\n{screen}");
        }
        assert!(!screen.contains("탭 이동"), "{screen}");
        assert!(!screen.contains("탭 전환"), "{screen}");
    }

    #[test]
    fn the_search_box_replaces_the_help_panel_while_typing() {
        let mut app = app_with(vec![reviewed(), pull_request("acme/web", 3)]);
        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "결제");

        let terminal = draw(&app, 100, 24);
        let screen = screen_lines(&app, 100, 24).join("\n");

        assert!(screen.contains("검색 · Enter 유지 · Esc 해제"), "{screen}");
        assert!(!screen.contains("안내"), "{screen}");
        assert!(screen.contains("│결제"), "{screen}");
        let cursor = terminal.backend().cursor_position();
        assert_eq!((cursor.x, cursor.y), (5, 20));
    }

    #[test]
    fn a_kept_filter_shows_in_the_list_title_and_the_scope_count() {
        let mut app = app_with(vec![
            reviewed(),
            pull_request("acme/web", 3),
            pull_request("acme-global/recon", 7),
        ]);
        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "결제");
        press(&mut app, KeyCode::Enter);

        let screen = screen_lines(&app, 100, 24).join("\n");

        assert!(screen.contains("목록 · 검색: 결제 (Esc 해제)"), "{screen}");
        assert!(screen.contains("│ 전체 (1/3) "), "{screen}");
        assert!(screen.contains("#12"), "{screen}");
        assert!(!screen.contains("#3 PR 3"), "{screen}");
        assert!(screen.contains("'결제' 검색 중 · Esc 해제"), "{screen}");
    }

    #[test]
    fn a_filter_without_matches_says_so() {
        let mut app = app_scoped(organization("acme"), vec![reviewed()]);
        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "없는말");

        let screen = screen_lines(&app, 100, 24).join("\n");

        assert!(screen.contains("'없는말' 검색 결과가 없어요"), "{screen}");
        assert!(screen.contains("│ 조직 acme (0/1) "), "{screen}");
        assert!(screen.contains("선택한 PR이 없어요"), "{screen}");
    }

    #[test]
    fn the_theme_changes_the_colors_on_screen() {
        let mut linked = linked();
        linked.number = 13;
        let mut app = app_with(vec![reviewed(), linked]);
        press(&mut app, KeyCode::Down);
        assert_eq!(color_of(&app, "전체 (2)"), Color::Cyan);
        assert_eq!(color_of(&app, "스택 2/3"), Color::Magenta);
        assert_eq!(color_of(&app, "미해결 1"), Color::Red);
        assert_eq!(color_of(&app, "참조 5"), Color::Green);

        press(&mut app, KeyCode::Char('T'));

        let light = appearance::palette(app.appearance);
        assert_eq!(color_of(&app, "전체 (2)"), light.accent);
        assert_eq!(color_of(&app, "스택 2/3"), light.stack);
        assert_eq!(color_of(&app, "코멘트 4"), light.comment);
        assert_eq!(color_of(&app, "미해결 1"), light.danger);
        assert_eq!(color_of(&app, "참조 5"), light.reference);
        assert_eq!(color_of(&app, "(머지됨)"), light.stack);
        assert_eq!(color_of(&app, "(닫힘)"), light.danger);
        assert_eq!(color_of(&app, "라이트 테마"), light.notice);
    }

    #[test]
    fn the_picker_shows_choices_with_counts_over_the_list() {
        let mut app = app_with(vec![
            reviewed(),
            pull_request("acme/web", 3),
            pull_request("octocat/hello-world", 9),
        ]);
        press(&mut app, KeyCode::Char('2'));
        press(&mut app, KeyCode::Down);

        let terminal = draw(&app, 100, 24);
        let lines = screen_lines(&app, 100, 24);
        let screen = lines.join("\n");

        assert!(
            screen.contains("조직 고르기 · ↑↓ 선택 · Enter 확정 · Esc 취소"),
            "{screen}"
        );
        assert!(screen.contains("│  acme (2) "), "{screen}");
        assert!(screen.contains("│▶ octocat (1) "), "{screen}");
        assert!(screen.contains("│ 전체 (3) "), "{screen}");
        let input_row = lines
            .iter()
            .position(|line| line.contains("조직 고르기"))
            .unwrap();
        let cursor = terminal.backend().cursor_position();
        assert_eq!((cursor.x, usize::from(cursor.y)), (16, input_row + 1));
    }

    #[test]
    fn the_picker_shows_what_was_typed_and_says_when_nothing_matches() {
        let mut app = app_with(vec![reviewed(), pull_request("octocat/hello-world", 9)]);
        press(&mut app, KeyCode::Char('3'));
        type_text(&mut app, "hello");

        let screen = screen_lines(&app, 100, 24).join("\n");
        assert!(screen.contains("레포 고르기"), "{screen}");
        assert!(screen.contains("│hello "), "{screen}");
        assert!(screen.contains("│▶ octocat/hello-world (1) "), "{screen}");
        assert!(!screen.contains("acme/api (1)"), "{screen}");

        type_text(&mut app, "zzz");
        let screen = screen_lines(&app, 100, 24).join("\n");
        assert!(screen.contains("'hellozzz' 검색 결과가 없어요"), "{screen}");
    }

    #[test]
    fn references_show_as_a_badge_and_as_detail_lines_with_their_state() {
        let app = app_with(vec![linked()]);

        let screen = screen_lines(&app, 100, 24).join("\n");

        assert!(screen.contains("#12 PR 12  참조 5"), "{screen}");
        assert!(
            screen.contains("│언급함  ▸ acme/web#3 (내 PR) PR 3 "),
            "{screen}"
        );
        assert!(
            screen.contains("│          acme/infra#40 (머지됨) PR 40 "),
            "{screen}"
        );
        assert!(
            screen.contains("│          octocat/spoon-knife#8 "),
            "{screen}"
        );
        assert!(
            screen.contains("│언급됨    octocat/hello-world#5 (닫힘) PR 5 "),
            "{screen}"
        );
        assert!(
            screen.contains("│          octocat/hello-world#6 PR 6 "),
            "{screen}"
        );
        assert!(!screen.contains("참조  없음"), "{screen}");
    }

    #[test]
    fn the_focused_reference_follows_tab() {
        let mut app = app_with(vec![linked()]);
        press(&mut app, KeyCode::BackTab);

        let screen = screen_lines(&app, 100, 24).join("\n");

        assert!(screen.contains("│언급함    acme/web#3 "), "{screen}");
        assert!(
            screen.contains("│        ▸ octocat/hello-world#6 "),
            "{screen}"
        );
    }

    #[test]
    fn more_references_than_fit_are_counted_and_the_focused_one_stays_visible() {
        let mut many = linked();
        many.mentioned_by = (20..30)
            .map(|number| {
                reference_to(
                    &pull_request("octocat/hello-world", number),
                    ReferenceState::Open,
                )
            })
            .collect();
        let mut app = app_with(vec![many]);

        let screen = screen_lines(&app, 100, 30).join("\n");
        assert!(screen.contains("│언급함  ▸ acme/web#3 "), "{screen}");
        assert!(screen.contains("octocat/hello-world#21 "), "{screen}");
        assert!(!screen.contains("octocat/hello-world#22 "), "{screen}");
        assert!(screen.contains("│          외 8개 "), "{screen}");

        press(&mut app, KeyCode::BackTab);
        let screen = screen_lines(&app, 100, 30).join("\n");
        assert!(
            screen.contains("│언급됨    octocat/hello-world#25 "),
            "{screen}"
        );
        assert!(
            screen.contains("│        ▸ octocat/hello-world#29 "),
            "{screen}"
        );
        assert!(!screen.contains("acme/web#3"), "{screen}");
        assert!(screen.contains("외 8개"), "{screen}");
    }

    #[test]
    fn a_short_terminal_keeps_the_list_and_only_counts_the_references() {
        let app = app_with(vec![linked()]);

        let screen = screen_lines(&app, 100, 18).join("\n");

        assert!(screen.contains("#12 PR 12  참조 5"), "{screen}");
        assert!(screen.contains("│          외 5개 "), "{screen}");
        assert!(!screen.contains("acme/web#3"), "{screen}");
    }
}
