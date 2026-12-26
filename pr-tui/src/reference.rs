//! PR 본문에서 다른 PR과 이슈를 가리키는 표기를 뽑는다.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::pr::{Reference, ReferenceState, Repository};

/// GitHub이 링크로 바꾸지 않는 곳: 코드 블록, 인라인 코드, HTML 주석.
static UNLINKED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)```.*?(?:```|\z)|~~~.*?(?:~~~|\z)|<!--.*?(?:-->|\z)|`[^`\n]*`")
        .expect("고정된 정규식")
});

/// PR·이슈 주소이거나, 영문 낱말 중간이 아닌 곳에서 시작하는 `#번호`, `owner/name#번호`.
/// 한글 조사는 번호에 바로 붙여 쓰므로 낱말 경계는 ASCII 기준으로만 본다.
static MENTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"https://github\.com/(?P<url_owner>[A-Za-z0-9-]+)/(?P<url_name>[A-Za-z0-9_.-]+)",
        r"/(?P<kind>pull|issues)/(?P<url_number>[0-9]+)",
        r"|(?:^|[^A-Za-z0-9_/#&.-])(?:(?P<owner>[A-Za-z0-9-]+)/(?P<name>[A-Za-z0-9_.-]+))?#(?P<number>[0-9]+)(?-u:\b)",
    ))
    .expect("고정된 정규식")
});

/// 번호만으로는 PR인지 이슈인지 알 수 없을 때 쓰는 주소. GitHub이 PR이면 PR 주소로 넘긴다.
const UNKNOWN_KIND_PATH: &str = "issues";

/// `repository`의 `number`번 PR 본문이 언급하는 대상. 자기 자신과 중복은 뺀다.
pub(crate) fn mentions_in(body: &str, repository: &Repository, number: u64) -> Vec<Reference> {
    let linked = UNLINKED.replace_all(body, " ");
    let mut mentions: Vec<Reference> = Vec::new();
    for captures in MENTION.captures_iter(&linked) {
        let Some(mention) = mention_from(&captures, repository) else {
            continue;
        };
        let is_known = mention.points_at(repository, number)
            || mentions.iter().any(|known| known.is_same_target(&mention));
        if !is_known {
            mentions.push(mention);
        }
    }
    mentions
}

/// 번호가 너무 커서 읽을 수 없으면 없다.
fn mention_from(captures: &Captures, own: &Repository) -> Option<Reference> {
    let group = |name| captures.name(name).map(|found| found.as_str());
    let number = group("url_number").or(group("number"))?.parse().ok()?;
    let repository = match (
        group("url_owner").or(group("owner")),
        group("url_name").or(group("name")),
    ) {
        (Some(owner), Some(name)) => Repository {
            owner: owner.to_owned(),
            name: name.to_owned(),
        },
        _ => own.clone(),
    };
    let kind = group("kind").unwrap_or(UNKNOWN_KIND_PATH);
    Some(Reference {
        url: format!(
            "https://github.com/{}/{kind}/{number}",
            repository.name_with_owner()
        ),
        repository,
        number,
        title: None,
        state: ReferenceState::Unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short_names(body: &str) -> Vec<String> {
        let own = Repository::from_name_with_owner("acme/api");
        mentions_in(body, &own, 12)
            .iter()
            .map(Reference::short_name)
            .collect()
    }

    #[test]
    fn finds_addresses_numbers_and_qualified_numbers() {
        let body = "선행 작업: https://github.com/acme/web/pull/3\n\
                    관련 이슈 https://github.com/octocat/hello-world/issues/40#issuecomment-1 와 #7,\
                    그리고 (acme/infra#21).";

        assert_eq!(
            short_names(body),
            [
                "acme/web#3",
                "octocat/hello-world#40",
                "acme/api#7",
                "acme/infra#21"
            ]
        );
    }

    #[test]
    fn addresses_keep_their_kind_and_bare_numbers_use_the_issue_path() {
        let own = Repository::from_name_with_owner("acme/api");

        let mentions = mentions_in("https://github.com/acme/web/pull/3 #7", &own, 12);

        assert_eq!(mentions[0].url, "https://github.com/acme/web/pull/3");
        assert_eq!(mentions[1].url, "https://github.com/acme/api/issues/7");
        assert_eq!(mentions[1].title, None);
        assert_eq!(mentions[1].state, ReferenceState::Unknown);
    }

    #[test]
    fn code_and_comments_are_skipped() {
        let body = "```sh\ngh pr view #1\n```\n`#2` 는 예시\n<!-- closes #3 -->\n~~~\n#4\n~~~\n진짜는 #5\n```\n닫히지 않은 블록 #6";

        assert_eq!(short_names(body), ["acme/api#5"]);
    }

    #[test]
    fn the_pull_request_itself_and_repeats_are_left_out() {
        let body = "#12 acme/api#12 https://github.com/Acme/API/pull/12 #7 acme/api#7 #7";

        assert_eq!(short_names(body), ["acme/api#7"]);
    }

    #[test]
    fn hangul_may_touch_the_number() {
        assert_eq!(
            short_names("이슈#7에서 이어지고 acme/web#3과 같이 나가요"),
            ["acme/api#7", "acme/web#3"]
        );
    }

    #[test]
    fn numbers_inside_words_anchors_and_entities_are_not_mentions() {
        let body =
            "color#123 https://example.com/page#45 &#39; a/b/c#6 #8abc #99999999999999999999999";

        assert!(short_names(body).is_empty(), "{:?}", short_names(body));
    }
}
