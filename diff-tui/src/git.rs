mod change;
mod parse;
mod patch;
mod repository;

pub use change::{Change, ChangeIndex, ChangeStatus, LineCount};
pub(crate) use patch::parse_patch;
pub use patch::{DiffLine, LineKind};
pub use repository::Repository;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Working,
    Unstaged,
    Staged,
    Branches {
        from: String,
        to: String,
        base: BranchBase,
    },
}

impl Mode {
    pub fn label(&self) -> String {
        match self {
            Self::Working => "HEAD -> 작업 트리 (스테이징 + 언스테이징 + 추적 안 함)".into(),
            Self::Unstaged => "index -> 작업 트리 (언스테이징)".into(),
            Self::Staged => "HEAD -> index (스테이징)".into(),
            Self::Branches { from, to, base } => format!("{from} -> {to}  [{}]", base.label()),
        }
    }

    /// 리뷰 완료 표시를 묶는 비교 대상 이름. merge-base 비교와 tip 비교는 같은 표시를 쓴다.
    pub fn review_key(&self) -> String {
        match self {
            Self::Working => "working".into(),
            Self::Unstaged => "unstaged".into(),
            Self::Staged => "staged".into(),
            Self::Branches { from, to, .. } => format!("{from}..{to}"),
        }
    }
}

/// 브랜치 비교에서 FROM 쪽으로 무엇을 쓰는지.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum BranchBase {
    /// `git diff from...to`처럼 두 브랜치의 공통 조상에서 비교한다.
    #[default]
    MergeBase,
    /// `git diff from to`처럼 두 브랜치의 끝을 직접 비교한다.
    Tip,
}

impl BranchBase {
    pub fn toggled(self) -> Self {
        match self {
            Self::MergeBase => Self::Tip,
            Self::Tip => Self::MergeBase,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MergeBase => "merge-base 기준",
            Self::Tip => "tip 직접 비교",
        }
    }
}

pub enum Comparison {
    Working { base: String },
    Unstaged,
    Staged { base: Option<String> },
    Between { from: String, to: String },
}

impl Comparison {
    fn reads_worktree(&self) -> bool {
        matches!(self, Self::Working { .. } | Self::Unstaged)
    }
}

pub struct Snapshot {
    pub comparison: Comparison,
    pub changes: Vec<Change>,
    /// `changes`와 같은 순서의 파일별 추가·삭제 줄 수.
    pub line_counts: Vec<LineCount>,
    /// `changes`와 같은 순서의 내용 식별자. 양쪽 파일 모드와 blob 해시로 만든다.
    pub content_ids: Vec<String>,
}

impl Snapshot {
    pub fn line_totals(&self) -> (u64, u64) {
        self.line_counts
            .iter()
            .fold((0, 0), |(added, deleted), count| match *count {
                LineCount::Lines {
                    additions,
                    deletions,
                } => (added + additions, deleted + deletions),
                LineCount::Binary => (added, deleted),
            })
    }

    pub fn change(&self, index: ChangeIndex) -> &Change {
        &self.changes[index.0]
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Whitespace {
    #[default]
    Compared,
    Ignored,
}

impl Whitespace {
    pub fn toggled(self) -> Self {
        match self {
            Self::Compared => Self::Ignored,
            Self::Ignored => Self::Compared,
        }
    }

    fn diff_arg(self) -> Option<&'static str> {
        (self == Self::Ignored).then_some("--ignore-all-space")
    }
}

const DEFAULT_CONTEXT_LINES: u32 = 3;
const CONTEXT_STEPS: [u32; 3] = [DEFAULT_CONTEXT_LINES, 10, 25];
const WHOLE_FILE_CONTEXT_LINES: u32 = 1_000_000;
const WHOLE_FILE_CONTEXT_NAME: &str = "all";

/// 변경 구간 앞뒤로 보여 주는 줄 수.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextLines {
    Lines(u32),
    WholeFile,
}

impl Default for ContextLines {
    fn default() -> Self {
        Self::Lines(DEFAULT_CONTEXT_LINES)
    }
}

impl ContextLines {
    pub fn widened(self) -> Self {
        let Self::Lines(current) = self else {
            return self;
        };
        CONTEXT_STEPS
            .into_iter()
            .find(|&step| step > current)
            .map_or(Self::WholeFile, Self::Lines)
    }

    pub fn narrowed(self) -> Self {
        let current = match self {
            Self::Lines(current) => current,
            Self::WholeFile => u32::MAX,
        };
        CONTEXT_STEPS
            .into_iter()
            .rfind(|&step| step < current)
            .map_or(self, Self::Lines)
    }

    pub fn label(self) -> String {
        match self {
            Self::Lines(lines) => format!("문맥 {lines}줄"),
            Self::WholeFile => "문맥 전체".into(),
        }
    }

    fn diff_arg(self) -> String {
        let lines = match self {
            Self::Lines(lines) => lines.min(WHOLE_FILE_CONTEXT_LINES),
            Self::WholeFile => WHOLE_FILE_CONTEXT_LINES,
        };
        format!("--unified={lines}")
    }
}

impl std::str::FromStr for ContextLines {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == WHOLE_FILE_CONTEXT_NAME {
            return Ok(Self::WholeFile);
        }
        text.parse().map(Self::Lines).map_err(|_| {
            format!("줄 수는 0 이상의 정수 또는 {WHOLE_FILE_CONTEXT_NAME}이어야 합니다")
        })
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Sources {
    pub old: Option<String>,
    pub new: Option<String>,
}

pub fn escape_controls(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\t' {
            result.push_str("    ");
        } else if ch.is_control() {
            result.extend(ch.escape_default());
        } else {
            result.push(ch);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_lines_step_through_presets_from_any_value() {
        let steps: Vec<_> = std::iter::successors(Some(ContextLines::default()), |context| {
            Some(context.widened()).filter(|wider| wider != context)
        })
        .collect();
        assert_eq!(
            steps,
            [
                ContextLines::Lines(3),
                ContextLines::Lines(10),
                ContextLines::Lines(25),
                ContextLines::WholeFile
            ]
        );
        assert_eq!(ContextLines::WholeFile.narrowed(), ContextLines::Lines(25));
        assert_eq!(ContextLines::Lines(3).narrowed(), ContextLines::Lines(3));
        assert_eq!(ContextLines::Lines(0).narrowed(), ContextLines::Lines(0));
        assert_eq!(ContextLines::Lines(5).widened(), ContextLines::Lines(10));
        assert_eq!(ContextLines::Lines(5).narrowed(), ContextLines::Lines(3));
        assert_eq!("all".parse(), Ok(ContextLines::WholeFile));
        assert_eq!("7".parse(), Ok(ContextLines::Lines(7)));
        assert!("-1".parse::<ContextLines>().is_err());
        assert_eq!(ContextLines::WholeFile.diff_arg(), "--unified=1000000");
    }

    #[test]
    fn does_not_emit_terminal_controls() {
        assert_eq!(
            escape_controls("\x1b[31mhello\tworld"),
            "\\u{1b}[31mhello    world"
        );
    }
}
