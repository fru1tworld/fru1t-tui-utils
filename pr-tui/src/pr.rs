//! 내가 연 PR 한 건과, 목록에서 볼 범위.

const ALL_SCOPE_LABEL: &str = "전체";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PullRequest {
    pub url: String,
    pub number: u64,
    pub title: String,
    pub repository: Repository,
    pub stack: Option<Stack>,
    /// 나와 봇을 뺀 사람이 단 코멘트 수. 일반 코멘트, 리뷰 본문, 리뷰 스레드 코멘트를 모두 센다.
    pub human_comments: usize,
    pub commenters: Vec<String>,
    /// 사람이 코멘트를 단 리뷰 스레드 중 아직 해결되지 않은 수.
    pub open_threads: usize,
    /// 이 PR이 언급한 PR과 이슈.
    pub mentions: Vec<Reference>,
    /// 이 PR을 언급한 PR과 이슈.
    pub mentioned_by: Vec<Reference>,
}

impl PullRequest {
    /// 언급한 곳 다음에 언급된 곳이 이어진다. 상세 패널에 나열하는 순서다.
    pub(crate) fn references(&self) -> impl Iterator<Item = &Reference> {
        self.mentions.iter().chain(&self.mentioned_by)
    }

    pub(crate) fn reference_count(&self) -> usize {
        self.mentions.len() + self.mentioned_by.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Repository {
    pub owner: String,
    pub name: String,
}

impl Repository {
    pub(crate) fn from_name_with_owner(name_with_owner: &str) -> Self {
        let (owner, name) = name_with_owner
            .split_once('/')
            .unwrap_or(("", name_with_owner));
        Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        }
    }

    pub(crate) fn name_with_owner(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    fn is_same(&self, other: &Self) -> bool {
        same_login(&self.owner, &other.owner) && same_login(&self.name, &other.name)
    }
}

/// 같은 레포의 내 다른 열린 PR 위에 쌓인 PR의 위치.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stack {
    /// 맨 아래를 1로 센 위치.
    pub position: usize,
    pub size: usize,
    /// 바로 아래 PR 번호. 맨 아래 PR이면 없다.
    pub parent: Option<u64>,
}

/// PR이 언급하거나 PR을 언급한 PR 또는 이슈.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reference {
    pub repository: Repository,
    pub number: u64,
    pub url: String,
    /// 본문 표기에서만 알아낸 대상은 제목을 모른다.
    pub title: Option<String>,
    pub state: ReferenceState,
}

impl Reference {
    pub(crate) fn is_same_target(&self, other: &Self) -> bool {
        self.points_at(&other.repository, other.number)
    }

    pub(crate) fn points_at(&self, repository: &Repository, number: u64) -> bool {
        self.number == number && self.repository.is_same(repository)
    }

    /// `owner/name#번호`.
    pub(crate) fn short_name(&self) -> String {
        format!("{}#{}", self.repository.name_with_owner(), self.number)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReferenceState {
    /// 내가 연 열린 PR이라 목록에서 바로 고를 수 있다.
    Mine,
    Open,
    Closed,
    Merged,
    /// 본문 표기에서만 알아낸 대상.
    Unknown,
}

/// 목록에 보여 줄 PR의 범위.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scope {
    All,
    Organization(String),
    Repository(Repository),
}

impl Scope {
    pub(crate) fn contains(&self, repository: &Repository) -> bool {
        match self {
            Self::All => true,
            Self::Organization(organization) => same_login(&repository.owner, organization),
            Self::Repository(scoped) => scoped.is_same(repository),
        }
    }

    /// 조직 범위에서는 조직 이름이 제목 줄에 이미 드러나므로 레포 이름만 보여 준다.
    pub(crate) fn repository_label(&self, repository: &Repository) -> String {
        match self {
            Self::Organization(_) => repository.name.clone(),
            Self::All | Self::Repository(_) => repository.name_with_owner(),
        }
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Self::All => ALL_SCOPE_LABEL.to_owned(),
            Self::Organization(organization) => format!("조직 {organization}"),
            Self::Repository(repository) => format!("레포 {}", repository.name_with_owner()),
        }
    }
}

/// GitHub 계정과 레포 이름은 대소문자를 구분하지 않는다.
pub(crate) fn same_login(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository(name_with_owner: &str) -> Repository {
        Repository::from_name_with_owner(name_with_owner)
    }

    #[test]
    fn the_all_scope_holds_every_repository_and_shows_the_owner() {
        let personal = repository("octocat/hello-world");

        assert!(Scope::All.contains(&personal));
        assert!(Scope::All.contains(&repository("acme/api")));
        assert_eq!(
            Scope::All.repository_label(&personal),
            "octocat/hello-world"
        );
        assert_eq!(Scope::All.label(), "전체");
    }

    #[test]
    fn an_organization_scope_holds_its_repositories_and_hides_the_owner() {
        let scope = Scope::Organization("acme".into());

        assert!(scope.contains(&repository("acme/api")));
        assert!(scope.contains(&repository("Acme/web")));
        assert!(!scope.contains(&repository("acme-global/recon")));
        assert_eq!(scope.repository_label(&repository("acme/api")), "api");
        assert_eq!(scope.label(), "조직 acme");
    }

    #[test]
    fn a_repository_scope_holds_only_that_repository() {
        let scope = Scope::Repository(repository("acme/api"));

        assert!(scope.contains(&repository("acme/api")));
        assert!(scope.contains(&repository("ACME/Api")));
        assert!(!scope.contains(&repository("acme/web")));
        assert!(!scope.contains(&repository("octocat/api")));
        assert_eq!(scope.repository_label(&repository("acme/api")), "acme/api");
        assert_eq!(scope.label(), "레포 acme/api");
    }
}
