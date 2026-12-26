use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph},
};
use unicode_width::UnicodeWidthStr;

const HINT_SEPARATOR: &str = "   ";

/// A key and what it does, rendered as `key description` in the help panel.
pub type KeyHint = (&'static str, &'static str);

pub fn centered_rect(percent_x: u16, height: u16, area: Rect) -> Rect {
    let [horizontal] = Layout::horizontal([Constraint::Percentage(percent_x)])
        .flex(Flex::Center)
        .areas(area);
    let [vertical] = Layout::vertical([Constraint::Length(height.min(area.height))])
        .flex(Flex::Center)
        .areas(horizontal);
    vertical
}

/// Renders `message` instead of the app when the terminal is smaller than `min`.
pub fn render_if_too_small(
    frame: &mut Frame,
    (min_width, min_height): (u16, u16),
    message: &str,
) -> bool {
    let area = frame.area();
    if area.width >= min_width && area.height >= min_height {
        return false;
    }
    frame.render_widget(Paragraph::new(message.to_owned()).dim(), area);
    true
}

/// Lays out key hints so that every group starts on a new line and no hint is split.
/// Keys are drawn in `key_color`.
pub fn key_hint_lines(groups: &[&[KeyHint]], width: u16, key_color: Color) -> Vec<Line<'static>> {
    let width = usize::from(width);
    let mut lines = Vec::new();
    for group in groups {
        push_group_lines(&mut lines, group, width, key_color);
    }
    if lines.is_empty() {
        lines.push(Line::default());
    }
    lines
}

/// Appends one group's hints, starting a new line whenever the next hint would overflow `width`.
fn push_group_lines(
    lines: &mut Vec<Line<'static>>,
    group: &[KeyHint],
    width: usize,
    key_color: Color,
) {
    let separator_width = HINT_SEPARATOR.width();
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut line_width = 0;
    for &(key, description) in group {
        let hint_width = key.width() + 1 + description.width();
        if !spans.is_empty() {
            if line_width + separator_width + hint_width > width {
                lines.push(Line::from(std::mem::take(&mut spans)));
                line_width = 0;
            } else {
                spans.push(Span::raw(HINT_SEPARATOR));
                line_width += separator_width;
            }
        }
        spans.push(key.fg(key_color).bold());
        spans.push(format!(" {description}").dim());
        line_width += hint_width;
    }
    if !spans.is_empty() {
        lines.push(Line::from(spans));
    }
}

/// Displays wrapped key hints followed by the current status.
pub fn help_panel(
    mut hints: Vec<Line<'static>>,
    status: &str,
    status_color: Color,
) -> Paragraph<'static> {
    hints.push(Line::from(status.to_owned().fg(status_color)));
    Paragraph::new(hints).block(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .title(" 안내 "),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUPS: &[&[KeyHint]] = &[
        &[("i", "입력"), ("e", "편집"), ("Shift+←→", "날짜 이동")],
        &[("q", "종료")],
    ];

    fn text(line: &Line) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    #[test]
    fn groups_start_new_lines_and_hints_are_never_split() {
        let wide = key_hint_lines(GROUPS, 200, Color::Cyan);
        assert_eq!(wide.len(), GROUPS.len());
        assert_eq!(text(&wide[0]), "i 입력   e 편집   Shift+←→ 날짜 이동");

        let narrow = key_hint_lines(GROUPS, 10, Color::Cyan);
        for (key, description) in GROUPS.iter().flat_map(|group| group.iter()) {
            let hint = format!("{key} {description}");
            assert!(
                narrow.iter().any(|line| text(line).contains(&hint)),
                "{hint}"
            );
        }
    }

    #[test]
    fn centered_rect_never_exceeds_the_area() {
        let area = Rect::new(0, 0, 40, 5);
        let centered = centered_rect(50, 8, area);
        assert_eq!((centered.width, centered.height), (20, 5));
    }
}
