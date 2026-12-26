use ratatui::{
    Frame,
    layout::Rect,
    style::{Style, Stylize},
    text::{Line, Span},
    widgets::{ListItem, Paragraph},
};
use unicode_width::UnicodeWidthStr;

use super::{panel, selectable_list, wrap_name};
use crate::{
    app::App,
    appearance::Palette,
    file_tree::{Entry, EntryKind},
    git::{Change, ChangeStatus, LineCount, escape_controls},
};

const INDENT_STEP: usize = 2;
const MIN_WIDTH_AFTER_INDENT: u16 = 8;
const MIN_NAME_WIDTH_WITH_COUNT: usize = 12;
const REVIEWED_MARKER: char = '✓';

pub(super) fn draw_file_list(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    empty_message: Option<&str>,
) {
    let title = if app.query.is_empty() {
        " 파일 (Tab 코드) ".into()
    } else {
        format!(" 파일 /{} ", escape_controls(&app.query))
    };
    let (additions, deletions) = app.snapshot.line_totals();
    let summary = change_summary(
        app.snapshot.changes.len(),
        additions,
        deletions,
        usize::from(area.width.saturating_sub(2)),
    );
    let block = panel(&title, true).title_bottom(summary);
    if let Some(message) = empty_message {
        frame.render_widget(Paragraph::new(message).block(block), area);
        return;
    }
    let item_width = area.width.saturating_sub(4);
    let items = app
        .tree
        .entries
        .iter()
        .map(|entry| {
            let review = match entry.change() {
                Some(index) if app.is_reviewed(index) => Review::Done,
                _ => Review::Pending,
            };
            tree_item(
                entry,
                &app.snapshot.changes,
                &app.snapshot.line_counts,
                review,
                item_width,
            )
        })
        .collect();
    let list = selectable_list(items, Palette::of(app.display.appearance).selection).block(block);
    frame.render_stateful_widget(list, area, &mut app.tree.state);
}

/// 테두리 폭에 들어가는 가장 긴 표현을 고른다. 줄 수가 잘리지 않도록 설명부터 줄인다.
fn change_summary(files: usize, additions: u64, deletions: u64, width: usize) -> Line<'static> {
    let labels = [
        format!(" 변경 파일 {files}개  "),
        format!(" {files}개 "),
        " ".to_owned(),
    ];
    let counts = added_and_deleted(additions, deletions);
    let counts_width = spans_width(&counts);
    let [.., shortest] = &labels;
    let label = labels
        .iter()
        .find(|label| label.width() + counts_width < width)
        .unwrap_or(shortest);
    let mut spans = vec![Span::raw(label.clone())];
    spans.extend(counts);
    spans.push(Span::raw(" "));
    Line::from(spans)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Review {
    Pending,
    Done,
}

/// 리뷰한 파일은 상태 문자 자리에 체크를 두고 이름을 흐리게 한다.
fn tree_item(
    entry: &Entry,
    changes: &[Change],
    line_counts: &[LineCount],
    review: Review,
    width: u16,
) -> ListItem<'static> {
    let name_style = match review {
        Review::Pending => Style::new(),
        Review::Done => Style::new().dim(),
    };
    let (marker, style, count) = match entry.kind {
        EntryKind::File(index) if review == Review::Done => {
            let count = line_counts.get(index.0).map(line_count_spans);
            (REVIEWED_MARKER, Style::new().green(), count)
        }
        EntryKind::File(index) => {
            let status = changes[index.0].status;
            let count = line_counts.get(index.0).map(line_count_spans);
            (status.marker(), status_style(status), count)
        }
        EntryKind::Directory { collapsed } => {
            (if collapsed { '▸' } else { '▾' }, Style::new().cyan(), None)
        }
    };
    let max_indent = usize::from(width.saturating_sub(MIN_WIDTH_AFTER_INDENT));
    let indent = " ".repeat((entry.depth * INDENT_STEP).min(max_indent));
    let prefix = format!("{indent}{marker} ");
    let continuation = " ".repeat(prefix.width());
    let available = usize::from(width).saturating_sub(prefix.width()).max(1);
    // 줄 수는 첫 줄 오른쪽 끝에 붙이고, 이름은 그 앞에서 줄바꿈한다.
    let mut count =
        count.filter(|spans| available >= spans_width(spans) + 1 + MIN_NAME_WIDTH_WITH_COUNT);
    let name_width = count
        .as_ref()
        .map_or(available, |spans| available - spans_width(spans) - 1);
    let lines: Vec<_> = wrap_name(&entry.label, name_width)
        .into_iter()
        .enumerate()
        .map(|(index, part)| {
            let lead = if index == 0 { &prefix } else { &continuation };
            let padding = available - part.width();
            let mut spans = vec![
                Span::styled(lead.clone(), style),
                Span::styled(part, name_style),
            ];
            if let Some(count) = count.take() {
                spans.push(Span::raw(" ".repeat(padding - spans_width(&count))));
                spans.extend(count);
            }
            Line::from(spans)
        })
        .collect();
    ListItem::new(lines)
}

fn status_style(status: ChangeStatus) -> Style {
    match status {
        ChangeStatus::Added => Style::new().green(),
        ChangeStatus::Deleted => Style::new().red(),
        ChangeStatus::Renamed => Style::new().cyan(),
        _ => Style::new().yellow(),
    }
}

fn line_count_spans(count: &LineCount) -> Vec<Span<'static>> {
    match *count {
        LineCount::Lines {
            additions,
            deletions,
        } => added_and_deleted(additions, deletions).into(),
        LineCount::Binary => vec!["bin".dim()],
    }
}

fn added_and_deleted(additions: u64, deletions: u64) -> [Span<'static>; 3] {
    [
        format!("+{additions}").green(),
        Span::raw(" "),
        format!("-{deletions}").red(),
    ]
}

fn spans_width(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::ChangeIndex;
    use ratatui::{
        Terminal,
        backend::TestBackend,
        widgets::{Block, List, ListState},
    };

    #[test]
    fn long_filenames_and_cjk_names_remain_complete_in_the_file_list() {
        let name = "RequestHandlerServiceV2Logic.kt";
        let change = Change {
            status: ChangeStatus::Modified,
            path: format!("project/application/src/main/kotlin/server/handler/{name}").into(),
            old_path: None,
        };
        let entry = Entry {
            path: change.path.clone(),
            label: name.into(),
            depth: 0,
            kind: EntryKind::File(ChangeIndex(0)),
        };
        let mut terminal = Terminal::new(TestBackend::new(34, 10)).unwrap();
        let mut state = ListState::default().with_selected(Some(0));
        terminal
            .draw(|frame| {
                frame.render_stateful_widget(
                    List::new([tree_item(
                        &entry,
                        std::slice::from_ref(&change),
                        &[],
                        Review::Pending,
                        30,
                    )])
                    .block(Block::bordered())
                    .highlight_symbol("> "),
                    frame.area(),
                    &mut state,
                )
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let first: String = (5..33).map(|x| buffer[(x, 1)].symbol()).collect();
        let second: String = (5..33).map(|x| buffer[(x, 2)].symbol()).collect();
        assert_eq!(format!("{}{}", first.trim_end(), second.trim_end()), name);
        let counted = tree_item(
            &entry,
            std::slice::from_ref(&change),
            &[LineCount::Lines {
                additions: 12,
                deletions: 3,
            }],
            Review::Pending,
            30,
        );
        let mut terminal = Terminal::new(TestBackend::new(34, 10)).unwrap();
        terminal
            .draw(|frame| frame.render_widget(List::new([counted]), frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let rows: Vec<String> = (0..2)
            .map(|y| (0..30).map(|x| buffer[(x, y)].symbol()).collect())
            .collect();
        assert_eq!(rows[0], "M RequestHandlerService +12 -3");
        assert_eq!(rows[1].trim(), "V2Logic.kt");
        let reviewed = tree_item(
            &entry,
            std::slice::from_ref(&change),
            &[LineCount::Lines {
                additions: 12,
                deletions: 3,
            }],
            Review::Done,
            30,
        );
        let mut terminal = Terminal::new(TestBackend::new(34, 10)).unwrap();
        terminal
            .draw(|frame| frame.render_widget(List::new([reviewed]), frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let row: String = (0..30).map(|x| buffer[(x, 0)].symbol()).collect();
        assert_eq!(row, "✓ RequestHandlerService +12 -3");
        let summary = |width| change_summary(1167, 23745, 217, width).to_string();
        assert_eq!(summary(40), " 변경 파일 1167개  +23745 -217 ");
        assert_eq!(summary(26), " 1167개 +23745 -217 ");
        assert_eq!(summary(14), " +23745 -217 ");
        let name = "한글漢字あアcafe\u{301}.kt";
        let lines = wrap_name(name, 7);
        assert_eq!(lines.concat(), name);
        assert!(lines.iter().all(|line| line.width() <= 7));
        assert!(lines.iter().any(|line| line.contains("e\u{301}")));
    }
}
