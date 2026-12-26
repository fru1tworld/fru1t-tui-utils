use tui_kit::undo::UndoHistory;

use super::App;
use crate::db::RestoreOutcome;
use crate::domain::{Project, Todo};
use crate::error::{Error, Result};

const SNAPSHOT_RETRY_LIMIT: usize = 3;

pub(super) struct Snapshot {
    projects: Vec<Project>,
    todos: Vec<Todo>,
    /// `data_version` the snapshot was read at. Only other connections move it, so it still
    /// matches after this app's own writes and restores until something external commits.
    data_version: i64,
}

#[derive(Clone, Copy)]
enum Step {
    Undo,
    Redo,
}

impl Step {
    fn target(self, history: &UndoHistory<Snapshot>) -> Option<&Snapshot> {
        match self {
            Self::Undo => history.latest(),
            Self::Redo => history.latest_redo(),
        }
    }

    /// Moves the applied entry off its stack and keeps `current` for the opposite step.
    fn commit(self, history: &mut UndoHistory<Snapshot>, current: Snapshot) {
        match self {
            Self::Undo => history.undo(current),
            Self::Redo => history.redo(current),
        };
    }

    fn nothing_left(self) -> &'static str {
        match self {
            Self::Undo => "되돌릴 작업이 없어요",
            Self::Redo => "다시 실행할 작업이 없어요",
        }
    }

    fn cancelled(self) -> &'static str {
        match self {
            Self::Undo => "외부 변경이 있어 되돌리기를 취소했어요",
            Self::Redo => "외부 변경이 있어 다시 실행을 취소했어요",
        }
    }

    fn applied(self, history: &UndoHistory<Snapshot>) -> String {
        match self {
            Self::Undo => format!("되돌림 (남은 되돌리기 {}개)", history.len()),
            Self::Redo => format!("다시 실행함 (남은 다시 실행 {}개)", history.redo_len()),
        }
    }
}

impl App {
    /// Reads the whole database, or `None` when other writers kept changing it mid-read.
    fn snapshot(&self) -> Result<Option<Snapshot>> {
        for _ in 0..SNAPSHOT_RETRY_LIMIT {
            let data_version_before = self.store.data_version()?;
            let projects = self.store.list_projects()?;
            let todos = self.store.list_all_todos()?;
            let data_version = self.store.data_version()?;
            if data_version_before == data_version {
                return Ok(Some(Snapshot {
                    projects,
                    todos,
                    data_version,
                }));
            }
        }
        Ok(None)
    }

    pub(super) fn push_undo(&mut self) -> Result<()> {
        let Some(snapshot) = self.snapshot()? else {
            return Err(Error::Invalid(
                "외부 변경이 계속되어 되돌리기 지점을 만들 수 없어요".into(),
            ));
        };
        self.undo_history.remember(snapshot);
        Ok(())
    }

    pub(super) fn undo(&mut self) -> Result<()> {
        self.step_history(Step::Undo)
    }

    pub(super) fn redo(&mut self) -> Result<()> {
        self.step_history(Step::Redo)
    }

    /// Swaps the database with the latest undo or redo snapshot unless another writer touched it.
    fn step_history(&mut self, step: Step) -> Result<()> {
        let Some(target) = step.target(&self.undo_history) else {
            self.status = step.nothing_left().into();
            return Ok(());
        };
        let Some(current) = self.snapshot()? else {
            return self.forget_history(step);
        };
        let outcome = self.store.restore_if_unchanged(
            &target.projects,
            &target.todos,
            target.data_version,
        )?;
        if outcome == RestoreOutcome::ChangedExternally {
            return self.forget_history(step);
        }
        step.commit(&mut self.undo_history, current);
        self.reload()?;
        self.status = step.applied(&self.undo_history);
        Ok(())
    }

    fn forget_history(&mut self, step: Step) -> Result<()> {
        self.undo_history.clear();
        self.reload()?;
        self.status = step.cancelled().into();
        Ok(())
    }
}
