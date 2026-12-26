use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    widgets::Paragraph,
};

use super::panel;
use crate::{
    app::{App, Focus},
    appearance::Palette,
    diff_view::{Cell, Row, SPLIT_GUTTER, UNIFIED_GUTTER, ViewMode},
    git::{LineKind, Whitespace},
};

pub(super) fn draw_diff_pane(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    empty_message: Option<&str>,
) {
    app.layout_diff(area.width, area.height);
    if empty_message.is_none() && !app.display.rows.is_empty() {
        return render_diff(frame, app, area);
    }
    let message = empty_message.unwrap_or(match app.whitespace {
        Whitespace::Ignored => "공백을 무시하면 변경 사항이 없습니다. W를 누르면 모두 표시합니다.",
        Whitespace::Compared => "diff 내용이 없습니다. r을 누르면 다시 읽습니다.",
    });
    let block = panel(" Diff ", app.focus == Focus::Diff);
    frame.render_widget(Paragraph::new(message).block(block), area);
}

fn render_diff(frame: &mut Frame, app: &App, area: Rect) {
    let title = |view: &str| format!(" {view} | {} ", app.display.language);
    match app.display.mode {
        ViewMode::Split => {
            let [before, after] =
                Layout::horizontal([Constraint::Length(area.width / 2), Constraint::Min(0)])
                    .areas(area);
            render_code_panel(
                frame,
                app,
                before,
                |row| row.left.as_ref(),
                SPLIT_GUTTER,
                &title("변경 전"),
            );
            render_code_panel(
                frame,
                app,
                after,
                |row| row.right.as_ref(),
                SPLIT_GUTTER,
                &title("변경 후"),
            );
        }
        ViewMode::Unified => render_code_panel(
            frame,
            app,
            area,
            |row| row.left.as_ref(),
            UNIFIED_GUTTER,
            &title("통합"),
        ),
    }
}

fn render_code_panel(
    frame: &mut Frame,
    app: &App,
    area: Rect,
    column: fn(&Row) -> Option<&Cell>,
    gutter: u16,
    title: &str,
) {
    let block = panel(title, app.focus == Focus::Diff);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let palette = Palette::of(app.display.appearance);
    let visible_rows = app
        .display
        .rows
        .iter()
        .skip(app.scroll)
        .take(usize::from(inner.height));
    for (offset, row) in visible_rows.enumerate() {
        if let Some(cell) = column(row) {
            let area = Rect::new(inner.x, inner.y + offset as u16, inner.width, 1);
            render_cell(frame, cell, area, gutter, app.horizontal_scroll, palette);
        }
    }
}

fn render_cell(
    frame: &mut Frame,
    cell: &Cell,
    area: Rect,
    gutter: u16,
    horizontal_scroll: u16,
    palette: &Palette,
) {
    let [numbers, code] = Layout::horizontal([
        Constraint::Length(gutter.min(area.width)),
        Constraint::Min(0),
    ])
    .areas(area);
    let style = match cell.kind {
        LineKind::Added => Style::new().bg(palette.added),
        LineKind::Removed => Style::new().bg(palette.removed),
        LineKind::Hunk => Style::new().cyan(),
        LineKind::Header => Style::new().dark_gray(),
        LineKind::Context => Style::default(),
    };
    let number_style = match cell.kind {
        LineKind::Added => style.green(),
        LineKind::Removed => style.red(),
        _ => style.dark_gray(),
    };
    frame.render_widget(
        Paragraph::new(cell.gutter.as_str()).style(number_style),
        numbers,
    );
    frame.render_widget(
        Paragraph::new(cell.code.clone())
            .style(style)
            .scroll((0, horizontal_scroll)),
        code,
    );
}
