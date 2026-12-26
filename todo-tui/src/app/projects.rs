use super::{App, PROJECT_LIMIT, rotate, wrap_index};
use crate::domain::{self, Project, ProjectId};
use crate::error::{Error, Result};
use crate::tree;

pub(super) fn project_limit_message() -> String {
    format!("프로젝트는 최대 {PROJECT_LIMIT}개까지예요")
}

impl App {
    pub(super) fn active_project_index(&self) -> usize {
        self.projects
            .iter()
            .position(|project| project.id == self.active_project_id)
            .unwrap_or(0)
    }

    pub(super) fn active_project(&self) -> &Project {
        &self.projects[self.active_project_index()]
    }

    pub(super) fn has_room_for_project(&self) -> bool {
        self.projects.len() < PROJECT_LIMIT
    }

    fn neighbor_project(&self, delta: isize) -> Option<&Project> {
        let len = self.projects.len();
        if len < 2 {
            return None;
        }
        self.projects
            .get(wrap_index(self.active_project_index(), delta, len))
    }

    pub(super) fn select_project(&mut self, index: usize) -> Result<()> {
        let Some(project) = self.projects.get(index) else {
            self.status = format!("{}번 프로젝트가 없어요", index + 1);
            return Ok(());
        };
        self.active_project_id = project.id;
        let name = project.name.clone();
        self.list_state.select(None);
        self.reload()?;
        self.status = format!("프로젝트: {name}");
        Ok(())
    }

    pub(super) fn move_project(&mut self, delta: isize) -> Result<()> {
        let ids: Vec<ProjectId> = self.projects.iter().map(|project| project.id).collect();
        let Some(order) = rotate(&ids, self.active_project_id, delta) else {
            self.status = "프로젝트가 하나뿐이에요".into();
            return Ok(());
        };

        self.push_undo()?;
        self.store.set_project_positions(&order)?;
        self.reload()?;
        self.status = "탭 순서 이동됨".into();
        Ok(())
    }

    pub(super) fn move_to_project(&mut self, delta: isize) -> Result<()> {
        let Some(target) = self.neighbor_project(delta) else {
            self.status = "보낼 다른 프로젝트가 없어요".into();
            return Ok(());
        };
        let (target_id, target_name) = (target.id, target.name.clone());
        let Some(id) = self.selected_id() else {
            return Ok(());
        };
        let subtree = tree::subtree_ids(&self.todos, id);

        self.push_undo()?;
        self.store.move_to_project(id, &subtree, target_id)?;
        self.reload()?;
        self.status = format!("'{target_name}' 프로젝트로 보냄 (u 되돌리기)");
        Ok(())
    }

    pub(super) fn delete_project(&mut self) -> Result<()> {
        if self.projects.len() <= 1 {
            self.status = "마지막 프로젝트는 삭제할 수 없어요".into();
            return Ok(());
        }
        let name = self.active_project().name.clone();
        self.push_undo()?;
        self.store.delete_project(self.active_project_id)?;
        self.reload()?;
        self.status = format!("프로젝트 '{name}' 삭제됨 (u 되돌리기)");
        Ok(())
    }

    pub(super) fn commit_new_project(&mut self, name: &str) -> Result<()> {
        let name = domain::project_name(name)?;
        if !self.has_room_for_project() {
            return Err(Error::Invalid(project_limit_message()));
        }
        self.push_undo()?;
        self.active_project_id = self.store.add_project(name)?;
        self.list_state.select(None);
        self.reload()?;
        self.status = format!("프로젝트 '{name}' 추가됨");
        Ok(())
    }

    pub(super) fn commit_rename_project(&mut self, id: ProjectId, name: &str) -> Result<()> {
        let name = domain::project_name(name)?;
        self.push_undo()?;
        self.store.rename_project(id, name)?;
        self.reload()?;
        self.status = "프로젝트 이름 변경됨".into();
        Ok(())
    }
}
