use std::{collections::HashMap, path::PathBuf};

use anyhow::Result;

use super::{App, Focus};
use crate::{file_tree::Entry, git::ChangeIndex};

/// 리뷰 완료 표시를 나누는 단위: 저장소와 비교 대상.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewScope {
    pub repo: String,
    pub comparison: String,
}

/// 저장소에 반영할 표시 변경. `content_id`가 없으면 표시를 지운다.
#[derive(Debug, PartialEq, Eq)]
pub struct ReviewChange {
    pub path: PathBuf,
    pub content_id: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReviewDirection {
    Next,
    Previous,
}

/// 경로별로 리뷰한 시점의 내용 식별자. 지금 식별자와 같을 때만 리뷰 완료로 본다.
#[derive(Default)]
pub(super) struct Reviews {
    marks: HashMap<PathBuf, String>,
    unsaved: Option<ReviewChange>,
}

impl Reviews {
    pub(super) fn clear(&mut self) {
        self.marks.clear();
    }
}

impl App {
    pub fn review_scope(&self) -> ReviewScope {
        ReviewScope {
            repo: self.repo.root.to_string_lossy().into_owned(),
            comparison: self.mode.review_key(),
        }
    }

    pub fn load_reviews(&mut self, marks: HashMap<PathBuf, String>) {
        self.reviews.marks = marks;
    }

    pub fn take_review_change(&mut self) -> Option<ReviewChange> {
        self.reviews.unsaved.take()
    }

    pub fn is_reviewed(&self, index: ChangeIndex) -> bool {
        let reviewed_id = self.reviews.marks.get(&self.snapshot.change(index).path);
        reviewed_id.is_some() && reviewed_id == self.snapshot.content_ids.get(index.0)
    }

    /// 화면에 보이는 파일 가운데 리뷰한 수와 전체 수.
    pub fn review_progress(&self) -> (usize, usize) {
        let reviewed = self
            .visible
            .iter()
            .filter(|&&index| self.is_reviewed(index))
            .count();
        (reviewed, self.visible.len())
    }

    fn focused_change(&self) -> Option<ChangeIndex> {
        match self.focus {
            Focus::Files => self.tree.current().and_then(Entry::change),
            Focus::Diff => self.visible.get(self.selected_file?).copied(),
        }
    }

    pub(super) fn toggle_reviewed(&mut self) {
        let Some(index) = self.focused_change() else {
            self.notice = Some("리뷰 완료는 파일에만 표시할 수 있습니다".into());
            return;
        };
        let Some(current_id) = self.snapshot.content_ids.get(index.0) else {
            return;
        };
        let path = self.snapshot.change(index).path.clone();
        let content_id = (!self.is_reviewed(index)).then(|| current_id.clone());
        match &content_id {
            Some(id) => self.reviews.marks.insert(path.clone(), id.clone()),
            None => self.reviews.marks.remove(&path),
        };
        self.reviews.unsaved = Some(ReviewChange { path, content_id });
    }

    /// 선택한 파일 다음부터 목록을 한 바퀴 돌며 리뷰하지 않은 파일을 찾는다.
    pub(super) fn jump_unreviewed(&mut self, direction: ReviewDirection) -> Result<()> {
        let count = self.visible.len();
        let start = self.selected_file.unwrap_or(0);
        let target = (1..=count)
            .map(|offset| match direction {
                ReviewDirection::Next => (start + offset) % count,
                ReviewDirection::Previous => (start + count - offset) % count,
            })
            .find(|&position| !self.is_reviewed(self.visible[position]));
        let Some(position) = target else {
            self.notice = Some("리뷰하지 않은 파일이 없습니다".into());
            return Ok(());
        };
        self.select_file(position)
    }
}
