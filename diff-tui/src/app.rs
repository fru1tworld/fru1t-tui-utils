mod branch_picker;
mod keys;
mod review;

use anyhow::Result;
use tui_kit::clipboard;

use self::review::Reviews;
pub use self::{
    branch_picker::BranchPicker,
    review::{ReviewChange, ReviewScope},
};

use crate::{
    appearance::Appearance,
    diff_view::DiffDisplay,
    file_tree::{Entry, EntryKind, FileTree, FolderState, TreeCursor},
    git::{
        BranchBase, Change, ChangeIndex, ContextLines, DiffLine, Mode, Repository, Snapshot,
        Whitespace, escape_controls,
    },
    refresh::{Preview, Request, Update},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Files,
    Diff,
}

impl Focus {
    fn toggled(self) -> Self {
        match self {
            Self::Files => Self::Diff,
            Self::Diff => Self::Files,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum TestFiles {
    #[default]
    Hidden,
    Shown,
}

impl TestFiles {
    fn toggled(self) -> Self {
        match self {
            Self::Hidden => Self::Shown,
            Self::Shown => Self::Hidden,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOutcome {
    Continue,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExpandedDirectory {
    Collapse,
    Descend,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HunkDirection {
    Next,
    Previous,
}

/// 화면 맨 위 행이 속한 diff 줄과, 그 줄이 줄바꿈된 행 가운데 몇 번째인지.
#[derive(Clone, Copy)]
struct ScrollAnchor {
    line: usize,
    rows_into_line: usize,
}

pub enum Dialog {
    Help,
    Branches(BranchPicker),
}

pub struct App {
    pub repo: Repository,
    pub mode: Mode,
    pub snapshot: Snapshot,
    pub visible: Vec<ChangeIndex>,
    pub selected_file: Option<usize>,
    pub tree: FileTree,
    pub test_files: TestFiles,
    pub whitespace: Whitespace,
    pub context: ContextLines,
    /// 다음 브랜치 선택에 쓸 기준. 브랜치 비교 중에는 `mode`의 기준과 같다.
    pub branch_base: BranchBase,
    pub query: String,
    pub searching: bool,
    pub focus: Focus,
    pub preview: Preview,
    pub display: DiffDisplay,
    pub scroll: usize,
    pub horizontal_scroll: u16,
    pub page_height: usize,
    pub dialog: Option<Dialog>,
    pub error: Option<String>,
    pub refresh_error: Option<String>,
    /// 방금 누른 키의 결과를 알리는 한 줄. 다음 키 입력에서 지운다.
    pub notice: Option<String>,
    reviews: Reviews,
    generation: u64,
    diff_width: u16,
}

impl App {
    pub fn new(repo: Repository, mode: Mode, test_files: TestFiles) -> Result<Self> {
        let snapshot = repo.snapshot(&mode)?;
        Self::from_snapshot(repo, mode, test_files, snapshot)
    }

    pub(crate) fn from_snapshot(
        repo: Repository,
        mode: Mode,
        test_files: TestFiles,
        snapshot: Snapshot,
    ) -> Result<Self> {
        let mut app = Self {
            repo,
            branch_base: branch_base_of(&mode).unwrap_or_default(),
            mode,
            snapshot,
            test_files,
            whitespace: Whitespace::default(),
            context: ContextLines::default(),
            visible: Vec::new(),
            selected_file: None,
            tree: FileTree::default(),
            query: String::new(),
            searching: false,
            focus: Focus::Files,
            preview: Preview::default(),
            display: DiffDisplay::default(),
            scroll: 0,
            horizontal_scroll: 0,
            page_height: 20,
            dialog: None,
            error: None,
            refresh_error: None,
            notice: None,
            reviews: Reviews::default(),
            generation: 0,
            diff_width: 80,
        };
        app.refilter_keeping(None)?;
        Ok(app)
    }

    pub fn selected(&self) -> Option<&Change> {
        let index = *self.visible.get(self.selected_file?)?;
        Some(self.snapshot.change(index))
    }

    pub fn hidden_test_count(&self) -> usize {
        match self.test_files {
            TestFiles::Shown => 0,
            TestFiles::Hidden => self
                .snapshot
                .changes
                .iter()
                .filter(|change| change.is_test())
                .count(),
        }
    }

    fn refilter(&mut self) -> Result<()> {
        let keep = self.selected().cloned();
        self.refilter_keeping(keep.as_ref())
    }

    fn refilter_keeping(&mut self, keep: Option<&Change>) -> Result<()> {
        self.select_visible(keep);
        self.sync_tree(TreeCursor::RevealSelected);
        self.load_preview()
    }

    fn select_visible(&mut self, keep: Option<&Change>) {
        let query = self.query.to_lowercase();
        self.visible = self
            .snapshot
            .changes
            .iter()
            .enumerate()
            .filter(|(_, change)| {
                (self.test_files == TestFiles::Shown || !change.is_test())
                    && change.label().to_lowercase().contains(&query)
            })
            .map(|(index, _)| ChangeIndex(index))
            .collect();
        let kept_position = keep.and_then(|kept| {
            self.visible
                .iter()
                .position(|&index| self.snapshot.change(index).path == kept.path)
        });
        let position = kept_position.unwrap_or_else(|| {
            self.selected_file
                .unwrap_or(0)
                .min(self.visible.len().saturating_sub(1))
        });
        self.selected_file = (!self.visible.is_empty()).then_some(position);
    }

    fn sync_tree(&mut self, cursor: TreeCursor) {
        let selected = self.selected().map(|change| change.path.clone());
        let folders = if self.query.is_empty() {
            FolderState::Remembered
        } else {
            FolderState::AllExpanded
        };
        self.tree.rebuild(
            &self.snapshot.changes,
            &self.visible,
            folders,
            selected.as_deref(),
            cursor,
        );
    }

    fn invalidate_pending_refresh(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn load_preview(&mut self) -> Result<()> {
        self.invalidate_pending_refresh();
        let change = self.selected().cloned();
        self.preview = match &change {
            Some(change) => Preview::read(
                &self.repo,
                &self.snapshot,
                change,
                self.whitespace,
                self.context,
            )?,
            None => Preview::default(),
        };
        self.scroll = 0;
        self.horizontal_scroll = 0;
        self.rebuild_display(change.as_ref());
        Ok(())
    }

    fn rebuild_display(&mut self, change: Option<&Change>) {
        if let Some(change) = change {
            self.error = self
                .display
                .load(&self.preview.patch, change, &self.preview.sources)
                .or_else(|| self.preview.warning.clone());
        } else {
            self.display.clear();
        }
    }

    pub fn refresh_request(&self) -> Request {
        Request {
            generation: self.generation,
            mode: self.mode.clone(),
            selected: self.selected().cloned(),
            whitespace: self.whitespace,
            context: self.context,
        }
    }

    pub fn apply_refresh(&mut self, request: Request, update: Result<Update>) {
        let superseded = request.generation != self.generation;
        if superseded {
            return;
        }
        self.refresh_error = update
            .and_then(|update| self.apply_update(update))
            .err()
            .map(|error| escape_controls(&format!("자동 새로고침 실패: {error:#}")));
    }

    fn apply_update(&mut self, update: Update) -> Result<()> {
        let previous = self.selected().cloned();
        let files_changed = self.snapshot.changes != update.snapshot.changes;
        self.snapshot = update.snapshot;
        if files_changed {
            self.select_visible(previous.as_ref());
            self.sync_tree(TreeCursor::KeepCurrent);
        }
        let selected = self.selected().cloned();
        let Some((change, preview)) = update
            .preview
            .filter(|(change, _)| selected.as_ref() == Some(change))
        else {
            if selected.is_none() && previous.is_none() {
                return Ok(());
            }
            return self.load_preview();
        };
        if previous.as_ref() == Some(&change) && preview == self.preview {
            return Ok(());
        }
        self.replace_preview_keeping_position(&change, preview);
        Ok(())
    }

    fn replace_preview_keeping_position(&mut self, change: &Change, preview: Preview) {
        let anchor = self.scroll_anchor();
        let line = self
            .preview
            .patch
            .get(anchor.line)
            .and_then(|previous| find_same_line(&preview.patch, previous))
            .unwrap_or(anchor.line.min(preview.patch.len().saturating_sub(1)));
        self.preview = preview;
        self.rebuild_display(Some(change));
        self.restore_scroll(ScrollAnchor { line, ..anchor });
        self.invalidate_pending_refresh();
    }

    fn scroll_anchor(&self) -> ScrollAnchor {
        let line = self.display.line_at_row(self.scroll);
        ScrollAnchor {
            line,
            rows_into_line: self.scroll.saturating_sub(self.display.row_of_line(line)),
        }
    }

    fn restore_scroll(&mut self, anchor: ScrollAnchor) {
        self.display.layout(self.diff_width);
        self.scroll =
            (self.display.row_of_line(anchor.line) + anchor.rows_into_line).min(self.max_scroll());
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        if self.display.appearance == appearance {
            return;
        }
        let anchor = self.scroll_anchor();
        self.display.appearance = appearance;
        let change = self.selected().cloned();
        self.rebuild_display(change.as_ref());
        self.restore_scroll(anchor);
    }

    fn move_file(&mut self, delta: isize) -> Result<()> {
        let Some(last) = self.visible.len().checked_sub(1) else {
            return Ok(());
        };
        let position = self
            .selected_file
            .unwrap_or(0)
            .saturating_add_signed(delta)
            .min(last);
        self.select_file(position)
    }

    fn select_file(&mut self, position: usize) -> Result<()> {
        if Some(position) != self.selected_file {
            self.selected_file = Some(position);
            self.load_preview()?;
            self.sync_tree(TreeCursor::RevealSelected);
        }
        Ok(())
    }

    fn move_vertical(&mut self, delta: isize) -> Result<()> {
        match self.focus {
            Focus::Files => {
                self.tree.move_by(delta);
                self.select_tree_file()
            }
            Focus::Diff => {
                self.scroll = self
                    .scroll
                    .saturating_add_signed(delta)
                    .min(self.max_scroll());
                Ok(())
            }
        }
    }

    fn select_tree_file(&mut self) -> Result<()> {
        let Some(change) = self.tree.current().and_then(Entry::change) else {
            return Ok(());
        };
        let position = self.visible.iter().position(|&index| index == change);
        if self.selected_file != position {
            self.selected_file = position;
            self.load_preview()?;
        }
        Ok(())
    }

    fn open_tree_entry(&mut self, on_expanded: ExpandedDirectory) -> Result<()> {
        let Some(kind) = self.tree.current().map(|entry| entry.kind) else {
            return Ok(());
        };
        match kind {
            EntryKind::File(_) => {
                self.select_tree_file()?;
                self.focus = Focus::Diff;
            }
            EntryKind::Directory { collapsed: true } => {
                self.tree.expand();
                self.sync_tree(TreeCursor::KeepCurrent);
            }
            EntryKind::Directory { collapsed: false } => match on_expanded {
                ExpandedDirectory::Collapse => self.collapse_tree_entry(),
                ExpandedDirectory::Descend => {
                    self.tree.move_by(1);
                    self.select_tree_file()?;
                }
            },
        }
        Ok(())
    }

    fn collapse_tree_entry(&mut self) {
        self.tree.collapse_or_parent();
        self.sync_tree(TreeCursor::KeepCurrent);
    }

    pub fn max_scroll(&self) -> usize {
        self.display.rows.len().saturating_sub(self.page_height)
    }

    pub fn layout_diff(&mut self, width: u16, height: u16) {
        self.diff_width = width;
        let line = self.display.line_at_row(self.scroll);
        self.page_height = usize::from(height.saturating_sub(2)).max(1);
        if self.display.layout(width) {
            self.scroll = self.display.row_of_line(line);
        }
        self.scroll = self.scroll.min(self.max_scroll());
    }

    fn jump_hunk(&mut self, direction: HunkDirection) {
        self.display.layout(self.diff_width);
        let mut hunk_rows = self
            .display
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.starts_hunk)
            .map(|(index, _)| index);
        let target = match direction {
            HunkDirection::Next => hunk_rows.find(|&row| row > self.scroll),
            HunkDirection::Previous => hunk_rows.rfind(|&row| row < self.scroll),
        };
        if let Some(target) = target {
            self.scroll = target.min(self.max_scroll());
        }
        self.focus = Focus::Diff;
    }

    fn switch_mode(&mut self, mode: Mode) -> Result<()> {
        let snapshot = self.repo.snapshot(&mode)?;
        let keep = self.selected().cloned();
        if mode.review_key() != self.mode.review_key() {
            self.reviews.clear();
        }
        self.snapshot = snapshot;
        self.branch_base = branch_base_of(&mode).unwrap_or(self.branch_base);
        self.mode = mode;
        self.refresh_error = None;
        self.refilter_keeping(keep.as_ref())
    }

    /// 브랜치 비교 중이면 같은 두 브랜치를 다른 기준으로 다시 읽고, 아니면 다음 선택에 쓸 기준만 바꾼다.
    fn toggle_branch_base(&mut self) -> Result<()> {
        let base = self.branch_base.toggled();
        if let Mode::Branches { from, to, .. } = &self.mode {
            self.switch_mode(Mode::Branches {
                from: from.clone(),
                to: to.clone(),
                base,
            })?;
        }
        self.branch_base = base;
        self.notice = Some(format!("브랜치 비교: {}", base.label()));
        Ok(())
    }

    pub fn set_context(&mut self, context: ContextLines) {
        if self.context == context {
            return;
        }
        self.context = context;
        self.reload();
    }

    /// 파일 목록에서는 커서가 놓인 항목, 코드 화면에서는 보고 있는 파일의 저장소 기준 경로.
    fn focused_path(&self) -> Option<String> {
        let path = match self.focus {
            Focus::Files => &self.tree.current()?.path,
            Focus::Diff => &self.selected()?.path,
        };
        Some(path.to_string_lossy().into_owned())
    }

    fn copy_path(&mut self) {
        let Some(path) = self.focused_path() else {
            self.notice = Some("복사할 경로가 없습니다".into());
            return;
        };
        match clipboard::copy(&path) {
            Ok(()) => self.notice = Some(format!("경로 복사됨: {}", escape_controls(&path))),
            Err(reason) => {
                self.error = Some(format!(
                    "경로를 복사할 수 없습니다: {}",
                    escape_controls(&reason)
                ));
            }
        }
    }

    fn reload(&mut self) {
        self.invalidate_pending_refresh();
        let request = self.refresh_request();
        let update = request.read(&self.repo);
        self.apply_refresh(request, update);
    }
}

fn branch_base_of(mode: &Mode) -> Option<BranchBase> {
    match mode {
        Mode::Branches { base, .. } => Some(*base),
        _ => None,
    }
}

fn find_same_line(patch: &[DiffLine], line: &DiffLine) -> Option<usize> {
    patch
        .iter()
        .position(|candidate| candidate == line)
        .or_else(|| {
            let old = line.old?;
            patch
                .iter()
                .position(|candidate| candidate.kind == line.kind && candidate.old == Some(old))
        })
        .or_else(|| {
            let new = line.new?;
            patch
                .iter()
                .position(|candidate| candidate.kind == line.kind && candidate.new == Some(new))
        })
}
