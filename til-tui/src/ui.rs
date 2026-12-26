use chrono::{Datelike, NaiveDate, Weekday};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, List, ListItem, Paragraph},
};
use tui_input::Input;
use tui_kit::appearance::Appearance;
use tui_kit::input::{input_box, input_cursor};
use tui_kit::layout::{KeyHint, centered_rect, help_panel, key_hint_lines, render_if_too_small};
use tui_kit::mode::Mode;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, SearchDialog, VisibleRow};
use crate::appearance::palette;
use crate::domain::{DateGroup, TilEntry, today};

const MIN_SIZE: (u16, u16) = (40, 12);
const TITLE_HEIGHT: u16 = 3;
const MIN_LIST_HEIGHT: u16 = 2;
const INSERT_PANEL_HEIGHT: u16 = 8;
/// 안내 패널에서 키 힌트 외에 차지하는 줄: 위아래 테두리와 상태 줄.
const HELP_PANEL_CHROME_HEIGHT: u16 = 3;
const EDIT_DIALOG_WIDTH_PERCENT: u16 = 70;
const EDIT_DIALOG_HEIGHT: u16 = 8;
const DATE_JUMP_HEIGHT: u16 = 3;
const SEARCH_DIALOG_WIDTH_PERCENT: u16 = 80;
const SEARCH_DIALOG_HEIGHT: u16 = 16;
const SEARCH_INPUT_HEIGHT: u16 = 3;
const HIGHLIGHT_SYMBOL: &str = "▶ ";
const LIST_BORDER_WIDTH: usize = 2;
const MIN_ENTRY_TEXT_WIDTH: usize = 8;
const INSERT_PANEL_TITLE: &str =
    "배운 내용 · Enter 추가 · Shift+Enter 개행 · ←→ 주 이동 · 'out' 출력 · Esc 명령모드";
const EDIT_DIALOG_TITLE: &str = "기록 편집 · Enter 저장 · Shift+Enter 개행 · Esc 취소";
const DATE_JUMP_TITLE: &str = "날짜 이동 · Enter 이동 · Esc 취소";
const SEARCH_INPUT_TITLE: &str = "검색 · ↑↓ 선택 · Enter 이동 · Esc 취소";
const KEY_HINTS: &[&[KeyHint]] = &[
    &[
        ("i", "입력"),
        ("e", "편집"),
        ("d", "삭제"),
        ("u", "되돌리기"),
        ("Ctrl+r", "다시 실행"),
        ("y", "복사"),
        ("Y", "주 복사"),
        ("o", "출력"),
    ],
    &[
        ("↑↓", "선택"),
        ("←→", "주 이동"),
        ("t", "오늘"),
        ("g", "날짜 이동"),
        ("/", "검색"),
        ("T", "테마"),
        ("Enter", "접기/펼치기"),
        ("Shift+←→", "기록 날짜 이동"),
        ("q", "종료"),
    ],
];

pub(crate) fn render(frame: &mut Frame, app: &mut App) {
    if render_if_too_small(frame, MIN_SIZE, "터미널을 40 x 12 이상으로 늘려 주세요") {
        return;
    }
    let inner_width = frame.area().width.saturating_sub(2);
    let colors = palette(app.appearance);
    let hints = key_hint_lines(KEY_HINTS, inner_width, colors.accent);
    let bottom_height = match app.mode {
        Mode::Insert => INSERT_PANEL_HEIGHT,
        Mode::Normal => hints.len() as u16 + HELP_PANEL_CHROME_HEIGHT,
    };
    let [top, middle, bottom] = Layout::vertical([
        Constraint::Length(TITLE_HEIGHT),
        Constraint::Min(MIN_LIST_HEIGHT),
        Constraint::Length(bottom_height),
    ])
    .areas(frame.area());

    let today = today();
    frame.render_widget(title(app, today), top);
    frame.render_stateful_widget(
        entry_list(app, middle.width, today),
        middle,
        &mut app.selection,
    );
    match app.mode {
        Mode::Insert => {
            frame.render_widget(
                input_box(INSERT_PANEL_TITLE, &app.input, bottom, colors.status),
                bottom,
            );
        }
        Mode::Normal => {
            frame.render_widget(help_panel(hints, &app.status, colors.status), bottom);
        }
    }

    let focused_input = if let Some(dialog) = &app.edit_dialog {
        let area = render_edit_dialog(frame, &dialog.input, colors.status);
        Some((area, &dialog.input))
    } else if let Some(input) = &app.date_jump {
        Some((render_date_jump(frame, input, colors.status), input))
    } else if let Some(dialog) = &mut app.search {
        let area = render_search_dialog(frame, dialog, app.appearance);
        Some((area, dialog.query.input()))
    } else if app.mode == Mode::Insert {
        Some((bottom, &app.input))
    } else {
        None
    };
    if let Some((area, input)) = focused_input {
        frame.set_cursor_position(input_cursor(area, input));
    }
}

fn render_edit_dialog(frame: &mut Frame, input: &Input, color: Color) -> Rect {
    let area = centered_rect(EDIT_DIALOG_WIDTH_PERCENT, EDIT_DIALOG_HEIGHT, frame.area());
    frame.render_widget(Clear, area);
    frame.render_widget(input_box(EDIT_DIALOG_TITLE, input, area, color), area);
    area
}

fn render_date_jump(frame: &mut Frame, input: &Input, color: Color) -> Rect {
    let area = centered_rect(EDIT_DIALOG_WIDTH_PERCENT, DATE_JUMP_HEIGHT, frame.area());
    frame.render_widget(Clear, area);
    frame.render_widget(input_box(DATE_JUMP_TITLE, input, area, color), area);
    area
}

/// 검색 창을 그리고 검색어 입력 칸의 영역을 돌려준다.
fn render_search_dialog(
    frame: &mut Frame,
    dialog: &mut SearchDialog,
    appearance: Appearance,
) -> Rect {
    let area = centered_rect(
        SEARCH_DIALOG_WIDTH_PERCENT,
        SEARCH_DIALOG_HEIGHT,
        frame.area(),
    );
    let [input_area, results_area] =
        Layout::vertical([Constraint::Length(SEARCH_INPUT_HEIGHT), Constraint::Min(0)]).areas(area);
    frame.render_widget(Clear, area);
    frame.render_widget(
        input_box(
            SEARCH_INPUT_TITLE,
            dialog.query.input(),
            input_area,
            palette(appearance).status,
        ),
        input_area,
    );
    frame.render_stateful_widget(
        search_results(dialog, appearance),
        results_area,
        &mut dialog.selection,
    );
    input_area
}

fn search_results(dialog: &SearchDialog, appearance: Appearance) -> List<'static> {
    let items = dialog.results.iter().map(|entry| {
        let first_line = entry.content.lines().next().unwrap_or("").to_owned();
        ListItem::new(Line::from(vec![
            format!("{}  ", entry.date_time_label()).fg(palette(appearance).accent),
            Span::raw(first_line),
        ]))
    });
    let title = if dialog.query.is_empty() {
        " 전체 기록 검색 ".to_owned()
    } else {
        format!(" 결과 {}개 ", dialog.results.len())
    };
    List::new(items)
        .block(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .title(title),
        )
        .highlight_style(Style::new().reversed().bold())
        .highlight_symbol(HIGHLIGHT_SYMBOL)
}

fn title(app: &App, today: NaiveDate) -> Paragraph<'static> {
    let selected_date = if app.selected_date == today {
        format!("{} (오늘)", app.selected_date)
    } else {
        app.selected_date.to_string()
    };
    let week = app.calendar_week();
    let palette = palette(app.appearance);
    Paragraph::new(Line::from(vec![
        " TIL ".fg(palette.accent).bold(),
        app.mode.badge(),
        Span::raw(" "),
        format!(
            " {} · {}~{} ",
            week.label(),
            week.start().format("%m.%d"),
            week.end().format("%m.%d")
        )
        .fg(palette.accent)
        .bold()
        .reversed(),
        format!(
            " 선택 {selected_date} · {}개 · [{}]",
            app.week_entry_count(),
            app.appearance.display_name()
        )
        .dim(),
    ]))
    .block(Block::bordered().border_type(BorderType::Rounded))
}

fn entry_list(app: &App, width: u16, today: NaiveDate) -> List<'static> {
    let item_width =
        usize::from(width).saturating_sub(LIST_BORDER_WIDTH + HIGHLIGHT_SYMBOL.width());
    let items = app
        .visible_rows
        .iter()
        .map(|row| match *row {
            VisibleRow::Date { group_index } => {
                date_item(app, &app.date_groups[group_index], today)
            }
            VisibleRow::Entry {
                group_index,
                entry_index,
            } => {
                let entries = &app.date_groups[group_index].entries;
                let is_last = entry_index + 1 == entries.len();
                entry_item(&entries[entry_index], item_width, is_last)
            }
        })
        .collect::<Vec<_>>();

    List::new(items)
        .block(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .title(" 주간 배운 내용 "),
        )
        .highlight_style(Style::new().reversed().bold())
        .highlight_symbol(HIGHLIGHT_SYMBOL)
}

fn date_item(app: &App, group: &DateGroup, today: NaiveDate) -> ListItem<'static> {
    let caret = if app.is_collapsed(group.date) {
        "▸"
    } else {
        "▾"
    };
    let is_today = group.date == today;
    let today_suffix = if is_today { " (오늘)" } else { "" };
    let weekday = weekday_label(group.date.weekday());
    let heading = format!("{caret} {} ({weekday}){today_suffix}", group.date);
    let palette = palette(app.appearance);
    let heading = if is_today {
        heading.fg(palette.today).bold()
    } else if group.entries.is_empty() {
        heading.dim()
    } else {
        heading.fg(palette.accent).bold()
    };
    ListItem::new(Line::from(vec![
        heading,
        format!("  {}개", group.entries.len()).dim(),
    ]))
}

fn weekday_label(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Mon => "월",
        Weekday::Tue => "화",
        Weekday::Wed => "수",
        Weekday::Thu => "목",
        Weekday::Fri => "금",
        Weekday::Sat => "토",
        Weekday::Sun => "일",
    }
}

fn entry_item(entry: &TilEntry, width: usize, is_last: bool) -> ListItem<'static> {
    let branch = if is_last { "└" } else { "├" };
    let prefix = format!("  {branch}─ {}  ", entry.time_label());
    let prefix_width = prefix.width();
    let continuation = " ".repeat(prefix_width);
    let available = width.saturating_sub(prefix_width).max(MIN_ENTRY_TEXT_WIDTH);

    let lines = tui_kit::text::wrap(&entry.content, available)
        .into_iter()
        .enumerate()
        .map(|(index, chunk)| {
            let line_prefix = if index == 0 {
                prefix.clone()
            } else {
                continuation.clone()
            };
            Line::from(vec![line_prefix.dim(), Span::raw(chunk)])
        })
        .collect::<Vec<_>>();
    ListItem::new(lines)
}

#[cfg(test)]
mod tests {
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;
    use crate::action::Action;
    use crate::db::SqliteTilRepository;

    fn rendered(app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>()
            .replace(' ', "")
    }

    fn normal_mode_app() -> App {
        let mut app = App::new(SqliteTilRepository::in_memory()).unwrap();
        app.apply(Action::EnterNormal).unwrap();
        app
    }

    #[test]
    fn key_hints_list_the_new_shortcuts() {
        let screen = rendered(&mut normal_mode_app());

        for hint in ["Ctrl+r다시실행", "Y주복사", "g날짜이동", "/검색"] {
            assert!(screen.contains(hint), "{hint}");
        }
    }

    #[test]
    fn search_dialog_shows_the_query_and_matching_entries() {
        let mut app = normal_mode_app();
        let date = NaiveDate::from_ymd_opt(2025, 1, 6).unwrap();
        app.repository_for_tests()
            .create_on(date, "서로게이트 페어\n둘째 줄")
            .unwrap();
        app.apply(Action::OpenSearch).unwrap();
        for character in "서로".chars() {
            let key = ratatui::crossterm::event::KeyEvent::from(
                ratatui::crossterm::event::KeyCode::Char(character),
            );
            app.apply(Action::SearchKey(key)).unwrap();
        }

        let screen = rendered(&mut app);

        assert!(screen.contains("검색·↑↓선택·Enter이동·Esc취소"));
        assert!(screen.contains("결과1개"));
        assert!(screen.contains("2025-01-06"));
        assert!(screen.contains("서로게이트페어"));
        assert!(!screen.contains("둘째줄"));
    }

    #[test]
    fn date_jump_dialog_is_drawn_over_the_list() {
        let mut app = normal_mode_app();
        app.apply(Action::OpenDateJump).unwrap();

        let screen = rendered(&mut app);

        assert!(screen.contains("날짜이동·Enter이동·Esc취소"));
        assert!(screen.contains("YYYY-MM-DD,today,yesterday"));
    }
}
