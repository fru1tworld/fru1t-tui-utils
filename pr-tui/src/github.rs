//! `gh`로 내 열린 PR을 가져와 화면에 필요한 값으로 요약한다.

use std::collections::BTreeSet;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::pr::{PullRequest, Reference, ReferenceState, Repository, Stack, same_login};
use crate::reference;

const SEARCH: &str = "author:@me is:pr is:open archived:false";

const QUERY: &str = "
query($q: String!, $endCursor: String) {
  viewer { login }
  search(query: $q, type: ISSUE, first: 25, after: $endCursor) {
    pageInfo { hasNextPage endCursor }
    nodes {
      ... on PullRequest {
        url number title body repository { nameWithOwner }
        baseRefName headRefName headRepository { nameWithOwner }
        comments(first: 100) { nodes { author { __typename login } } }
        reviews(first: 100) { nodes { body author { __typename login } } }
        reviewThreads(first: 50) {
          nodes { isResolved comments(first: 30) { nodes { author { __typename login } } } }
        }
        timelineItems(itemTypes: [CROSS_REFERENCED_EVENT], first: 50) {
          nodes {
            ... on CrossReferencedEvent {
              source {
                ... on PullRequest { url number title state repository { nameWithOwner } }
                ... on Issue { url number title state repository { nameWithOwner } }
              }
            }
          }
        }
      }
    }
  }
}";

/// 브랜치가 서로를 base로 가리켜도 끝나도록 스택은 이 단수까지만 센다.
const MAX_STACK_DEPTH: usize = 20;

/// `bots`는 사람으로 치지 않는 User 타입 계정이다. GitHub App(Bot 타입)은 타입으로 걸러진다.
pub(crate) fn fetch_my_open_pull_requests(bots: &[String]) -> Result<Vec<PullRequest>> {
    let output = Command::new("gh")
        .args(["api", "graphql", "--paginate", "--slurp"])
        .args(["-f", &format!("q={SEARCH}")])
        .args(["-f", &format!("query={QUERY}")])
        .env("GH_PAGER", "cat")
        .output()
        .context("gh를 실행할 수 없습니다. GitHub CLI가 설치돼 있는지 확인해 주세요")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr.lines().find(|line| !line.trim().is_empty());
        bail!(
            "gh api graphql 실패: {}",
            reason.unwrap_or("원인 없음").trim()
        );
    }
    parse(&output.stdout, bots)
}

/// `gh api graphql --paginate --slurp`의 출력(페이지 배열)을 PR 목록으로 바꾼다.
fn parse(json: &[u8], bots: &[String]) -> Result<Vec<PullRequest>> {
    let pages: Vec<Page> =
        serde_json::from_slice(json).context("GitHub 응답을 해석할 수 없습니다")?;
    let viewer = pages
        .first()
        .map(|page| page.data.viewer.login.clone())
        .unwrap_or_default();
    let raw = pages
        .into_iter()
        .flat_map(|page| page.data.search.nodes)
        // PR이 아닌 검색 결과는 빈 객체로 온다.
        .filter(|node| node.get("url").is_some())
        .map(serde_json::from_value)
        .collect::<serde_json::Result<Vec<RawPullRequest>>>()
        .context("GitHub 응답의 PR 항목을 해석할 수 없습니다")?;

    let humans = Humans {
        viewer: &viewer,
        bots,
    };
    let mut pull_requests: Vec<PullRequest> = raw
        .iter()
        .map(|pull_request| summarize(pull_request, &raw, &humans))
        .collect();
    pull_requests.sort_by(|a, b| a.repository.cmp(&b.repository));
    Ok(pull_requests)
}

fn summarize(raw: &RawPullRequest, all: &[RawPullRequest], humans: &Humans) -> PullRequest {
    let commenters: Vec<&str> = raw
        .comments
        .nodes
        .iter()
        .map(|comment| &comment.author)
        .chain(
            raw.reviews
                .nodes
                .iter()
                .filter(|review| !review.body.is_empty())
                .map(|review| &review.author),
        )
        .chain(
            raw.review_threads
                .nodes
                .iter()
                .flat_map(|thread| &thread.comments.nodes)
                .map(|comment| &comment.author),
        )
        .filter_map(|author| humans.login(author))
        .collect();
    let open_threads = raw
        .review_threads
        .nodes
        .iter()
        .filter(|thread| !thread.is_resolved)
        .filter(|thread| {
            thread
                .comments
                .nodes
                .iter()
                .any(|comment| humans.login(&comment.author).is_some())
        })
        .count();

    PullRequest {
        url: raw.url.clone(),
        number: raw.number,
        title: single_line(&raw.title),
        repository: Repository::from_name_with_owner(&raw.repository.name_with_owner),
        stack: stack_of(raw, all),
        human_comments: commenters.len(),
        commenters: commenters
            .iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|login| (*login).to_owned())
            .collect(),
        open_threads,
        mentions: mentions(raw, all),
        mentioned_by: mentioned_by(raw, all),
    }
}

/// 이 PR을 언급한 PR과 이슈. GitHub이 남긴 교차 참조 기록에서 온다.
fn mentioned_by(raw: &RawPullRequest, all: &[RawPullRequest]) -> Vec<Reference> {
    let mut references: Vec<Reference> = Vec::new();
    let sources = raw
        .timeline_items
        .nodes
        .iter()
        .filter_map(|event| event.source.as_ref())
        .filter(|source| source.url != raw.url);
    for source in sources {
        let reference = source.reference(all);
        if !references
            .iter()
            .any(|known| known.is_same_target(&reference))
        {
            references.push(reference);
        }
    }
    references
}

/// 이 PR이 언급한 대상. 내 열린 PR은 그쪽에 남은 교차 참조 기록을 뒤집어 얻고, 나머지는 본문에서 뽑는다.
fn mentions(raw: &RawPullRequest, all: &[RawPullRequest]) -> Vec<Reference> {
    let mut references: Vec<Reference> = all
        .iter()
        .filter(|target| target.url != raw.url && target.is_mentioned_by(&raw.url))
        .map(RawPullRequest::as_my_reference)
        .collect();
    let repository = Repository::from_name_with_owner(&raw.repository.name_with_owner);
    for mention in reference::mentions_in(&raw.body, &repository, raw.number) {
        if references
            .iter()
            .any(|known| known.is_same_target(&mention))
        {
            continue;
        }
        let mine = all
            .iter()
            .map(RawPullRequest::as_my_reference)
            .find(|mine| mine.is_same_target(&mention));
        references.push(mine.unwrap_or(mention));
    }
    references
}

/// 제어 문자가 터미널을 건드리지 않게 공백으로 바꾼다.
fn single_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

struct Humans<'a> {
    viewer: &'a str,
    bots: &'a [String],
}

impl Humans<'_> {
    /// 나와 봇이 아닌 사람이면 로그인을 돌려준다.
    fn login<'a>(&self, author: &'a Option<Author>) -> Option<&'a str> {
        let author = author.as_ref()?;
        let is_human =
            author.kind == "User" && author.login != self.viewer && !self.is_bot(&author.login);
        is_human.then_some(author.login.as_str())
    }

    fn is_bot(&self, login: &str) -> bool {
        self.bots.iter().any(|bot| same_login(bot, login))
    }
}

/// base가 같은 레포에 있는 내 다른 열린 PR의 head면 그 PR 위에 쌓인 것으로 본다.
fn parent_of<'a>(child: &RawPullRequest, all: &'a [RawPullRequest]) -> Option<&'a RawPullRequest> {
    all.iter().find(|candidate| {
        candidate.repository == child.repository
            && candidate.head_repository.as_ref() == Some(&candidate.repository)
            && candidate.head_ref_name == child.base_ref_name
            && candidate.number != child.number
    })
}

fn depth_below(pull_request: &RawPullRequest, all: &[RawPullRequest], limit: usize) -> usize {
    if limit == 0 {
        return 0;
    }
    parent_of(pull_request, all).map_or(0, |parent| 1 + depth_below(parent, all, limit - 1))
}

fn height_above(pull_request: &RawPullRequest, all: &[RawPullRequest], limit: usize) -> usize {
    if limit == 0 {
        return 0;
    }
    all.iter()
        .filter(|candidate| {
            parent_of(candidate, all).is_some_and(|parent| {
                parent.number == pull_request.number && parent.repository == pull_request.repository
            })
        })
        .map(|child| 1 + height_above(child, all, limit - 1))
        .max()
        .unwrap_or(0)
}

fn stack_of(pull_request: &RawPullRequest, all: &[RawPullRequest]) -> Option<Stack> {
    let position = depth_below(pull_request, all, MAX_STACK_DEPTH) + 1;
    let size = position + height_above(pull_request, all, MAX_STACK_DEPTH);
    (size > 1).then(|| Stack {
        position,
        size,
        parent: parent_of(pull_request, all).map(|parent| parent.number),
    })
}

#[derive(Deserialize)]
struct Page {
    data: PageData,
}

#[derive(Deserialize)]
struct PageData {
    viewer: Viewer,
    search: Search,
}

#[derive(Deserialize)]
struct Viewer {
    login: String,
}

#[derive(Deserialize)]
struct Search {
    nodes: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPullRequest {
    url: String,
    number: u64,
    title: String,
    repository: RepositoryRef,
    base_ref_name: String,
    head_ref_name: String,
    /// 포크가 지워진 PR은 head 레포가 없다.
    head_repository: Option<RepositoryRef>,
    comments: Nodes<Comment>,
    reviews: Nodes<Review>,
    review_threads: Nodes<ReviewThread>,
    body: String,
    timeline_items: Nodes<CrossReference>,
}

impl RawPullRequest {
    fn is_mentioned_by(&self, url: &str) -> bool {
        let mut sources = self.timeline_items.nodes.iter();
        sources.any(|event| {
            event
                .source
                .as_ref()
                .is_some_and(|source| source.url == url)
        })
    }

    fn as_my_reference(&self) -> Reference {
        Reference {
            repository: Repository::from_name_with_owner(&self.repository.name_with_owner),
            number: self.number,
            url: self.url.clone(),
            title: Some(single_line(&self.title)),
            state: ReferenceState::Mine,
        }
    }
}

#[derive(Deserialize)]
struct CrossReference {
    /// 볼 권한이 없는 곳에서 언급하면 출처가 비어 온다.
    #[serde(default)]
    source: Option<Source>,
}

/// 이 PR을 언급한 PR 또는 이슈.
#[derive(Deserialize)]
struct Source {
    url: String,
    number: u64,
    title: String,
    state: SourceState,
    repository: RepositoryRef,
}

impl Source {
    fn reference(&self, mine: &[RawPullRequest]) -> Reference {
        let is_mine = mine.iter().any(|pull_request| pull_request.url == self.url);
        Reference {
            repository: Repository::from_name_with_owner(&self.repository.name_with_owner),
            number: self.number,
            url: self.url.clone(),
            title: Some(single_line(&self.title)),
            state: if is_mine {
                ReferenceState::Mine
            } else {
                self.state.into()
            },
        }
    }
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "UPPERCASE")]
enum SourceState {
    Open,
    Closed,
    Merged,
}

impl From<SourceState> for ReferenceState {
    fn from(state: SourceState) -> Self {
        match state {
            SourceState::Open => Self::Open,
            SourceState::Closed => Self::Closed,
            SourceState::Merged => Self::Merged,
        }
    }
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct RepositoryRef {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
struct Comment {
    /// 탈퇴한 계정의 코멘트는 작성자가 없다.
    author: Option<Author>,
}

#[derive(Deserialize)]
struct Review {
    body: String,
    author: Option<Author>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewThread {
    is_resolved: bool,
    comments: Nodes<Comment>,
}

#[derive(Deserialize)]
struct Author {
    #[serde(rename = "__typename")]
    kind: String,
    login: String,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::config::Config;

    fn author(kind: &str, login: &str) -> Value {
        json!({ "author": { "__typename": kind, "login": login } })
    }

    fn pull_request(repository: &str, number: u64, head: &str, base: &str) -> Value {
        json!({
            "url": format!("https://github.com/{repository}/pull/{number}"),
            "number": number,
            "title": format!("PR {number}"),
            "repository": { "nameWithOwner": repository },
            "baseRefName": base,
            "headRefName": head,
            "headRepository": { "nameWithOwner": repository },
            "comments": { "nodes": [] },
            "reviews": { "nodes": [] },
            "reviewThreads": { "nodes": [] },
            "body": "",
            "timelineItems": { "nodes": [] },
        })
    }

    /// `source`가 언급했다는 교차 참조 기록.
    fn cross_reference(repository: &str, number: u64, state: &str) -> Value {
        json!({ "source": {
            "url": format!("https://github.com/{repository}/pull/{number}"),
            "number": number,
            "title": format!("PR {number}"),
            "state": state,
            "repository": { "nameWithOwner": repository },
        } })
    }

    fn summaries(references: &[Reference]) -> Vec<(String, ReferenceState)> {
        references
            .iter()
            .map(|reference| (reference.short_name(), reference.state))
            .collect()
    }

    fn parse_pages(pages: &[Vec<Value>]) -> Vec<PullRequest> {
        parse_pages_with_bots(pages, &["a-bot".to_owned()])
    }

    fn parse_pages_with_bots(pages: &[Vec<Value>], bots: &[String]) -> Vec<PullRequest> {
        let pages: Vec<Value> = pages
            .iter()
            .map(|nodes| json!({ "data": { "viewer": { "login": "me" }, "search": { "nodes": nodes } } }))
            .collect();
        parse(&serde_json::to_vec(&pages).unwrap(), bots).unwrap()
    }

    fn by_number(pull_requests: &[PullRequest], number: u64) -> &PullRequest {
        pull_requests
            .iter()
            .find(|pull_request| pull_request.number == number)
            .unwrap()
    }

    #[test]
    fn counts_only_comments_from_other_humans() {
        let mut raw = pull_request("org/repo", 1, "feature", "main");
        raw["comments"]["nodes"] = json!([
            author("User", "alice"),
            author("User", "me"),
            author("Bot", "github-actions"),
            author("User", "a-bot"),
            { "author": null },
        ]);
        let mut review_with_body = author("User", "bob");
        review_with_body["body"] = json!("의견 있습니다");
        let mut approval_without_body = author("User", "carol");
        approval_without_body["body"] = json!("");
        raw["reviews"]["nodes"] = json!([review_with_body, approval_without_body]);
        raw["reviewThreads"]["nodes"] = json!([
            { "isResolved": false, "comments": { "nodes": [author("User", "alice")] } },
            { "isResolved": true, "comments": { "nodes": [author("User", "bob")] } },
            { "isResolved": false, "comments": { "nodes": [author("User", "me")] } },
        ]);

        let pull_requests = parse_pages(&[vec![raw]]);

        let pull_request = &pull_requests[0];
        assert_eq!(pull_request.human_comments, 4);
        assert_eq!(pull_request.commenters, ["alice", "bob"]);
        assert_eq!(pull_request.open_threads, 1);
    }

    #[test]
    fn configured_bot_logins_are_left_out_of_the_comment_count() {
        let commented = || {
            let mut raw = pull_request("org/repo", 1, "feature", "main");
            raw["comments"]["nodes"] =
                json!([author("User", "alice"), author("User", "Some-CI-Bot")]);
            raw["reviewThreads"]["nodes"] = json!([
                { "isResolved": false, "comments": { "nodes": [author("User", "some-ci-bot")] } },
            ]);
            raw
        };
        let config = Config::parse("bot_logins = [\"some-ci-bot\"]").unwrap();

        let without_bots = parse_pages_with_bots(&[vec![commented()]], &[]);
        let with_bots = parse_pages_with_bots(&[vec![commented()]], &config.bot_logins);

        assert_eq!(without_bots[0].human_comments, 3);
        assert_eq!(
            without_bots[0].commenters,
            ["Some-CI-Bot", "alice", "some-ci-bot"]
        );
        assert_eq!(without_bots[0].open_threads, 1);
        assert_eq!(with_bots[0].human_comments, 1);
        assert_eq!(with_bots[0].commenters, ["alice"]);
        assert_eq!(with_bots[0].open_threads, 0);
    }

    #[test]
    fn stacked_pull_requests_know_their_position_and_parent() {
        let pull_requests = parse_pages(&[vec![
            pull_request("org/repo", 1, "step-1", "main"),
            pull_request("org/repo", 2, "step-2", "step-1"),
            pull_request("org/repo", 3, "step-3", "step-2"),
            pull_request("org/repo", 4, "alone", "main"),
            pull_request("org/other", 5, "step-1", "step-1"),
        ]]);

        let stack = |number| by_number(&pull_requests, number).stack;
        assert_eq!(
            stack(1),
            Some(Stack {
                position: 1,
                size: 3,
                parent: None
            })
        );
        assert_eq!(
            stack(2),
            Some(Stack {
                position: 2,
                size: 3,
                parent: Some(1)
            })
        );
        assert_eq!(
            stack(3),
            Some(Stack {
                position: 3,
                size: 3,
                parent: Some(2)
            })
        );
        assert_eq!(stack(4), None);
        assert_eq!(stack(5), None);
    }

    #[test]
    fn branches_pointing_at_each_other_still_terminate() {
        let pull_requests = parse_pages(&[vec![
            pull_request("org/repo", 1, "a", "b"),
            pull_request("org/repo", 2, "b", "a"),
        ]]);

        assert_eq!(pull_requests.len(), 2);
        assert!(pull_requests.iter().all(|pr| pr.stack.is_some()));
    }

    #[test]
    fn a_fork_head_is_not_a_stack_parent() {
        let mut from_fork = pull_request("org/repo", 1, "step-1", "main");
        from_fork["headRepository"] = json!({ "nameWithOwner": "me/repo" });
        let mut deleted_fork = pull_request("org/repo", 2, "step-2", "main");
        deleted_fork["headRepository"] = Value::Null;

        let pull_requests = parse_pages(&[vec![
            from_fork,
            deleted_fork,
            pull_request("org/repo", 3, "next", "step-1"),
            pull_request("org/repo", 4, "after", "step-2"),
        ]]);

        assert!(pull_requests.iter().all(|pr| pr.stack.is_none()));
    }

    #[test]
    fn merges_pages_groups_by_repository_and_skips_non_pull_requests() {
        let pull_requests = parse_pages(&[
            vec![pull_request("org/zeta", 1, "a", "main"), json!({})],
            vec![
                pull_request("org/alpha", 2, "b", "main"),
                pull_request("org/zeta", 3, "c", "main"),
            ],
        ]);

        let numbers: Vec<u64> = pull_requests.iter().map(|pr| pr.number).collect();
        assert_eq!(numbers, [2, 1, 3]);
    }

    #[test]
    fn control_characters_in_titles_become_spaces() {
        let mut raw = pull_request("org/repo", 1, "feature", "main");
        raw["title"] = json!("제목\u{1b}[31m\n둘째 줄");

        let pull_requests = parse_pages(&[vec![raw]]);

        assert_eq!(pull_requests[0].title, "제목 [31m 둘째 줄");
    }

    #[test]
    fn cross_references_become_the_places_that_mention_a_pull_request() {
        let mut raw = pull_request("org/repo", 1, "feature", "main");
        let mut escaped = cross_reference("org/web", 9, "MERGED");
        escaped["source"]["title"] = json!("제목\u{1b}[31m");
        raw["timelineItems"]["nodes"] = json!([
            escaped,
            cross_reference("org/web", 9, "MERGED"),
            cross_reference("octocat/hello-world", 4, "CLOSED"),
            cross_reference("octocat/hello-world", 5, "OPEN"),
            cross_reference("org/repo", 1, "OPEN"),
            { "source": null },
            {},
        ]);

        let pull_requests = parse_pages(&[vec![raw]]);

        let mentioned_by = &pull_requests[0].mentioned_by;
        assert_eq!(
            summaries(mentioned_by),
            [
                ("org/web#9".to_owned(), ReferenceState::Merged),
                ("octocat/hello-world#4".to_owned(), ReferenceState::Closed),
                ("octocat/hello-world#5".to_owned(), ReferenceState::Open),
            ]
        );
        assert_eq!(mentioned_by[0].title.as_deref(), Some("제목 [31m"));
        assert_eq!(mentioned_by[0].url, "https://github.com/org/web/pull/9");
        assert!(pull_requests[0].mentions.is_empty());
    }

    #[test]
    fn a_mention_between_my_pull_requests_shows_on_both_sides() {
        let mut target = pull_request("org/repo", 1, "feature", "main");
        target["timelineItems"]["nodes"] = json!([cross_reference("org/web", 2, "OPEN")]);
        let source = pull_request("org/web", 2, "other", "main");

        let pull_requests = parse_pages(&[vec![target, source]]);

        let target = by_number(&pull_requests, 1);
        let source = by_number(&pull_requests, 2);
        assert_eq!(
            summaries(&target.mentioned_by),
            [("org/web#2".to_owned(), ReferenceState::Mine)]
        );
        assert_eq!(
            summaries(&source.mentions),
            [("org/repo#1".to_owned(), ReferenceState::Mine)]
        );
        assert_eq!(source.mentions[0].title.as_deref(), Some("PR 1"));
        assert!(target.mentions.is_empty());
        assert!(source.mentioned_by.is_empty());
    }

    #[test]
    fn the_body_adds_mentions_and_my_pull_requests_are_recognized_once() {
        let mut target = pull_request("org/repo", 1, "feature", "main");
        target["timelineItems"]["nodes"] = json!([cross_reference("org/repo", 2, "OPEN")]);
        let mut source = pull_request("org/repo", 2, "other", "main");
        source["body"] = json!("#1 다음 작업. #3 과 octocat/hello-world#8 참고\n```\n#99\n```");
        let unrecorded = pull_request("org/repo", 3, "third", "main");

        let pull_requests = parse_pages(&[vec![target, source, unrecorded]]);

        assert_eq!(
            summaries(&by_number(&pull_requests, 2).mentions),
            [
                ("org/repo#1".to_owned(), ReferenceState::Mine),
                ("org/repo#3".to_owned(), ReferenceState::Mine),
                ("octocat/hello-world#8".to_owned(), ReferenceState::Unknown),
            ]
        );
    }

    #[test]
    fn a_stack_is_not_a_reference() {
        let pull_requests = parse_pages(&[vec![
            pull_request("org/repo", 1, "step-1", "main"),
            pull_request("org/repo", 2, "step-2", "step-1"),
        ]]);

        assert!(pull_requests.iter().all(|pr| pr.stack.is_some()));
        assert!(pull_requests.iter().all(|pr| pr.reference_count() == 0));
    }

    #[test]
    fn an_empty_result_is_not_an_error() {
        assert!(parse_pages(&[vec![]]).is_empty());
        assert!(parse(b"[]", &[]).unwrap().is_empty());
    }
}
