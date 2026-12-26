use std::iter;

use crate::{
    git::{Change, DiffLine, LineKind},
    syntax::HighlightedSource,
    wrap::Code,
};

const FILE_HEADER_PREFIXES: [&str; 8] = [
    "diff --git ",
    "index ",
    "--- ",
    "+++ ",
    "rename from ",
    "rename to ",
    "copy from ",
    "copy to ",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Before,
    After,
}

impl Side {
    pub(super) fn pick<T>(self, before: T, after: T) -> T {
        match self {
            Self::Before => before,
            Self::After => after,
        }
    }
}

pub(super) struct PreparedLine {
    pub(super) kind: LineKind,
    pub(super) old: Option<usize>,
    pub(super) new: Option<usize>,
    pub(super) before: Code,
    pub(super) after: Code,
}

impl PreparedLine {
    pub(super) fn is_file_header(&self) -> bool {
        self.kind == LineKind::Header
            && FILE_HEADER_PREFIXES
                .iter()
                .any(|prefix| self.before.text.starts_with(prefix))
    }

    pub(super) fn is_missing_newline_note(&self) -> bool {
        self.before.text.starts_with("\\ No newline")
    }

    /// 통합 보기에서 이 줄을 보여 줄 쪽. 삭제된 줄만 변경 전 내용을 쓴다.
    pub(super) fn displayed_side(&self) -> Side {
        if self.new.is_some() {
            Side::After
        } else {
            Side::Before
        }
    }

    pub(super) fn code(&self, side: Side) -> &Code {
        side.pick(&self.before, &self.after)
    }
}

pub(super) fn prepare_line(
    line: &DiffLine,
    following: &[DiffLine],
    change: &Change,
    [before, after]: [&HighlightedSource; 2],
) -> PreparedLine {
    let (before_code, after_code) = match line.kind {
        LineKind::Hunk => {
            let old_function = enclosing_function(before, following, Side::Before);
            let new_function = enclosing_function(after, following, Side::After);
            (
                hunk_header(&line.text, old_function.or(new_function)),
                hunk_header(&line.text, new_function.or(old_function)),
            )
        }
        LineKind::Header => {
            let move_summary = line
                .text
                .strip_prefix("similarity index ")
                .and_then(|similarity| change.move_summary(similarity));
            let text = move_summary.as_deref().unwrap_or(&line.text);
            (Code::plain(text), Code::plain(text))
        }
        LineKind::Context | LineKind::Added | LineKind::Removed => {
            let text = &line.text[1..];
            let highlighted_or_plain = |source: &HighlightedSource, number: Option<usize>| {
                highlight_matching_diff(source, number, text)
                    .cloned()
                    .unwrap_or_else(|| Code::plain(text))
            };
            (
                highlighted_or_plain(before, line.old),
                highlighted_or_plain(after, line.new),
            )
        }
    };
    PreparedLine {
        kind: line.kind,
        old: line.old,
        new: line.new,
        before: before_code,
        after: after_code,
    }
}

fn highlight_matching_diff<'a>(
    source: &'a HighlightedSource,
    number: Option<usize>,
    diff_text: &str,
) -> Option<&'a Code> {
    source
        .lines
        .get(&number?)
        .filter(|code| code.text == diff_text)
}

fn enclosing_function<'a>(
    source: &'a HighlightedSource,
    following: &[DiffLine],
    side: Side,
) -> Option<&'a str> {
    following
        .iter()
        .take_while(|line| line.kind != LineKind::Hunk)
        .filter(|line| line.kind.is_change())
        .find_map(|line| {
            let number = side.pick(line.old, line.new)?;
            highlight_matching_diff(source, Some(number), line.text.get(1..)?)?;
            Some(source.enclosing_functions.get(&number))
        })
        .flatten()
        .map(String::as_str)
}

fn hunk_header(header: &str, function: Option<&str>) -> Code {
    match function {
        Some(function) if !header.ends_with(function) => {
            let separator = if header.ends_with("@@") { " " } else { " / " };
            Code::plain(format!("{header}{separator}{function}"))
        }
        _ => Code::plain(header),
    }
}

pub(super) fn hunk_indents(lines: &[PreparedLine]) -> Vec<usize> {
    lines
        .chunk_by(|_, next| next.kind != LineKind::Hunk)
        .flat_map(|hunk| {
            let indent = hunk
                .iter()
                .filter(|line| line.kind.is_code())
                .map(|line| line.code(line.displayed_side()))
                .filter(|code| !code.text.trim().is_empty())
                .map(Code::indent)
                .min()
                .unwrap_or(0);
            iter::repeat_n(indent, hunk.len())
        })
        .collect()
}
