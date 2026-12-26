mod dialog;
mod diff_pane;
mod file_list;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, List, ListItem, Paragraph},
};
use tui_kit::layout::{KeyHint, key_hint_lines};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use self::{dialog::draw_dialog, diff_pane::draw_diff_pane, file_list::draw_file_list};
use crate::{
    app::{App, Focus},
    git::{Change, Whitespace, escape_controls},
};

const HINT_KEY_COLOR: Color = Color::Cyan;
const MIN_WIDTH: u16 = 40;
const MIN_HEIGHT: u16 = 10;
const HEADER_SUMMARY_LINES: u16 = 2;
const MIN_BODY_HEIGHT: u16 = 3;
const SIDE_BY_SIDE_MIN_WIDTH: u16 = 90;
const FILE_LIST_MIN_WIDTH: u16 = 28;
const FILE_LIST_MAX_WIDTH: u16 = 60;
const FILE_LIST_MIN_HEIGHT: u16 = 3;
const VIEW_HINTS: &[KeyHint] = &[
    ("v", "보기"),
    ("Tab", "펼치기/돌아가기"),
    ("i", "들여쓰기"),
    ("I", "가이드"),
    ("W", "공백"),
    ("n/p", "파일"),
    ("x", "리뷰 완료"),
    ("N/P", "미리뷰 파일"),
    ("y", "경로 복사"),
    ("+/-", "문맥"),
    ("/", "검색"),
    ("?", "도움말"),
    ("q", "종료"),
];
const COMPARISON_HINTS: &[KeyHint] = &[
    ("w", "작업 트리"),
    ("s", "스테이징"),
    ("u", "언스테이징"),
    ("m", "merge-base/tip"),
    ("r", "다시 읽기"),
];

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        frame.render_widget(
            Paragraph::new(format!(
                "터미널을 {MIN_WIDTH} x {MIN_HEIGHT} 이상으로 늘려 주세요.\nq 종료"
            )),
            area,
        );
        return;
    }
    let footer_lines = footer_lines(app, area.width);
    let footer_height =
        (footer_lines.len() as u16).min(area.height - HEADER_SUMMARY_LINES - MIN_BODY_HEIGHT);
    let path_lines = wrap_name(&focused_path(app), usize::from(area.width));
    let header_height = (usize::from(HEADER_SUMMARY_LINES) + path_lines.len())
        .min(usize::from(area.height - MIN_BODY_HEIGHT - footer_height))
        as u16;
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(header_height),
        Constraint::Min(MIN_BODY_HEIGHT),
        Constraint::Length(footer_height),
    ])
    .areas(area);
    draw_header(frame, app, header, path_lines);
    let empty_message = empty_message(app);
    let diff = match app.focus {
        Focus::Files => {
            let [files, diff] = split_files_and_diff(body);
            draw_file_list(frame, app, files, empty_message);
            diff
        }
        Focus::Diff => body,
    };
    draw_diff_pane(frame, app, diff, empty_message);
    frame.render_widget(Paragraph::new(footer_lines), footer);
    draw_dialog(frame, app, body);
}

fn focused_path(app: &App) -> String {
    match app.focus {
        Focus::Files => app
            .tree
            .current()
            .map(|entry| escape_controls(&entry.path.to_string_lossy())),
        Focus::Diff => app.selected().map(Change::label),
    }
    .unwrap_or_default()
}

fn empty_message(app: &App) -> Option<&'static str> {
    if !app.visible.is_empty() {
        None
    } else if app.snapshot.changes.is_empty() {
        Some("이 비교에는 변경 사항이 없습니다.")
    } else if !app.query.is_empty() {
        Some("일치하는 파일이 없습니다. Esc로 검색을 지웁니다.")
    } else {
        Some("변경된 파일이 모두 테스트입니다. t를 누르면 표시합니다.")
    }
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect, path_lines: Vec<String>) {
    let root = app
        .repo
        .root
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let whitespace = match app.whitespace {
        Whitespace::Compared => "",
        Whitespace::Ignored => "  [공백 무시]",
    };
    let (reviewed, reviewable) = app.review_progress();
    let mut heading = vec![
        Line::from(vec![
            "diff-tui  ".cyan().bold(),
            Span::raw(escape_controls(&root)),
            format!(
                "    파일 {}개, 숨긴 테스트 {}개, 리뷰 {reviewed}/{reviewable}",
                app.visible.len(),
                app.hidden_test_count()
            )
            .dim(),
        ]),
        Line::from(format!(
            "{}    [{}]  [{}]  [{}]{whitespace}",
            escape_controls(&app.mode.label()),
            app.display.mode.label(),
            app.display.appearance.display_name(),
            app.context.label(),
        )),
    ];
    heading.extend(path_lines.into_iter().map(|line| Line::from(line).dim()));
    frame.render_widget(Paragraph::new(heading), area);
}

fn split_files_and_diff(body: Rect) -> [Rect; 2] {
    if body.width >= SIDE_BY_SIDE_MIN_WIDTH {
        Layout::horizontal([
            Constraint::Length((body.width / 3).clamp(FILE_LIST_MIN_WIDTH, FILE_LIST_MAX_WIDTH)),
            Constraint::Min(0),
        ])
        .areas(body)
    } else {
        Layout::vertical([
            Constraint::Length((body.height / 3).max(FILE_LIST_MIN_HEIGHT)),
            Constraint::Min(0),
        ])
        .areas(body)
    }
}

fn footer_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    let mut lines = match status_line(app) {
        Some(status) => {
            let mut lines = vec![status];
            lines.extend(key_hint_lines(&[COMPARISON_HINTS], width, HINT_KEY_COLOR));
            lines
        }
        None => key_hint_lines(&[VIEW_HINTS, COMPARISON_HINTS], width, HINT_KEY_COLOR),
    };
    lines.push(Line::from(format!("자동 새로고침 1초 · {}", position_label(app))).dim());
    lines
}

fn status_line(app: &App) -> Option<Line<'static>> {
    if let Some(error) = app.error.as_ref().or(app.refresh_error.as_ref()) {
        return Some(Line::from(error.clone().red()));
    }
    if let Some(notice) = &app.notice {
        return Some(Line::from(notice.clone().green()));
    }
    app.searching.then(|| {
        Line::from(
            format!(
                "/{}  (입력해 필터 · Enter 유지 · Esc 지우기)",
                escape_controls(&app.query)
            )
            .yellow(),
        )
    })
}

fn position_label(app: &App) -> String {
    match app.focus {
        Focus::Files => format!(
            "항목 {}/{}",
            app.tree.state.selected().map_or(0, |index| index + 1),
            app.tree.entries.len()
        ),
        Focus::Diff => {
            let row = if app.display.rows.is_empty() {
                0
            } else {
                app.scroll + 1
            };
            format!("행 {row}/{}", app.display.rows.len())
        }
    }
}

fn panel(title: &str, focused: bool) -> Block<'_> {
    let border = if focused {
        Style::new().cyan()
    } else {
        Style::new().dark_gray()
    };
    Block::bordered().title(title).border_style(border)
}

fn selectable_list<'a>(items: Vec<ListItem<'a>>, selection: Color) -> List<'a> {
    List::new(items)
        .highlight_style(Style::new().bg(selection).bold())
        .highlight_symbol("> ")
}

fn wrap_name(name: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for grapheme in name.graphemes(true) {
        if !line.is_empty() && used + grapheme.width() > width {
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        line.push_str(grapheme);
        used += grapheme.width();
    }
    lines.push(line);
    lines
}

/// Screen contents as one string, skipping the filler cell after each wide character.
#[cfg(test)]
pub fn screen_text(buffer: &ratatui::buffer::Buffer) -> String {
    let mut text = String::new();
    let mut skip = 0;
    for cell in &buffer.content {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        text.push_str(cell.symbol());
        skip = cell.symbol().width().saturating_sub(1);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{Dialog, TestFiles},
        git::{Comparison, Mode, Repository, Snapshot},
    };
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn empty_filtered_and_small_screens_render() {
        let mut app = App::from_snapshot(
            Repository {
                root: "/example".into(),
            },
            Mode::Working,
            TestFiles::Hidden,
            Snapshot {
                comparison: Comparison::Unstaged,
                changes: vec![],
                line_counts: vec![],
                content_ids: vec![],
            },
        )
        .unwrap();
        for (width, height) in [(120, 32), (60, 20), (40, 10), (15, 5), (1, 1)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            app.dialog = Some(Dialog::Help);
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            app.dialog = None;
        }
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let text = screen_text(terminal.backend().buffer());
        assert!(text.contains("이 비교에는 변경 사항이 없습니다."));
    }
}
