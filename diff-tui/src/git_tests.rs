use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};
use tempfile::TempDir;

use crate::{
    app::{App, Dialog, TestFiles},
    diff_view::{DiffDisplay, Indentation},
    git::{
        BranchBase, Change, ChangeStatus, ContextLines, DiffLine, LineCount, LineKind, Mode,
        Repository, Snapshot, Whitespace,
    },
    settings::Settings,
};

struct Fixture {
    root: PathBuf,
    _directory: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::Builder::new()
            .prefix("diff-tui-")
            .tempdir()
            .unwrap();
        let fixture = Self {
            root: directory.path().to_owned(),
            _directory: directory,
        };
        fixture.git(&["init", "-b", "main"]);
        fixture
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(&self.root)
            .args([
                "-c",
                "user.name=diff-tui tests",
                "-c",
                "user.email=diff-tui@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }

    fn index(&self) -> Vec<u8> {
        fs::read(self.root.join(".git/index")).unwrap()
    }

    fn commit(&self) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "-m", "fixture"]);
    }

    fn repository(&self) -> Repository {
        Repository::open(&self.root).unwrap()
    }
}

fn key(ch: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)
}

fn press(app: &mut App, code: KeyCode) {
    app.handle(KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
}

fn type_text(app: &mut App, text: &str) {
    for ch in text.chars() {
        app.handle(key(ch)).unwrap();
    }
}

fn refresh(app: &mut App) {
    let request = app.refresh_request();
    let update = request.read(&app.repo);
    app.apply_refresh(request, update);
    assert!(app.refresh_error.is_none(), "{:?}", app.refresh_error);
}

fn branches(from: &str, to: &str) -> Mode {
    Mode::Branches {
        from: from.into(),
        to: to.into(),
        base: BranchBase::Tip,
    }
}

fn merge_base_branches(from: &str, to: &str) -> Mode {
    Mode::Branches {
        from: from.into(),
        to: to.into(),
        base: BranchBase::MergeBase,
    }
}

fn change_at<'a>(snapshot: &'a Snapshot, path: &str) -> &'a Change {
    snapshot
        .changes
        .iter()
        .find(|change| change.path == Path::new(path))
        .unwrap()
}

fn has_line(patch: &[DiffLine], text: &str) -> bool {
    patch.iter().any(|line| line.text == text)
}

fn displayed_hunk_headers(repo: &Repository, snapshot: &Snapshot, change: &Change) -> Vec<String> {
    let patch = repo
        .patch(
            snapshot,
            change,
            Whitespace::Ignored,
            ContextLines::default(),
        )
        .unwrap();
    let sources = repo.sources(snapshot, change).unwrap();
    let mut display = DiffDisplay::default();
    display.indentation = Indentation::Full;
    assert_eq!(display.load(&patch, change, &sources), None);
    display.layout(500);
    display
        .rows
        .iter()
        .filter(|row| row.starts_hunk)
        .map(|row| row.left.as_ref().unwrap().code.to_string())
        .collect()
}

#[test]
fn working_staged_and_unstaged_are_distinct() {
    let fixture = Fixture::new();
    fixture.write("src/main.rs", "base\n");
    fixture.write("src/other.rs", "old\n");
    fixture.write("tests/example.rs", "old test\n");
    fixture.commit();
    fixture.write("src/main.rs", "staged\n");
    fixture.git(&["add", "src/main.rs"]);
    fixture.write("src/other.rs", "unstaged\n");
    fixture.write("tests/example.rs", "new test\n");
    fixture.write("untracked.rs", "untracked\n");
    let repo = fixture.repository();
    let all = repo.snapshot(&Mode::Working).unwrap();
    assert_eq!(all.changes.len(), 4);
    let staged = repo.snapshot(&Mode::Staged).unwrap();
    assert_eq!(staged.changes.len(), 1);
    assert_eq!(staged.changes[0].path, PathBuf::from("src/main.rs"));
    let unstaged = repo.snapshot(&Mode::Unstaged).unwrap();
    assert_eq!(unstaged.changes.len(), 2);
    assert!(
        unstaged
            .changes
            .iter()
            .all(|change| change.path != Path::new("src/main.rs"))
    );
    let mut app = App::new(repo, Mode::Working, TestFiles::Hidden).unwrap();
    assert_eq!(app.visible.len(), 3);
    assert_eq!(app.hidden_test_count(), 1);
    app.handle(key('t')).unwrap();
    assert_eq!(app.visible.len(), 4);
    app.handle(key('/')).unwrap();
    type_text(&mut app, "example");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.visible.len(), 1);
    app.handle(key('t')).unwrap();
    assert!(app.visible.is_empty());
    assert!(app.preview.patch.is_empty());
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.visible.len(), 3);
}

#[test]
fn untracked_files_render_without_changing_the_index() {
    let fixture = Fixture::new();
    fixture.write(".gitignore", "ignored/\n");
    fixture.commit();
    fixture.write("ignored/secret.txt", "ignored\n");
    fixture.write("src/new file.rs", "first\nsecond");
    fixture.write("empty.txt", "");
    fixture.write("binary.dat", b"\0binary");
    let index = fixture.index();
    let repo = fixture.repository();
    let snapshot = repo.snapshot(&Mode::Working).unwrap();
    assert_eq!(snapshot.changes.len(), 3);
    let counts: Vec<_> = snapshot
        .changes
        .iter()
        .zip(&snapshot.line_counts)
        .map(|(change, count)| (change.path.to_str().unwrap(), *count))
        .collect();
    let lines = |additions, deletions| LineCount::Lines {
        additions,
        deletions,
    };
    assert_eq!(
        counts,
        [
            ("binary.dat", LineCount::Binary),
            ("empty.txt", lines(0, 0)),
            ("src/new file.rs", lines(2, 0)),
        ]
    );
    assert_eq!(snapshot.line_totals(), (2, 0));
    for change in &snapshot.changes {
        assert_eq!(change.status, ChangeStatus::Untracked);
        let patch = repo
            .patch(
                &snapshot,
                change,
                Whitespace::Compared,
                ContextLines::default(),
            )
            .unwrap();
        match change.path.to_str().unwrap() {
            "src/new file.rs" => {
                let added: Vec<_> = patch
                    .iter()
                    .filter(|line| line.kind == LineKind::Added)
                    .collect();
                assert_eq!(added.len(), 2);
                assert_eq!(added[0].text, "+first");
                assert_eq!(added[1].new, Some(2));
                let sources = repo.sources(&snapshot, change).unwrap();
                assert!(sources.old.is_none());
                assert_eq!(sources.new.as_deref(), Some("first\nsecond"));
            }
            "binary.dat" => assert!(patch.iter().any(|line| line.text.contains("Binary files"))),
            "empty.txt" => assert!(!patch.iter().any(|line| line.kind == LineKind::Added)),
            path => panic!("Unexpected file: {path}"),
        }
    }
    assert!(
        repo.snapshot(&branches("HEAD", "HEAD"))
            .unwrap()
            .changes
            .is_empty()
    );
    assert_eq!(fixture.index(), index);
}

#[test]
fn polling_tracks_untracked_files_and_staging_with_test_filter() {
    let fixture = Fixture::new();
    let mut app = App::new(fixture.repository(), Mode::Working, TestFiles::Hidden).unwrap();
    fixture.write("src/new.rs", "first\n");
    fixture.write("tests/new.rs", "test\n");
    refresh(&mut app);
    assert_eq!(app.visible.len(), 1);
    assert_eq!(app.hidden_test_count(), 1);
    assert_eq!(app.selected().unwrap().status, ChangeStatus::Untracked);
    assert!(has_line(&app.preview.patch, "+first"));
    fixture.write("src/new.rs", "second\n");
    refresh(&mut app);
    assert!(has_line(&app.preview.patch, "+second"));
    fixture.git(&["add", "src/new.rs"]);
    refresh(&mut app);
    assert_eq!(app.visible.len(), 1);
    assert_eq!(app.selected().unwrap().status, ChangeStatus::Added);
    assert!(has_line(&app.preview.patch, "+second"));
    fixture.git(&["rm", "--cached", "src/new.rs"]);
    fs::remove_file(fixture.root.join("src/new.rs")).unwrap();
    refresh(&mut app);
    assert!(app.visible.is_empty());
    assert!(app.preview.patch.is_empty());
}

#[test]
fn staged_deletion_with_recreated_file_is_not_duplicated() {
    let fixture = Fixture::new();
    fixture.write("file.txt", "base\n");
    fixture.commit();
    fixture.git(&["rm", "--cached", "file.txt"]);
    fixture.write("file.txt", "replacement\n");
    let repo = fixture.repository();
    let snapshot = repo.snapshot(&Mode::Working).unwrap();
    assert_eq!(snapshot.changes.len(), 1);
    let patch = repo
        .patch(
            &snapshot,
            &snapshot.changes[0],
            Whitespace::Compared,
            ContextLines::default(),
        )
        .unwrap();
    assert!(has_line(&patch, "+replacement"));
}

#[test]
fn hunk_headers_find_language_specific_declarations() {
    let fixture = Fixture::new();
    let cases = [
        (
            "client.kt",
            "class Client {\n    private fun approve(\n        amount: Int,\n    ) = effect {",
            "        send(\"before\")",
            "    }\n}",
            "private fun approve(",
        ),
        (
            "client.kts",
            "suspend fun Client.approve() {",
            "    send(\"before\")",
            "}",
            "suspend fun Client.approve() {",
        ),
        (
            "client.rs",
            "impl Client {\n    pub(crate) async unsafe fn approve(&self) {",
            "        send(\"before\");",
            "    }\n}",
            "pub(crate) async unsafe fn approve(&self) {",
        ),
        (
            "client.scala",
            "class Client {\n  private[core] def approve(amount: Int) = {",
            "    send(\"before\")",
            "  }\n}",
            "private[core] def approve(amount: Int) = {",
        ),
        (
            "Client.java",
            "class Client {\n    public void approve(\n        int amount\n    ) {",
            "        send(\"before\");",
            "    }\n}",
            "public void approve(",
        ),
        (
            "Client.groovy",
            "class Client {\n    def approve(amount) {",
            "        send(\"before\")",
            "    }\n}",
            "def approve(amount) {",
        ),
        (
            "client.py",
            "class Client:\n    async def approve(self):",
            "        await send(\"before\")",
            "",
            "async def approve(self):",
        ),
        (
            "client.go",
            "package client\nfunc (c *Client) Approve() {",
            "    send(\"before\")",
            "}",
            "func (c *Client) Approve() {",
        ),
        (
            "function.js",
            "export async function approve(amount) {",
            "    send(\"before\");",
            "}",
            "export async function approve(amount) {",
        ),
        (
            "arrow.ts",
            "export const approve = async (amount: number) => {",
            "    send(\"before\");",
            "};",
            "export const approve = async (amount: number) => {",
        ),
        (
            "method.ts",
            "class Client {\n    public async approve(amount: number): Promise<void> {",
            "        send(\"before\");",
            "    }\n}",
            "public async approve(amount: number): Promise<void> {",
        ),
        (
            "client.tsx",
            "export function Client() {",
            "    send(\"before\");",
            "    return <div />;\n}",
            "export function Client() {",
        ),
        (
            "client.rb",
            "class Client\n  def approve(amount)",
            "    send(\"before\")",
            "  end\nend",
            "def approve(amount)",
        ),
        (
            "client.php",
            "<?php\nclass Client {\n    public function approve($amount) {",
            "        send(\"before\");",
            "    }\n}",
            "public function approve($amount) {",
        ),
        (
            "client.swift",
            "class Client {\n    public func approve(amount: Int) {",
            "        send(\"before\")",
            "    }\n}",
            "public func approve(amount: Int) {",
        ),
        (
            "client.c",
            "static void approve(int amount)\n{",
            "    send(\"before\");",
            "}",
            "static void approve(int amount)",
        ),
        (
            "client.cpp",
            "class Client {\npublic:\n    void approve(int amount) {",
            "        send(\"before\");",
            "    }\n};",
            "void approve(int amount) {",
        ),
        (
            "Client.cs",
            "class Client {\n    public void Approve(int amount) {",
            "        Send(\"before\");",
            "    }\n}",
            "public void Approve(int amount) {",
        ),
        (
            "client.sh",
            "approve() {",
            "    echo \"before\"",
            "}",
            "approve() {",
        ),
        (
            "client.zsh",
            "function approve {",
            "    echo \"before\"",
            "}",
            "function approve {",
        ),
        (
            "client.lua",
            "local function approve(amount)",
            "    send(\"before\")",
            "end",
            "local function approve(amount)",
        ),
        (
            "client.ex",
            "defmodule Client do\n  def approve(amount) do",
            "    send(\"before\")",
            "  end\nend",
            "def approve(amount) do",
        ),
    ];
    for (path, declaration, statement, end, _) in cases {
        let context = format!("{}\n", statement.replace("before", "unchanged")).repeat(8);
        fixture.write(
            path,
            format!("{declaration}\n{context}{statement}\n{end}\n"),
        );
    }
    fixture.commit();
    for (path, _, _, _, _) in cases {
        fixture.write(path, fixture.read(path).replace("before", "after"));
    }
    let repo = fixture.repository();
    let snapshot = repo.snapshot(&Mode::Working).unwrap();
    for (path, _, _, _, declaration) in cases {
        let change = change_at(&snapshot, path);
        let headers = displayed_hunk_headers(&repo, &snapshot, change);
        assert_eq!(headers.len(), 1, "{path}: {headers:?}");
        assert!(headers[0].ends_with(declaration), "{path}: {}", headers[0]);
    }
}

#[test]
fn hunk_headers_follow_comparison_sources_and_renames() {
    let fixture = Fixture::new();
    let source = format!(
        "class Client {{\n    private fun approve() {{\n{}        send(\"before\")\n    }}\n}}\n",
        "        send(\"unchanged\")\n".repeat(8)
    );
    fixture.write("client.kt", &source);
    fixture.commit();
    fixture.write("client.kt", source.replace("before", "staged"));
    fixture.git(&["add", "client.kt"]);
    fixture.write(
        "client.kt",
        "class Client:\n    def unrelated(self):\n        pass\n",
    );
    let repo = fixture.repository();
    let staged = repo.snapshot(&Mode::Staged).unwrap();
    let headers = displayed_hunk_headers(&repo, &staged, &staged.changes[0]);
    assert!(
        headers[0].ends_with("private fun approve() {"),
        "{headers:?}"
    );

    fixture.write("client.kt", source.replace("before", "after"));
    fixture.git(&["mv", "client.kt", "client.txt"]);
    fixture.commit();
    let between = repo.snapshot(&branches("HEAD~1", "HEAD")).unwrap();
    assert_eq!(
        between.changes[0].old_path.as_deref(),
        Some(Path::new("client.kt"))
    );
    let headers = displayed_hunk_headers(&repo, &between, &between.changes[0]);
    assert!(
        headers[0].ends_with("private fun approve() {"),
        "{headers:?}"
    );
}

#[test]
fn hunk_header_fallback_preserves_attribute_drivers_binary_and_unknown_files() {
    let fixture = Fixture::new();
    fixture.write(
        ".gitattributes",
        "custom.kt diff=custom\nbuiltin.py diff=python\nbinary.kt -diff\n",
    );
    fixture.git(&["config", "diff.custom.xfuncname", "^(CUSTOM CONTEXT)$"]);
    let context = "    unchanged\n".repeat(8);
    for (path, declaration) in [
        ("custom.kt", "CUSTOM CONTEXT"),
        ("builtin.py", "def approve():"),
        ("binary.kt", "private fun approve() {"),
        ("unknown.xyz", "Original context"),
    ] {
        fixture.write(path, format!("{declaration}\n{context}    before\n"));
    }
    fixture.commit();
    for path in ["custom.kt", "builtin.py", "binary.kt", "unknown.xyz"] {
        fixture.write(path, fixture.read(path).replace("before", "after"));
    }
    let config_before = fs::read(fixture.root.join(".git/config")).unwrap();
    let attributes_before = fs::read(fixture.root.join(".gitattributes")).unwrap();
    let repo = fixture.repository();
    let snapshot = repo.snapshot(&Mode::Working).unwrap();
    for (path, expected) in [
        ("custom.kt", "@@ CUSTOM CONTEXT"),
        ("builtin.py", "@@ def approve():"),
        ("unknown.xyz", "@@ Original context"),
    ] {
        let change = change_at(&snapshot, path);
        let patch = repo
            .patch(
                &snapshot,
                change,
                Whitespace::Compared,
                ContextLines::default(),
            )
            .unwrap();
        assert!(
            patch
                .iter()
                .any(|line| line.kind == LineKind::Hunk && line.text.ends_with(expected)),
            "{path}: {patch:?}"
        );
    }
    let binary = change_at(&snapshot, "binary.kt");
    let patch = repo
        .patch(
            &snapshot,
            binary,
            Whitespace::Compared,
            ContextLines::default(),
        )
        .unwrap();
    assert!(
        patch
            .iter()
            .any(|line| line.text.starts_with("Binary files "))
    );
    assert!(!patch.iter().any(|line| line.kind == LineKind::Hunk));
    assert_eq!(
        fs::read(fixture.root.join(".git/config")).unwrap(),
        config_before
    );
    assert_eq!(
        fs::read(fixture.root.join(".gitattributes")).unwrap(),
        attributes_before
    );
}

#[test]
fn branch_comparison_uses_both_tips_and_preserves_worktree() {
    let fixture = Fixture::new();
    fixture.write("src/main.rs", "old\n");
    fixture.write("tests/example.rs", "old test\n");
    fixture.commit();
    fixture.git(&["checkout", "-b", "feature"]);
    fixture.write("src/main.rs", "new\n");
    fixture.write("tests/example.rs", "new test\n");
    fixture.commit();
    fixture.git(&["checkout", "main"]);
    fixture.write("main-only.txt", "main has diverged\n");
    fixture.commit();
    fixture.write("src/main.rs", "uncommitted, must survive\n");
    let head = fixture.git(&["rev-parse", "HEAD"]);
    let status = fixture.git(&["status", "--porcelain=v1"]);
    let index = fixture.index();
    let repo = fixture.repository();
    let snapshot = repo.snapshot(&branches("main", "feature")).unwrap();
    assert!(
        snapshot
            .changes
            .iter()
            .any(|change| change.path == Path::new("main-only.txt")
                && change.status == ChangeStatus::Deleted)
    );
    let change = change_at(&snapshot, "src/main.rs");
    let patch = repo
        .patch(
            &snapshot,
            change,
            Whitespace::Compared,
            ContextLines::default(),
        )
        .unwrap();
    assert!(
        patch
            .iter()
            .any(|line| line.kind == LineKind::Added && line.text == "+new")
    );
    assert!(!patch.iter().any(|line| line.text.contains("uncommitted")));
    assert!(repo.snapshot(&branches("missing-branch", "main")).is_err());
    assert!(repo.snapshot(&branches("--output=bad", "main")).is_err());
    assert_eq!(fixture.index(), index);
    assert_eq!(fixture.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(fixture.git(&["status", "--porcelain=v1"]), status);
    assert_eq!(fixture.read("src/main.rs"), "uncommitted, must survive\n");

    let mut app = App::new(repo, Mode::Working, TestFiles::Hidden).unwrap();
    app.handle(key('b')).unwrap();
    assert!(matches!(app.dialog, Some(Dialog::Branches(_))));
    type_text(&mut app, "main");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "feature");
    press(&mut app, KeyCode::Enter);
    assert!(
        matches!(&app.mode, Mode::Branches { from, to, .. } if from == "main" && to == "feature")
    );
    assert!(app.dialog.is_none());
    assert_eq!(app.hidden_test_count(), 1);
    app.handle(key('w')).unwrap();
    assert!(matches!(app.mode, Mode::Working));
}

#[test]
fn unborn_head_uses_empty_tree_without_writing_it() {
    let fixture = Fixture::new();
    let repo = fixture.repository();
    assert!(repo.snapshot(&Mode::Working).unwrap().changes.is_empty());
    fixture.write("main.rs", "staged\n");
    fixture.git(&["add", "main.rs"]);
    fixture.write("main.rs", "latest working content\n");
    let snapshot = repo.snapshot(&Mode::Working).unwrap();
    assert_eq!(snapshot.changes.len(), 1);
    let patch = repo
        .patch(
            &snapshot,
            &snapshot.changes[0],
            Whitespace::Compared,
            ContextLines::default(),
        )
        .unwrap();
    assert!(has_line(&patch, "+latest working content"));
    let index = repo.snapshot(&Mode::Staged).unwrap();
    assert_eq!(index.changes.len(), 1);
}

#[test]
fn renamed_deleted_binary_and_literal_paths_have_previews() {
    let fixture = Fixture::new();
    fixture.write("src/old.rs", "unchanged\n");
    fixture.write("src/deleted.rs", "gone\n");
    fixture.write("src/data.bin", b"\0old");
    fixture.write("src/[literal].rs", "old literal\n");
    fixture.write("src/l.rs", "must not appear in literal preview\n");
    fixture.commit();
    fixture.git(&["mv", "src/old.rs", "src/new name.rs"]);
    fs::remove_file(fixture.root.join("src/deleted.rs")).unwrap();
    fixture.write("src/data.bin", b"\0new");
    fixture.write("src/[literal].rs", "new literal\n");
    fixture.write("src/l.rs", "other change\n");
    let repo = Repository::open(&fixture.root.join("src")).unwrap();
    let snapshot = repo.snapshot(&Mode::Working).unwrap();
    let renamed = snapshot
        .changes
        .iter()
        .find(|change| change.status == ChangeStatus::Renamed)
        .unwrap();
    assert_eq!(renamed.path, PathBuf::from("src/new name.rs"));
    assert!(
        repo.patch(
            &snapshot,
            renamed,
            Whitespace::Compared,
            ContextLines::default()
        )
        .unwrap()
        .iter()
        .any(|line| line.text.starts_with("rename to"))
    );
    let binary = change_at(&snapshot, "src/data.bin");
    assert!(
        repo.patch(
            &snapshot,
            binary,
            Whitespace::Compared,
            ContextLines::default()
        )
        .unwrap()
        .iter()
        .any(|line| line.text.contains("Binary files"))
    );
    let literal = change_at(&snapshot, "src/[literal].rs");
    let patch = repo
        .patch(
            &snapshot,
            literal,
            Whitespace::Compared,
            ContextLines::default(),
        )
        .unwrap();
    assert!(has_line(&patch, "+new literal"));
    assert!(!patch.iter().any(|line| line.text.contains("other change")));
    assert!(
        snapshot
            .changes
            .iter()
            .any(|change| change.status == ChangeStatus::Deleted)
    );
}

#[test]
fn highlighting_sources_follow_each_comparison_and_rename() {
    let fixture = Fixture::new();
    fixture.write("src/main.rs", "base\n");
    fixture.commit();
    fixture.write("src/main.rs", "staged\n");
    fixture.git(&["add", "src/main.rs"]);
    fixture.write("src/main.rs", "working\n");
    let repo = fixture.repository();
    for (mode, old, new) in [
        (Mode::Working, "base\n", "working\n"),
        (Mode::Staged, "base\n", "staged\n"),
        (Mode::Unstaged, "staged\n", "working\n"),
    ] {
        let snapshot = repo.snapshot(&mode).unwrap();
        let sources = repo.sources(&snapshot, &snapshot.changes[0]).unwrap();
        assert_eq!(sources.old.as_deref(), Some(old));
        assert_eq!(sources.new.as_deref(), Some(new));
    }
    fixture.commit();
    fixture.git(&["mv", "src/main.rs", "src/renamed.rs"]);
    let snapshot = repo.snapshot(&Mode::Working).unwrap();
    let sources = repo.sources(&snapshot, &snapshot.changes[0]).unwrap();
    assert_eq!(sources.old.as_deref(), Some("working\n"));
    assert_eq!(sources.new.as_deref(), Some("working\n"));
}

#[test]
fn polling_preserves_review_position_and_reuses_unchanged_layout() {
    use crate::app::Focus;

    let fixture = Fixture::new();
    let content = |prefix: &str| {
        (0..80)
            .map(|i| format!("{prefix} {i}\n"))
            .collect::<String>()
    };
    fixture.write("src/a.rs", "base\n");
    fixture.write("src/b.rs", content("base"));
    fixture.commit();
    fixture.write("src/b.rs", content("first"));
    let mut app = App::new(fixture.repository(), Mode::Working, TestFiles::Hidden).unwrap();
    app.layout_diff(120, 10);
    app.scroll = 25;
    app.horizontal_scroll = 8;
    app.focus = Focus::Diff;
    app.query = "src/".into();
    app.searching = true;
    app.dialog = Some(Dialog::Help);
    let rows = app.display.rows.as_ptr();
    let line = app.display.line_at_row(app.scroll);
    let old_line = app.preview.patch[line].old;
    let head = fixture.git(&["rev-parse", "HEAD"]);
    let index = fixture.index();

    refresh(&mut app);
    assert_eq!(app.display.rows.as_ptr(), rows);
    assert_eq!(app.scroll, 25);
    fixture.write("src/a.rs", "new change before selected file\n");
    fixture.write("src/b.rs", content("second"));
    refresh(&mut app);
    app.layout_diff(120, 10);
    assert_eq!(app.selected().unwrap().path, Path::new("src/b.rs"));
    assert_eq!(app.selected_file, Some(1));
    assert_eq!(app.scroll, 25);
    assert_eq!(
        app.preview.patch[app.display.line_at_row(app.scroll)].old,
        old_line
    );
    assert_eq!(app.horizontal_scroll, 8);
    assert!(app.focus == Focus::Diff);
    assert_eq!(app.query, "src/");
    assert!(app.searching);
    assert!(matches!(app.dialog, Some(Dialog::Help)));
    assert!(has_line(&app.preview.patch, "+second 40"));

    let rows = app.display.rows.as_ptr();
    press(&mut app, KeyCode::Esc);
    app.searching = false;
    app.handle(key('r')).unwrap();
    assert_eq!(app.display.rows.as_ptr(), rows);
    assert_eq!(app.scroll, 25);
    assert_eq!(fixture.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(fixture.index(), index);
    assert_eq!(fixture.read("src/b.rs"), content("second"));
}

#[test]
fn polling_tracks_new_and_disappearing_changes_with_test_filter() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "base\n");
    fixture.write("src/b.rs", "base\n");
    fixture.write("tests/a.rs", "base\n");
    fixture.commit();
    let mut app = App::new(fixture.repository(), Mode::Working, TestFiles::Hidden).unwrap();
    assert!(app.visible.is_empty());
    fixture.write("tests/a.rs", "test change\n");
    fixture.write("src/a.rs", "new a\n");
    fixture.write("src/b.rs", "new b\n");
    refresh(&mut app);
    assert_eq!(app.visible.len(), 2);
    assert_eq!(app.hidden_test_count(), 1);
    assert_eq!(app.selected().unwrap().path, Path::new("src/a.rs"));
    fixture.write("src/a.rs", "base\n");
    refresh(&mut app);
    assert_eq!(app.selected().unwrap().path, Path::new("src/b.rs"));
    assert!(has_line(&app.preview.patch, "+new b"));
    fixture.write("src/b.rs", "base\n");
    refresh(&mut app);
    assert!(app.visible.is_empty());
    assert!(app.preview.patch.is_empty());
    assert!(app.display.rows.is_empty());
}

#[test]
fn polling_tracks_index_updates_and_discards_superseded_results() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "base\n");
    fixture.write("src/b.rs", "base\n");
    fixture.commit();
    fixture.write("src/a.rs", "staged a\n");
    fixture.write("src/b.rs", "staged b\n");
    fixture.git(&["add", "--all"]);
    fixture.write("src/a.rs", "working a\n");
    let mut app = App::new(fixture.repository(), Mode::Staged, TestFiles::Hidden).unwrap();
    fixture.git(&["add", "src/a.rs"]);
    refresh(&mut app);
    assert!(has_line(&app.preview.patch, "+working a"));

    let request = app.refresh_request();
    let update = request.read(&app.repo);
    app.handle(key('n')).unwrap();
    app.apply_refresh(request, update);
    assert_eq!(app.selected().unwrap().path, Path::new("src/b.rs"));
    assert!(has_line(&app.preview.patch, "+staged b"));

    let request = app.refresh_request();
    let update = request.read(&app.repo);
    app.handle(key('u')).unwrap();
    app.apply_refresh(request, update);
    assert!(matches!(app.mode, Mode::Unstaged));
    assert!(app.visible.is_empty());
    fixture.write("src/a.rs", "latest working a\n");
    refresh(&mut app);
    assert!(has_line(&app.preview.patch, "-working a"));
    assert!(has_line(&app.preview.patch, "+latest working a"));
}

#[test]
fn polling_follows_branch_tips_and_recovers_from_missing_ref() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "base\n");
    fixture.commit();
    fixture.git(&["checkout", "-b", "feature"]);
    fixture.write("src/a.rs", "first\n");
    fixture.commit();
    let mut app = App::new(
        fixture.repository(),
        branches("main", "feature"),
        TestFiles::Hidden,
    )
    .unwrap();
    fixture.write("src/a.rs", "second\n");
    fixture.commit();
    refresh(&mut app);
    assert!(has_line(&app.preview.patch, "+second"));
    fixture.git(&["checkout", "main"]);
    let tip = fixture.git(&["rev-parse", "feature"]);
    fixture.git(&["branch", "-D", "feature"]);
    let request = app.refresh_request();
    let update = request.read(&app.repo);
    app.apply_refresh(request, update);
    assert!(app.refresh_error.is_some());
    assert!(has_line(&app.preview.patch, "+second"));
    fixture.git(&["branch", "feature", tip.trim()]);
    refresh(&mut app);
    assert!(has_line(&app.preview.patch, "+second"));
}

#[test]
fn tab_switches_preview_and_full_screen_and_keeps_directory_navigation() {
    use crate::{app::Focus, file_tree::EntryKind, ui};
    const COLLAPSED: EntryKind = EntryKind::Directory { collapsed: true };
    const EXPANDED: EntryKind = EntryKind::Directory { collapsed: false };
    use ratatui::{Terminal, backend::TestBackend};

    let fixture = Fixture::new();
    let path = "project/application/src/main/kotlin/api/Service.kt";
    let other = "project/application/src/main/kotlin/web/Service.kt";
    let content = |prefix: &str| {
        (0..60)
            .map(|i| format!("{prefix} {i}\n"))
            .collect::<String>()
    };
    fixture.write(path, content("base"));
    fixture.write(other, "base\n");
    fixture.commit();
    fixture.write(path, content("changed"));
    fixture.write(other, "changed\n");
    let mut app = App::new(fixture.repository(), Mode::Working, TestFiles::Hidden).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
    let render = |app: &mut App, terminal: &mut Terminal<TestBackend>| {
        terminal.draw(|frame| ui::draw(frame, app)).unwrap();
        ui::screen_text(terminal.backend().buffer())
    };
    let text = render(&mut app, &mut terminal);
    assert!(text.contains("┌ 파일 (Tab 코드)"));
    assert!(text.contains("project/application/src/main/kotlin/"));
    assert!(text.contains("변경 전 | Kotlin"));
    assert!(!text.contains("..."));
    let selected = app.tree.current().unwrap().path.clone();
    press(&mut app, KeyCode::Enter);
    let text = render(&mut app, &mut terminal);
    assert!(text.contains("변경 전 | Kotlin"));
    assert!(text.contains("변경 후 | Kotlin"));
    assert!(!text.contains("┌ 파일 (Tab 코드)"));
    assert!(!text.contains("diff --git"));
    assert!(!text.contains("--- a/"));
    assert!(!text.contains("+++ b/"));
    app.scroll = 8;
    press(&mut app, KeyCode::Tab);
    assert!(app.focus == Focus::Files);
    assert_eq!(app.tree.current().unwrap().path, selected);
    press(&mut app, KeyCode::Left);
    assert_eq!(
        app.tree.current().unwrap().path,
        Path::new(path).parent().unwrap().parent().unwrap()
    );
    press(&mut app, KeyCode::Left);
    assert_eq!(app.tree.current().unwrap().kind, COLLAPSED);
    refresh(&mut app);
    assert_eq!(app.tree.current().unwrap().kind, COLLAPSED);
    press(&mut app, KeyCode::Tab);
    render(&mut app, &mut terminal);
    assert_eq!(app.scroll, 8);
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.tree.current().unwrap().kind, COLLAPSED);
    press(&mut app, KeyCode::Right);
    assert_eq!(app.tree.current().unwrap().kind, EXPANDED);
}

#[test]
fn merge_base_comparison_hides_changes_the_base_branch_made_later() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "base\n");
    fixture.commit();
    fixture.git(&["checkout", "-b", "feature"]);
    fixture.write("src/a.rs", "feature\n");
    fixture.commit();
    fixture.git(&["checkout", "main"]);
    fixture.write("main-only.txt", "main moved ahead\n");
    fixture.commit();
    let repo = fixture.repository();

    let tips = repo.snapshot(&branches("main", "feature")).unwrap();
    assert_eq!(
        change_at(&tips, "main-only.txt").status,
        ChangeStatus::Deleted
    );
    let merge_base = repo
        .snapshot(&merge_base_branches("main", "feature"))
        .unwrap();
    let paths: Vec<_> = merge_base.changes.iter().map(Change::label).collect();
    assert_eq!(paths, ["src/a.rs"]);
    let patch = repo
        .patch(
            &merge_base,
            &merge_base.changes[0],
            Whitespace::Compared,
            ContextLines::default(),
        )
        .unwrap();
    assert!(has_line(&patch, "-base") && has_line(&patch, "+feature"));

    let mut app = App::new(
        repo,
        merge_base_branches("main", "feature"),
        TestFiles::Hidden,
    )
    .unwrap();
    assert_eq!(app.snapshot.changes.len(), 1);
    assert!(app.mode.label().contains("merge-base"));
    app.handle(key('m')).unwrap();
    assert_eq!(app.mode, branches("main", "feature"));
    assert_eq!(app.snapshot.changes.len(), 2);
    assert!(app.mode.label().contains("tip"));
    app.handle(key('m')).unwrap();
    assert_eq!(app.mode, merge_base_branches("main", "feature"));
    assert_eq!(app.snapshot.changes.len(), 1);

    fixture.git(&["checkout", "main"]);
    fixture.write("main-only.txt", "main moved again\n");
    fixture.commit();
    refresh(&mut app);
    assert_eq!(app.snapshot.changes.len(), 1);
}

#[test]
fn unrelated_histories_report_the_missing_merge_base_and_still_compare_tips() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "main\n");
    fixture.commit();
    fixture.git(&["checkout", "--orphan", "island"]);
    fixture.write("src/a.rs", "island\n");
    fixture.commit();
    let repo = fixture.repository();
    let error = repo
        .snapshot(&merge_base_branches("main", "island"))
        .err()
        .unwrap();
    let message = format!("{error:#}");
    assert!(message.contains("main") && message.contains("island"));
    assert!(message.contains("merge-base") && message.contains("--tips"));

    let mut app = App::new(repo, branches("main", "island"), TestFiles::Hidden).unwrap();
    assert!(has_line(&app.preview.patch, "+island"));
    assert!(app.handle(key('m')).is_err());
    assert_eq!(app.mode, branches("main", "island"));
    assert_eq!(app.branch_base, BranchBase::Tip);
    assert!(has_line(&app.preview.patch, "+island"));

    app.handle(key('w')).unwrap();
    app.handle(key('m')).unwrap();
    assert_eq!(app.branch_base, BranchBase::MergeBase);
    assert_eq!(app.mode, Mode::Working);
    app.handle(key('b')).unwrap();
    type_text(&mut app, "main");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "island");
    assert!(
        app.handle(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .is_err()
    );
    assert_eq!(app.mode, Mode::Working);
}

/// main.rs가 키 하나를 처리한 뒤 하는 저장을 그대로 따라 한다.
fn press_and_save(app: &mut App, settings: &Settings, ch: char) {
    let scope = app.review_scope();
    app.handle(key(ch)).unwrap();
    crate::sync_reviews(app, settings, &scope).unwrap();
}

fn reopened(fixture: &Fixture, settings_path: &Path, mode: Mode) -> (App, Settings) {
    let settings = Settings::open(settings_path).unwrap();
    let mut app = App::new(fixture.repository(), mode, TestFiles::Hidden).unwrap();
    app.load_reviews(settings.reviews(&app.review_scope()).unwrap());
    (app, settings)
}

#[test]
fn review_marks_persist_and_clear_when_the_file_content_changes() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "a\n");
    fixture.write("src/b.rs", "b\n");
    fixture.write("src/c.rs", "c\n");
    fixture.commit();
    fixture.write("src/a.rs", "a changed\n");
    fixture.write("src/b.rs", "b changed\n");
    fixture.write("src/new.rs", "untracked\n");
    fixture.git(&["add", "src/b.rs"]);
    let settings_path = fixture.root.join(".git/diff-tui-settings.db");

    let (mut app, settings) = reopened(&fixture, &settings_path, Mode::Working);
    assert_eq!(app.review_progress(), (0, 3));
    for _ in 0..3 {
        press_and_save(&mut app, &settings, 'x');
        press_and_save(&mut app, &settings, 'n');
    }
    assert_eq!(app.review_progress(), (3, 3));
    press_and_save(&mut app, &settings, 'x');
    assert_eq!(app.review_progress(), (2, 3));
    press_and_save(&mut app, &settings, 'x');
    assert_eq!(app.review_progress(), (3, 3));
    app.handle(key('N')).unwrap();
    assert_eq!(app.notice.as_deref(), Some("리뷰하지 않은 파일이 없습니다"));

    press_and_save(&mut app, &settings, '+');
    press_and_save(&mut app, &settings, 'W');
    assert_eq!(app.review_progress(), (3, 3));
    press_and_save(&mut app, &settings, 's');
    assert_eq!(app.review_progress(), (0, 1));
    press_and_save(&mut app, &settings, 'w');
    assert_eq!(app.review_progress(), (3, 3));
    drop((app, settings));

    let (mut app, settings) = reopened(&fixture, &settings_path, Mode::Working);
    assert_eq!(app.review_progress(), (3, 3));
    let (staged, _) = reopened(&fixture, &settings_path, Mode::Staged);
    assert_eq!(staged.review_progress(), (0, 1));

    fixture.write("src/a.rs", "a changed again\n");
    fixture.write("src/new.rs", "untracked, edited\n");
    fixture.git(&["add", "src/a.rs"]);
    refresh(&mut app);
    assert_eq!(app.review_progress(), (1, 3));
    let reviewed: Vec<_> = app
        .visible
        .iter()
        .filter(|&&index| app.is_reviewed(index))
        .map(|&index| app.snapshot.change(index).label())
        .collect();
    assert_eq!(reviewed, ["src/b.rs"]);
    press(&mut app, KeyCode::Char('g'));
    app.handle(key('N')).unwrap();
    assert_eq!(app.selected().unwrap().label(), "src/new.rs");
    app.handle(key('N')).unwrap();
    assert_eq!(app.selected().unwrap().label(), "src/a.rs");
    app.handle(key('P')).unwrap();
    assert_eq!(app.selected().unwrap().label(), "src/new.rs");

    fixture.write("src/a.rs", "a changed\n");
    fixture.git(&["add", "src/a.rs"]);
    refresh(&mut app);
    assert_eq!(app.review_progress(), (2, 3));
    drop((app, settings));

    let (mut app, _) = reopened(&fixture, &settings_path, Mode::Working);
    assert_eq!(app.review_progress(), (2, 3));
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    terminal
        .draw(|frame| crate::ui::draw(frame, &mut app))
        .unwrap();
    let screen = crate::ui::screen_text(terminal.backend().buffer());
    assert!(screen.contains("리뷰 2/3"), "{screen}");
    assert!(screen.contains("[문맥 3줄]"));
    assert!(screen.contains("✓ a.rs") && screen.contains("✓ b.rs"));
    assert!(screen.contains("? new.rs"));
}

#[test]
fn review_marks_follow_branch_commits_and_are_shared_by_both_bases() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "a\n");
    fixture.write("src/b.rs", "b\n");
    fixture.commit();
    fixture.git(&["checkout", "-b", "feature"]);
    fixture.write("src/a.rs", "a feature\n");
    fixture.write("src/b.rs", "b feature\n");
    fixture.commit();
    let settings_path = fixture.root.join(".git/diff-tui-settings.db");
    let mode = merge_base_branches("main", "feature");

    let (mut app, settings) = reopened(&fixture, &settings_path, mode.clone());
    press_and_save(&mut app, &settings, 'x');
    press_and_save(&mut app, &settings, 'n');
    press_and_save(&mut app, &settings, 'x');
    assert_eq!(app.review_progress(), (2, 2));
    press_and_save(&mut app, &settings, 'm');
    assert_eq!(app.review_progress(), (2, 2));

    fixture.write("src/b.rs", "b feature, second commit\n");
    fixture.commit();
    refresh(&mut app);
    assert_eq!(app.review_progress(), (1, 2));
    drop((app, settings));

    let (app, _) = reopened(&fixture, &settings_path, mode);
    assert_eq!(app.review_progress(), (1, 2));
    assert!(app.is_reviewed(app.visible[0]));
}

#[test]
fn context_lines_change_the_patch_but_not_counts_or_content_ids() {
    let fixture = Fixture::new();
    let lines: Vec<String> = (1..=60).map(|number| format!("line {number}")).collect();
    fixture.write("src/a.rs", lines.join("\n") + "\n");
    fixture.commit();
    let mut edited = lines.clone();
    edited[29] = "line 30 edited".into();
    fixture.write("src/a.rs", edited.join("\n") + "\n");
    fixture.write("src/new.rs", "untracked\n");

    let mut app = App::new(fixture.repository(), Mode::Working, TestFiles::Hidden).unwrap();
    let counts = app.snapshot.line_counts.clone();
    let content_ids = app.snapshot.content_ids.clone();
    let context_rows = |app: &App| {
        app.preview
            .patch
            .iter()
            .filter(|line| line.kind == LineKind::Context)
            .count()
    };
    assert_eq!(context_rows(&app), 6);
    app.handle(key('+')).unwrap();
    assert_eq!(app.context, ContextLines::Lines(10));
    assert_eq!(context_rows(&app), 20);
    app.handle(key('=')).unwrap();
    assert_eq!(context_rows(&app), 50);
    app.handle(key('+')).unwrap();
    assert_eq!(app.context, ContextLines::WholeFile);
    assert_eq!(context_rows(&app), 59);
    app.handle(key('+')).unwrap();
    assert_eq!(context_rows(&app), 59);
    refresh(&mut app);
    assert_eq!(context_rows(&app), 59);
    assert_eq!(app.snapshot.line_counts, counts);
    assert_eq!(app.snapshot.content_ids, content_ids);
    app.handle(key('n')).unwrap();
    assert!(has_line(&app.preview.patch, "+untracked"));
    app.handle(key('p')).unwrap();
    for _ in 0..4 {
        app.handle(key('-')).unwrap();
    }
    assert_eq!(app.context, ContextLines::default());
    assert_eq!(context_rows(&app), 6);

    app.set_context(ContextLines::Lines(0));
    assert_eq!(context_rows(&app), 0);
    assert!(has_line(&app.preview.patch, "+line 30 edited"));
}

#[test]
fn content_ids_identify_both_sides_in_every_comparison() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", "a\n");
    fixture.write("src/gone.rs", "gone\n");
    fixture.commit();
    fixture.write("src/a.rs", "a changed\n");
    fs::remove_file(fixture.root.join("src/gone.rs")).unwrap();
    fixture.write("src/new.rs", "untracked\n");
    let repo = fixture.repository();
    let blob = |content: &str| {
        fixture.write(".git/blob", content);
        fixture.git(&["hash-object", ".git/blob"]).trim().to_owned()
    };
    let id_of = |mode: &Mode, path: &str| {
        let snapshot = repo.snapshot(mode).unwrap();
        let position = snapshot
            .changes
            .iter()
            .position(|change| change.path == Path::new(path))
            .unwrap();
        snapshot.content_ids[position].clone()
    };
    let (old, new) = (blob("a\n"), blob("a changed\n"));
    assert_eq!(
        id_of(&Mode::Working, "src/a.rs"),
        format!("100644 100644 {old} {new}")
    );
    assert_eq!(
        id_of(&Mode::Unstaged, "src/a.rs"),
        id_of(&Mode::Working, "src/a.rs")
    );
    assert_eq!(
        id_of(&Mode::Working, "src/new.rs"),
        format!("untracked {}", blob("untracked\n"))
    );
    assert!(id_of(&Mode::Working, "src/gone.rs").starts_with("100644 000000 "));
    fixture.git(&["add", "src/a.rs"]);
    assert_eq!(
        id_of(&Mode::Staged, "src/a.rs"),
        format!("100644 100644 {old} {new}")
    );
    assert_eq!(
        id_of(&Mode::Working, "src/a.rs"),
        id_of(&Mode::Staged, "src/a.rs")
    );
}
