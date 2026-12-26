mod prepare;

use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};

use ratatui::{style::Style, text::Line};

use self::prepare::{PreparedLine, Side, hunk_indents, prepare_line};
use crate::{
    appearance::{self, Appearance, Palette},
    git::{Change, DiffLine, LineKind, Sources},
    matching::{align_lines, changed_words},
    syntax::{HighlightedSource, SyntaxEngine},
    wrap::{Code, IndentGuides},
};

pub const SPLIT_GUTTER: u16 = 8;
pub const UNIFIED_GUTTER: u16 = 14;
const PANEL_BORDERS: u16 = 2;
const SPLIT_CONTINUATION: &str = "      > ";
const UNIFIED_CONTINUATION: &str = "            > ";
const ALIGNMENT_BUDGET: Duration = Duration::from_millis(200);
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Split,
    Unified,
}

impl ViewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Split => "나란히",
            Self::Unified => "통합",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::Split => Self::Unified,
            Self::Unified => Self::Split,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Indentation {
    #[default]
    Compact,
    Full,
}

impl Indentation {
    pub fn toggled(self) -> Self {
        match self {
            Self::Compact => Self::Full,
            Self::Full => Self::Compact,
        }
    }
}

pub struct Cell {
    pub gutter: String,
    pub code: Line<'static>,
    pub kind: LineKind,
}

pub struct Row {
    pub left: Option<Cell>,
    pub right: Option<Cell>,
    pub line: usize,
    pub right_line: Option<usize>,
    pub starts_hunk: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutKey {
    width: u16,
    mode: ViewMode,
    indentation: Indentation,
    guides: IndentGuides,
}

pub struct DiffDisplay {
    pub mode: ViewMode,
    pub indentation: Indentation,
    pub guides: IndentGuides,
    pub appearance: Appearance,
    pub rows: Vec<Row>,
    pub language: String,
    lines: Vec<PreparedLine>,
    pairs: Vec<(Option<usize>, Option<usize>)>,
    hunk_indents: Vec<usize>,
    laid_out_for: Option<LayoutKey>,
}

impl Default for DiffDisplay {
    fn default() -> Self {
        Self {
            mode: ViewMode::default(),
            indentation: Indentation::default(),
            guides: IndentGuides::default(),
            appearance: appearance::DEFAULT,
            rows: Vec::new(),
            language: String::new(),
            lines: Vec::new(),
            pairs: Vec::new(),
            hunk_indents: Vec::new(),
            laid_out_for: None,
        }
    }
}

impl DiffDisplay {
    pub fn clear(&mut self) {
        self.rows.clear();
        self.lines.clear();
        self.pairs.clear();
        self.hunk_indents.clear();
        self.language.clear();
        self.laid_out_for = None;
    }

    pub fn load(
        &mut self,
        patch: &[DiffLine],
        change: &Change,
        sources: &Sources,
    ) -> Option<String> {
        self.clear();
        let engine = SyntaxEngine::shared();
        let appearance = self.appearance;
        self.language = engine.language(&change.path);
        let mut warning = None;
        let mut highlight =
            |path: &Path, source: Option<&str>, numbers: BTreeSet<usize>| match source
                .map(|source| engine.highlight(path, source, &numbers, appearance))
                .transpose()
            {
                Ok(highlighted) => highlighted.unwrap_or_default(),
                Err(error) => {
                    warning = Some(format!(
                        "구문 강조를 쓸 수 없어 일반 텍스트로 표시합니다: {error}"
                    ));
                    HighlightedSource::default()
                }
            };
        let before = highlight(
            change.old_path.as_deref().unwrap_or(&change.path),
            sources.old.as_deref(),
            patch.iter().filter_map(|line| line.old).collect(),
        );
        let after = highlight(
            &change.path,
            sources.new.as_deref(),
            patch.iter().filter_map(|line| line.new).collect(),
        );
        self.lines = patch
            .iter()
            .enumerate()
            .map(|(index, line)| prepare_line(line, &patch[index + 1..], change, [&before, &after]))
            .collect();
        self.hunk_indents = hunk_indents(&self.lines);
        self.pair_lines();
        warning
    }

    pub fn line_at_row(&self, row: usize) -> usize {
        self.rows.get(row).map_or(0, |row| row.line)
    }

    pub fn row_of_line(&self, line: usize) -> usize {
        self.rows
            .iter()
            .position(|row| row.line == line || row.right_line == Some(line))
            .or_else(|| self.rows.iter().position(|row| row.line > line))
            .unwrap_or(0)
    }

    pub fn layout(&mut self, width: u16) -> bool {
        let key = LayoutKey {
            width,
            mode: self.mode,
            indentation: self.indentation,
            guides: self.guides,
        };
        if self.laid_out_for == Some(key) {
            return false;
        }
        self.laid_out_for = Some(key);
        self.rows = match self.mode {
            ViewMode::Split => self.split_rows(width),
            ViewMode::Unified => self.unified_rows(width),
        };
        true
    }

    fn unified_rows(&self, width: u16) -> Vec<Row> {
        let width = code_width(width, UNIFIED_GUTTER);
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, line)| !line.is_file_header())
            .flat_map(|(index, line)| {
                let old = number_label(line.old);
                let new = number_label(line.new);
                self.wrapped_code(index, line.displayed_side(), width)
                    .into_iter()
                    .enumerate()
                    .map(move |(part, code)| {
                        let gutter = if part == 0 {
                            format!("{old:>5} {new:>5} {} ", marker(line.kind))
                        } else {
                            UNIFIED_CONTINUATION.into()
                        };
                        Row {
                            left: Some(Cell {
                                gutter,
                                code,
                                kind: line.kind,
                            }),
                            right: None,
                            line: index,
                            right_line: None,
                            starts_hunk: line.kind == LineKind::Hunk && part == 0,
                        }
                    })
            })
            .collect()
    }

    fn split_rows(&self, width: u16) -> Vec<Row> {
        let left_width = code_width(width / 2, SPLIT_GUTTER);
        let right_width = code_width(width - width / 2, SPLIT_GUTTER);
        let mut rows = Vec::new();
        for &(left, right) in &self.pairs {
            let left_cells = left
                .map(|index| self.side_cells(index, Side::Before, left_width))
                .unwrap_or_default();
            let right_cells = right
                .map(|index| self.side_cells(index, Side::After, right_width))
                .unwrap_or_default();
            let height = left_cells.len().max(right_cells.len());
            let mut left_cells = left_cells.into_iter();
            let mut right_cells = right_cells.into_iter();
            let line = left.or(right).unwrap_or(0);
            for part in 0..height {
                rows.push(Row {
                    left: left_cells.next(),
                    right: right_cells.next(),
                    line,
                    right_line: right,
                    starts_hunk: self.lines[line].kind == LineKind::Hunk && part == 0,
                });
            }
        }
        rows
    }

    fn side_cells(&self, index: usize, side: Side, width: usize) -> Vec<Cell> {
        let line = &self.lines[index];
        let number = number_label(side.pick(line.old, line.new));
        self.wrapped_code(index, side, width)
            .into_iter()
            .enumerate()
            .map(|(part, code)| Cell {
                gutter: if part == 0 {
                    format!("{number:>5} {} ", marker(line.kind))
                } else {
                    SPLIT_CONTINUATION.into()
                },
                code,
                kind: line.kind,
            })
            .collect()
    }

    fn wrapped_code(&self, index: usize, side: Side, width: usize) -> Vec<Line<'static>> {
        let line = &self.lines[index];
        let code = line.code(side);
        let trim = match self.indentation {
            Indentation::Full => 0,
            Indentation::Compact => self.hunk_indents[index],
        };
        if line.kind == LineKind::Hunk && trim > 0 {
            Code::plain(format!("{}  [indent -{trim}]", code.text)).wrap(width)
        } else if line.kind.is_code() {
            code.wrap_indented(width, trim, self.guides)
        } else {
            code.wrap(width)
        }
    }

    fn pair_lines(&mut self) {
        let deadline = Instant::now() + ALIGNMENT_BUDGET;
        let mut index = 0;
        while let Some(line) = self.lines.get(index) {
            if line.is_file_header() {
                index += 1;
            } else if line.kind.is_change() {
                index = self.pair_change_block(index, deadline);
            } else {
                self.pairs.push((Some(index), Some(index)));
                index += 1;
            }
        }
    }

    fn pair_change_block(&mut self, start: usize, deadline: Instant) -> usize {
        let block = ChangeBlock::starting_at(&self.lines, start);
        let old: Vec<_> = block
            .removed
            .iter()
            .map(|&index| self.lines[index].before.text.as_str())
            .collect();
        let new: Vec<_> = block
            .added
            .iter()
            .map(|&index| self.lines[index].after.text.as_str())
            .collect();
        for (left, right) in align_lines(&old, &new, deadline) {
            let left = left.map(|position| block.removed[position]);
            let right = right.map(|position| block.added[position]);
            if let (Some(left), Some(right)) = (left, right) {
                self.emphasize_changed_words(left, right, deadline);
            }
            self.pairs.push((left, right));
        }
        for position in 0..block.old_notes.len().max(block.new_notes.len()) {
            self.pairs.push((
                block.old_notes.get(position).copied(),
                block.new_notes.get(position).copied(),
            ));
        }
        block.end
    }

    fn emphasize_changed_words(&mut self, removed: usize, added: usize, deadline: Instant) {
        let (old, new) = changed_words(
            &self.lines[removed].before.text,
            &self.lines[added].after.text,
            deadline,
        );
        let palette = Palette::of(self.appearance);
        self.lines[removed]
            .before
            .emphasize(&old, Style::new().bg(palette.removed_word).bold());
        self.lines[added]
            .after
            .emphasize(&new, Style::new().bg(palette.added_word).bold());
    }
}

/// 연속한 삭제/추가 줄과, 그 사이에 끼는 "No newline" 안내 줄의 인덱스.
#[derive(Default)]
struct ChangeBlock {
    removed: Vec<usize>,
    added: Vec<usize>,
    old_notes: Vec<usize>,
    new_notes: Vec<usize>,
    end: usize,
}

impl ChangeBlock {
    fn starting_at(lines: &[PreparedLine], start: usize) -> Self {
        let mut block = Self {
            end: start,
            ..Self::default()
        };
        let mut previous = LineKind::Context;
        while let Some(line) = lines.get(block.end)
            && (line.kind.is_change() || line.is_missing_newline_note())
        {
            match line.kind {
                LineKind::Removed => {
                    block.removed.push(block.end);
                    previous = LineKind::Removed;
                }
                LineKind::Added => {
                    block.added.push(block.end);
                    previous = LineKind::Added;
                }
                _ if previous == LineKind::Removed => block.old_notes.push(block.end),
                _ => block.new_notes.push(block.end),
            }
            block.end += 1;
        }
        block
    }
}

fn code_width(pane_width: u16, gutter: u16) -> usize {
    usize::from(pane_width.saturating_sub(PANEL_BORDERS + gutter)).max(1)
}

fn number_label(number: Option<usize>) -> String {
    number.map(|number| number.to_string()).unwrap_or_default()
}

fn marker(kind: LineKind) -> char {
    match kind {
        LineKind::Added => '+',
        LineKind::Removed => '-',
        _ => ' ',
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{ChangeStatus, parse_patch};

    fn modified(path: &str) -> Change {
        Change {
            path: path.into(),
            status: ChangeStatus::Modified,
            old_path: None,
        }
    }

    fn display_for(patch: &str) -> DiffDisplay {
        let mut display = DiffDisplay::default();
        display.load(
            &parse_patch(patch),
            &modified("main.rs"),
            &Sources::default(),
        );
        display
    }

    #[test]
    fn hunk_headers_keep_git_context_and_show_each_sides_function() {
        let patch = parse_patch(
            "@@ -1,4 +1,4 @@ class Client\n class Client {\n-    fun before() {\n+    fun after() {\n     }\n }\n",
        );
        let change = modified("client.kt");
        let sources = Sources {
            old: Some("class Client {\n    fun before() {\n    }\n}\n".into()),
            new: Some("class Client {\n    fun after() {\n    }\n}\n".into()),
        };
        let mut display = DiffDisplay::default();
        assert_eq!(display.load(&patch, &change, &sources), None);
        assert_eq!(
            display.lines[0].before.text,
            "@@ -1,4 +1,4 @@ class Client / fun before() {"
        );
        assert_eq!(
            display.lines[0].after.text,
            "@@ -1,4 +1,4 @@ class Client / fun after() {"
        );
        for mode in [ViewMode::Split, ViewMode::Unified] {
            display.mode = mode;
            display.layout(250);
            assert!(display.rows[0].starts_hunk);
            assert!(
                display.rows[0]
                    .left
                    .as_ref()
                    .unwrap()
                    .code
                    .to_string()
                    .contains("fun before()")
            );
        }

        let stale = Sources {
            old: sources.old.map(|source| source.replace("before", "stale")),
            new: sources.new.map(|source| source.replace("after", "stale")),
        };
        assert_eq!(display.load(&patch, &change, &stale), None);
        assert_eq!(display.lines[0].before.text, patch[0].text);
        assert_eq!(display.lines[0].after.text, patch[0].text);
    }

    #[test]
    fn pairs_replacements_and_pads_unbalanced_changes_and_wraps() {
        let mut display = display_for(
            "@@ -1,3 +1,2 @@\n-old call with many arguments and more words\n-extra\n+new call with arguments\n same\n",
        );
        assert_eq!(display.mode, ViewMode::Split);
        display.layout(60);
        let first = display.rows.iter().find(|row| row.line == 1).unwrap();
        assert!(first.left.as_ref().unwrap().gutter.contains('1'));
        assert!(first.right.as_ref().unwrap().gutter.contains('1'));
        assert!(
            display
                .rows
                .iter()
                .any(|row| row.line == 1 && row.right.is_none())
        );
        assert!(
            display
                .rows
                .iter()
                .any(|row| row.line == 2 && row.right.is_none())
        );
        let context = display.rows.last().unwrap();
        assert!(context.left.as_ref().unwrap().gutter.contains('3'));
        assert!(context.right.as_ref().unwrap().gutter.contains('2'));
    }

    #[test]
    fn unified_view_keeps_git_order_and_change_anchors() {
        let mut display = display_for("@@ -1,2 +1,2 @@\n-old\n+new\n same\n");
        display.mode = ViewMode::Unified;
        display.layout(90);
        assert_eq!(display.rows.len(), 4);
        assert_eq!(
            display.rows[1].left.as_ref().unwrap().kind,
            LineKind::Removed
        );
        assert_eq!(display.rows[2].left.as_ref().unwrap().kind, LineKind::Added);
        let line = display.line_at_row(2);
        display.mode = ViewMode::Split;
        display.layout(90);
        let row = &display.rows[display.row_of_line(line)];
        assert!(row.left.is_some() && row.right.is_some());
        assert_eq!(display.rows.iter().filter(|row| row.starts_hunk).count(), 1);
    }

    #[test]
    fn missing_final_newline_does_not_break_replacement_pairing() {
        let mut display = display_for(
            "@@ -1 +1 @@\n-old\n\\ No newline at end of file\n+new\n\\ No newline at end of file\n",
        );
        display.layout(120);
        let row = &display.rows[1];
        assert_eq!(row.left.as_ref().unwrap().kind, LineKind::Removed);
        assert_eq!(row.right.as_ref().unwrap().kind, LineKind::Added);
        assert!(display.rows[2].left.is_some());
        assert!(display.rows[2].right.is_some());
    }

    #[test]
    fn hides_file_headers_in_both_views_without_hiding_code_or_changing_anchors() {
        let mut display = display_for(
            "diff --git a/main.rs b/main.rs\nindex abc123..def456 100644\n--- a/main.rs\n+++ b/main.rs\n@@ -1,2 +1,2 @@\n--- code\n+++ code\n index is code here\n",
        );
        for mode in [ViewMode::Split, ViewMode::Unified] {
            display.mode = mode;
            display.layout(120);
            assert_eq!(display.rows[0].line, 4);
            assert!(display.rows[0].starts_hunk);
            let text = display
                .rows
                .iter()
                .flat_map(|row| [&row.left, &row.right])
                .flatten()
                .map(|cell| cell.code.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            for header in [
                "diff --git",
                "index abc123",
                "--- a/main.rs",
                "+++ b/main.rs",
            ] {
                assert!(!text.contains(header), "{text}");
            }
            for code in ["-- code", "++ code", "index is code here"] {
                assert!(text.contains(code), "{text}");
            }
            assert_eq!(display.rows[display.row_of_line(5)].line, 5);
            let added_row = &display.rows[display.row_of_line(6)];
            assert!(added_row.line == 6 || added_row.right_line == Some(6));
        }
    }

    #[test]
    fn binary_and_mode_only_changes_keep_their_summary() {
        for summary in [
            "Binary files a/data.bin and b/data.bin differ\n",
            "old mode 100644\nnew mode 100755\n",
        ] {
            let mut display = display_for(&format!("diff --git a/main.rs b/main.rs\n{summary}"));
            for mode in [ViewMode::Split, ViewMode::Unified] {
                display.mode = mode;
                display.layout(120);
                assert!(!display.rows.is_empty());
                assert!(display.rows.iter().all(|row| row.line > 0));
            }
        }
    }
}
