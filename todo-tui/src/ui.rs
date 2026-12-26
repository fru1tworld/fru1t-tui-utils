use std::collections::HashSet;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, List, ListItem, Paragraph},
};
use tui_input::Input;
use tui_kit::input::{input_box, input_cursor};
use tui_kit::layout::{KeyHint, centered_rect, help_panel, key_hint_lines, render_if_too_small};
use tui_kit::mode::Mode;
use unicode_width::UnicodeWidthStr;

use crate::app::App;
use crate::dialog::Popup;
use crate::domain::{Todo, TodoId};
use crate::theme::{Palette, palette};
use crate::tree::{self, ChildProgress};

const MIN_SIZE: (u16, u16) = (40, 10);
const TITLE_BAR_HEIGHT: u16 = 3;
const INPUT_BOX_HEIGHT: u16 = 3;
/// Borders plus the status line under the key hints.
const HELP_PANEL_CHROME_HEIGHT: u16 = 3;
const POPUP_WIDTH_PERCENT: u16 = 70;
/// Text keeps at least this many columns even when the prefix leaves less.
const MIN_TEXT_WIDTH: usize = 8;
const KEY_HINTS: &[&[KeyHint]] = &[
    &[
        ("i", "입력"),
        ("s", "하위추가"),
        ("e", "편집"),
        ("space", "완료"),
        ("d", "삭제"),
        ("u", "되돌리기"),
        ("Ctrl+r", "다시 실행"),
        ("y", "복사"),
    ],
    &[
        ("↑↓", "이동"),
        ("←", "접기"),
        ("→", "펼치기"),
        ("Shift+←", "넣기"),
        ("Shift+→", "빼기"),
        ("Shift+↑↓", "순서"),
        ("/", "검색"),
        ("c", "완료 숨김"),
    ],
    &[
        ("1-5", "탭 전환"),
        ("n", "새 탭"),
        ("x", "탭 닫기"),
        ("r", "탭 이름"),
        ("{}", "탭 순서"),
        ("Tab+←→", "탭으로 보내기"),
        ("T", "테마"),
        ("q", "종료"),
    ],
];

pub(crate) fn render(frame: &mut Frame, app: &mut App) {
    if render_if_too_small(frame, MIN_SIZE, "터미널을 40 x 10 이상으로 늘려 주세요") {
        return;
    }
    let area = frame.area();
    let palette = palette(app.appearance);
    let hints = key_hint_lines(KEY_HINTS, area.width.saturating_sub(2), palette.accent);
    let footer_height = match footer_input(app) {
        Some(_) => INPUT_BOX_HEIGHT,
        None => hints.len() as u16 + HELP_PANEL_CHROME_HEIGHT,
    };

    let [header, list_area, footer] = Layout::vertical([
        Constraint::Length(TITLE_BAR_HEIGHT),
        Constraint::Min(1),
        Constraint::Length(footer_height),
    ])
    .areas(area);

    frame.render_widget(title_bar(app, palette), header);
    frame.render_stateful_widget(
        todo_list(app, list_area.width, palette),
        list_area,
        &mut app.list_state,
    );
    let typed_input = footer_input(app);
    match typed_input {
        Some((title, input)) => {
            frame.render_widget(input_box(title, input, footer, palette.attention), footer);
        }
        None => frame.render_widget(help_panel(hints, &app.status, palette.status), footer),
    }

    if let Some(popup) = &app.popup {
        let popup_area = render_popup(frame, popup, palette);
        frame.set_cursor_position(input_cursor(popup_area, &popup.input));
    } else if let Some((_, input)) = typed_input {
        frame.set_cursor_position(input_cursor(footer, input));
    }
}

/// The text box that replaces the help panel, with its title, while the user is typing.
fn footer_input(app: &App) -> Option<(&'static str, &Input)> {
    if app.searching {
        return Some(("검색 · Enter 유지 · Esc 지우기", app.search.input()));
    }
    (app.mode == Mode::Insert).then_some(("새 할 일 · Enter 추가 · Esc 명령모드", &app.input))
}

fn render_popup(frame: &mut Frame, popup: &Popup, palette: &Palette) -> Rect {
    let area = centered_rect(POPUP_WIDTH_PERCENT, popup.kind.height(), frame.area());
    frame.render_widget(Clear, area);
    frame.render_widget(
        input_box(popup.kind.label(), &popup.input, area, palette.attention),
        area,
    );
    area
}

fn title_bar(app: &App, palette: &Palette) -> Paragraph<'static> {
    let top_level_count = app.rows.top_level_count;
    let mut spans = vec![
        " To-Do ".fg(palette.accent).bold(),
        app.mode.badge(),
        Span::raw("  "),
    ];
    for (number, project) in (1..).zip(&app.projects) {
        let name = &project.name;
        spans.push(if project.id == app.active_project_id {
            format!(" {number} {name} ({top_level_count}개) ")
                .fg(palette.accent)
                .bold()
                .reversed()
        } else {
            format!(" {number} {name} ").dim()
        });
        spans.push(Span::raw(" "));
    }
    spans.push(Span::raw(" "));
    if app.tab_held {
        spans.push("⇥ ←→ 보내기  ".fg(palette.attention).bold());
    }
    Paragraph::new(Line::from(spans)).block(Block::bordered().border_type(BorderType::Rounded))
}

/// List title, followed by a marker for each filter that is hiding rows.
fn list_title(app: &App, palette: &Palette) -> Line<'static> {
    let mut spans = vec![Span::raw(" 목록 ")];
    let mut mark = |text: String| {
        spans.push(text.fg(palette.attention).bold());
        spans.push(Span::raw(" "));
    };
    if app.is_filtering() {
        let (query, matches) = (app.search.text(), app.rows.match_count);
        mark(format!("검색 \"{query}\" {matches}건"));
    }
    if app.hide_done {
        mark(format!("완료 {}개 숨김", app.rows.hidden_done_count));
    }
    Line::from(spans)
}

fn todo_list(app: &App, width: u16, palette: &Palette) -> List<'static> {
    const BORDERS_AND_HIGHLIGHT_SYMBOL_WIDTH: u16 = 4;
    let content_width = width.saturating_sub(BORDERS_AND_HIGHLIGHT_SYMBOL_WIDTH) as usize;
    let visible_ids: HashSet<TodoId> = app
        .rows
        .visible
        .iter()
        .map(|&index| app.todos[index].id)
        .collect();
    let items: Vec<ListItem> = app
        .rows
        .visible
        .iter()
        .map(|&index| todo_item(app, &app.todos[index], &visible_ids, content_width, palette))
        .collect();

    List::new(items)
        .block(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .title(list_title(app, palette)),
        )
        .highlight_style(Style::new().reversed().bold())
        .highlight_symbol("▶ ")
}

fn todo_item(
    app: &App,
    todo: &Todo,
    visible_ids: &HashSet<TodoId>,
    width: usize,
    palette: &Palette,
) -> ListItem<'static> {
    let depth = app.depth_of(todo.id);
    let progress = tree::child_progress(&app.todos, todo.id);
    let has_children = progress.total > 0;
    let visible_children =
        |id| tree::children(&app.todos, id).filter(|child| visible_ids.contains(&child.id));
    let mut prefix = Vec::new();

    if let Some(parent_id) = todo.parent_id {
        let is_last_sibling = visible_children(parent_id)
            .last()
            .is_some_and(|sibling| sibling.id == todo.id);
        let branch = if is_last_sibling { "└ " } else { "├ " };
        prefix.push(format!("{}{branch}", "    ".repeat(depth)).dim());
    }
    if has_children {
        let shows_children = visible_children(todo.id).next().is_some();
        let caret = if shows_children { "▾ " } else { "▸ " };
        prefix.push(caret.dim());
    } else if depth == 0 {
        prefix.push(Span::raw("  "));
    }

    prefix.push(checkbox(todo.done, palette));
    prefix.push(format!(" {} ", todo.created_at_string()).dim());
    prefix.push(Span::raw(" "));

    let suffix = has_children.then(|| progress_badge(progress, palette));
    ListItem::new(wrapped_lines(
        prefix,
        &todo.text,
        content_style(todo.done),
        suffix,
        width,
    ))
}

fn progress_badge(
    ChildProgress { done, total }: ChildProgress,
    palette: &Palette,
) -> Span<'static> {
    let badge = format!("  ({done}/{total})");
    if done == total {
        badge.fg(palette.done)
    } else {
        badge.dim()
    }
}

fn spans_width(spans: &[Span]) -> usize {
    spans.iter().map(|span| span.content.as_ref().width()).sum()
}

/// Wraps `text` after `prefix`, aligning continuation lines under the text.
/// `suffix` joins the last line when it fits and otherwise takes a line of its own.
fn wrapped_lines(
    prefix: Vec<Span<'static>>,
    text: &str,
    text_style: Style,
    suffix: Option<Span<'static>>,
    width: usize,
) -> Vec<Line<'static>> {
    let prefix_width = spans_width(&prefix);
    let text_width = width.saturating_sub(prefix_width).max(MIN_TEXT_WIDTH);
    let continuation_indent = || Span::raw(" ".repeat(prefix_width));

    let mut first_line_prefix = Some(prefix);
    let mut lines: Vec<Line> = tui_kit::text::wrap(text, text_width)
        .into_iter()
        .map(|chunk| {
            let mut spans = first_line_prefix
                .take()
                .unwrap_or_else(|| vec![continuation_indent()]);
            spans.push(Span::styled(chunk, text_style));
            Line::from(spans)
        })
        .collect();

    if let Some(suffix) = suffix {
        let suffix_width = suffix.content.as_ref().width();
        if let Some(last) = lines.last_mut()
            && spans_width(&last.spans) + suffix_width <= width
        {
            last.spans.push(suffix);
        } else {
            lines.push(Line::from(vec![continuation_indent(), suffix]));
        }
    }
    lines
}

fn checkbox(done: bool, palette: &Palette) -> Span<'static> {
    if done {
        "[x] ".fg(palette.done)
    } else {
        "[ ] ".dim()
    }
}

fn content_style(done: bool) -> Style {
    if done {
        Style::new().dim().crossed_out()
    } else {
        Style::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_text(line: &Line) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    fn screen(app: &mut App) -> String {
        use ratatui::{Terminal, backend::TestBackend};

        let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        buffer
            .content()
            .chunks(usize::from(buffer.area.width))
            .map(row_text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Text of one screen row, without the filler cell that follows each wide glyph.
    fn row_text(row: &[ratatui::buffer::Cell]) -> String {
        let mut text = String::new();
        let mut cells = row.iter();
        while let Some(cell) = cells.next() {
            text.push_str(cell.symbol());
            if cell.symbol().width() > 1 {
                cells.next();
            }
        }
        text
    }

    fn app_with_done_child() -> App {
        use crate::action::Action;
        use crate::db::Store;

        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let project_id = store.list_projects().unwrap()[0].id;
        let parent = store.add_todo("parent", None, project_id).unwrap();
        store.add_todo("open", Some(parent), project_id).unwrap();
        let done = store.add_todo("closed", Some(parent), project_id).unwrap();
        store.set_done_many(&[(done, true)]).unwrap();
        store.add_todo("other", None, project_id).unwrap();
        let mut app = App::new(store).unwrap();
        app.apply(Action::EnterNormal).unwrap();
        app
    }

    #[test]
    fn list_title_shows_no_marker_without_filters() {
        let mut app = app_with_done_child();
        let screen = screen(&mut app);
        assert!(screen.contains("╭ 목록 ─"), "{screen}");
        assert!(screen.contains("(2개)"));
        assert!(screen.contains("├ [ ]"));
        assert!(screen.contains("└ [x]"));
    }

    #[test]
    fn hidden_done_todos_are_announced_and_leave_a_consistent_tree() {
        use crate::action::Action;

        let mut app = app_with_done_child();
        app.apply(Action::ToggleHideDone).unwrap();
        let screen = screen(&mut app);
        assert!(screen.contains("완료 1개 숨김"), "{screen}");
        assert!(!screen.contains("closed"));
        assert!(screen.contains("└ [ ]"));
        assert!(screen.contains("(1/2)"));
        assert!(screen.contains("(2개)"));
    }

    #[test]
    fn search_shows_its_input_box_and_then_a_marker_on_the_list() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let mut app = app_with_done_child();
        let press = |app: &mut App, code| {
            app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
                .unwrap();
        };
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('o'));
        press(&mut app, KeyCode::Char('p'));
        let typing = screen(&mut app);
        assert!(
            typing.contains("검색 · Enter 유지 · Esc 지우기"),
            "{typing}"
        );
        assert!(typing.contains("검색 \"op\" 1건"));
        assert!(!typing.contains("other"));

        press(&mut app, KeyCode::Enter);
        let kept = screen(&mut app);
        assert!(kept.contains("검색 \"op\" 1건"), "{kept}");
        assert!(kept.contains("parent"));
        assert!(!kept.contains("closed"));
        assert!(kept.contains("Ctrl+r 다시 실행"));
    }

    #[test]
    fn light_theme_recolors_the_accent_and_input_border() {
        use crate::action::Action;
        use crate::theme::palette;
        use tui_kit::appearance::Appearance;

        let light = palette(Appearance::Light);
        let hints = key_hint_lines(KEY_HINTS, 200, light.accent);
        let key_colors: Vec<_> = hints
            .iter()
            .flat_map(|line| &line.spans)
            .filter_map(|span| span.style.fg)
            .collect();
        assert!(!key_colors.is_empty());
        assert!(key_colors.iter().all(|&color| color == light.accent));

        let mut app = app_with_done_child();
        app.apply(Action::ToggleAppearance).unwrap();
        app.apply(Action::EnterInsert).unwrap();
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 12)).unwrap();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 9)].fg, light.attention);
        assert_eq!(buffer[(1, 1)].fg, light.accent);
        assert!(
            buffer
                .content()
                .iter()
                .all(|cell| cell.fg != ratatui::style::Color::Yellow)
        );
    }

    #[test]
    fn wrapped_lines_indent_continuation_and_carry_suffix() {
        let prefix = vec![Span::raw("  "), Span::raw("[ ] ")];
        let lines = wrapped_lines(
            prefix,
            "aaaa bbbb cccc",
            Style::default(),
            Some(Span::raw("  (1/2)")),
            12,
        );
        let texts: Vec<String> = lines.iter().map(line_text).collect();
        assert!(texts.len() > 1);
        assert_eq!(texts[0], "  [ ] aaaa");
        assert!(texts[1].starts_with("      bbbb"));
        assert!(texts.last().unwrap().contains("(1/2)"));
    }
}
