use std::path::{Path, PathBuf};

use super::escape_controls;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeStatus {
    Added,
    Copied,
    Deleted,
    Modified,
    Renamed,
    Unmerged,
    Untracked,
    Other(char),
}

impl ChangeStatus {
    pub(super) fn from_git(code: u8) -> Self {
        match code {
            b'A' => Self::Added,
            b'C' => Self::Copied,
            b'D' => Self::Deleted,
            b'M' => Self::Modified,
            b'R' => Self::Renamed,
            b'U' => Self::Unmerged,
            other => Self::Other(char::from(other)),
        }
    }

    pub fn marker(self) -> char {
        match self {
            Self::Added => 'A',
            Self::Copied => 'C',
            Self::Deleted => 'D',
            Self::Modified => 'M',
            Self::Renamed => 'R',
            Self::Unmerged => 'U',
            Self::Untracked => '?',
            Self::Other(code) => code,
        }
    }

    pub(super) fn has_old_side(self) -> bool {
        !matches!(self, Self::Added | Self::Unmerged | Self::Untracked)
    }

    pub(super) fn has_new_side(self) -> bool {
        self != Self::Deleted
    }

    pub(super) fn has_two_paths(self) -> bool {
        matches!(self, Self::Renamed | Self::Copied)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub status: ChangeStatus,
    pub path: PathBuf,
    pub old_path: Option<PathBuf>,
}

impl Change {
    pub(super) fn untracked(path: PathBuf) -> Self {
        Self {
            status: ChangeStatus::Untracked,
            path,
            old_path: None,
        }
    }

    pub fn is_test(&self) -> bool {
        is_test_path(&self.path) && self.old_path.as_ref().is_none_or(|path| is_test_path(path))
    }

    pub fn label(&self) -> String {
        let path = display_path(&self.path);
        match &self.old_path {
            Some(old) => format!("{} -> {path}", display_path(old)),
            None => path,
        }
    }

    pub fn move_summary(&self, similarity: &str) -> Option<String> {
        let old = self.old_path.as_ref()?;
        let verb = if self.status == ChangeStatus::Copied {
            "복사됨"
        } else {
            "이동됨"
        };
        let detail = if similarity == "100%" {
            "내용 동일".to_owned()
        } else {
            format!("{similarity} 유사")
        };
        let paths = collapse_move(&display_path(old), &display_path(&self.path));
        Some(format!("{verb}, {detail}: {paths}"))
    }
}

pub(super) fn display_path(path: &Path) -> String {
    escape_controls(&path.to_string_lossy())
}

fn collapse_move(old: &str, new: &str) -> String {
    let old: Vec<_> = old.split('/').collect();
    let new: Vec<_> = new.split('/').collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let moved = format!(
        "{{{} -> {}}}",
        old[prefix..old.len() - suffix].join("/"),
        new[prefix..new.len() - suffix].join("/")
    );
    [
        old[..prefix].join("/"),
        moved,
        old[old.len() - suffix..].join("/"),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("/")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeIndex(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCount {
    Lines { additions: u64, deletions: u64 },
    Binary,
}

impl LineCount {
    pub(super) const NONE: Self = Self::Lines {
        additions: 0,
        deletions: 0,
    };
}

const TEST_DIRECTORIES: [&str; 21] = [
    "test",
    "tests",
    "__tests__",
    "__snapshots__",
    "testdata",
    "testfixtures",
    "test-fixtures",
    "androidtest",
    "unittest",
    "integrationtest",
    "integrationtests",
    "integration-test",
    "integration-tests",
    "commontest",
    "jvmtest",
    "jstest",
    "nativetest",
    "iostest",
    "e2e",
    "spec",
    "specs",
];
const JVM_SOURCE_EXTENSIONS: [&str; 4] = [".java", ".kt", ".scala", ".groovy"];
const JVM_TEST_SUFFIXES: [&str; 3] = ["Test", "Tests", "Spec"];

pub fn is_test_path(path: &Path) -> bool {
    in_test_directory(path) || has_test_file_name(path)
}

fn in_test_directory(path: &Path) -> bool {
    path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        TEST_DIRECTORIES.contains(&name.as_str())
    })
}

fn has_test_file_name(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let lower = name.to_string_lossy().to_ascii_lowercase();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let is_jvm_source = JVM_SOURCE_EXTENSIONS
        .iter()
        .any(|extension| lower.ends_with(extension));
    let is_python_test =
        lower.ends_with(".py") && (lower.starts_with("test_") || lower.ends_with("_test.py"));
    let is_jvm_test = is_jvm_source
        && JVM_TEST_SUFFIXES
            .iter()
            .any(|suffix| stem.ends_with(suffix));
    lower.contains(".test.")
        || lower.contains(".spec.")
        || lower.ends_with("_test.go")
        || is_python_test
        || is_jvm_test
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_tests_without_matching_production_substrings() {
        for path in [
            "module/src/test/kotlin/Helper.kt",
            "src/androidTest/Test.kt",
            "src/testFixtures/data.json",
            "a/__tests__/Button.tsx",
            "a/foo.spec.ts",
            "test_calc.py",
            "a/foo_test.go",
            "a/ParserSpec.scala",
        ] {
            assert!(is_test_path(Path::new(path)), "{path}");
        }
        for path in [
            "src/main/kotlin/Contest.kt",
            "src/main/Latest.java",
            "src/testimony.ts",
            "README.md",
            "src/testing/Client.kt",
            "src/main.rs",
            "build.gradle.kts",
        ] {
            assert!(!is_test_path(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn keeps_renames_across_test_boundary_visible() {
        let change = Change {
            status: ChangeStatus::Renamed,
            path: "tests/a.rs".into(),
            old_path: Some("src/a.rs".into()),
        };
        assert!(!change.is_test());
    }

    #[test]
    fn collapses_shared_path_parts_of_moves() {
        assert_eq!(
            collapse_move(
                "service/common/domain/src/Action.kt",
                "service/agent/src/Action.kt"
            ),
            "service/{common/domain -> agent}/src/Action.kt"
        );
        assert_eq!(collapse_move("src/a.rs", "src/b.rs"), "src/{a.rs -> b.rs}");
        assert_eq!(collapse_move("a.rs", "lib/a.rs"), "{ -> lib}/a.rs");
        let change = Change {
            status: ChangeStatus::Renamed,
            path: "src/b.rs".into(),
            old_path: Some("src/a.rs".into()),
        };
        assert_eq!(
            change.move_summary("100%").as_deref(),
            Some("이동됨, 내용 동일: src/{a.rs -> b.rs}")
        );
        assert_eq!(
            change.move_summary("96%").as_deref(),
            Some("이동됨, 96% 유사: src/{a.rs -> b.rs}")
        );
    }
}
