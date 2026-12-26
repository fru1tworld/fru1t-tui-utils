use std::collections::HashMap;

use tui_kit::search::SearchQuery;

use crate::domain::{Todo, TodoId};

/// Rows left after the search query and the hide-done switch, with the counts the UI reports.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct FilteredRows {
    /// Indices into the to-do list, in list order.
    pub(crate) visible: Vec<usize>,
    /// Top-level to-dos that the hide-done switch keeps, whatever the search query is.
    pub(crate) top_level_count: usize,
    pub(crate) hidden_done_count: usize,
    /// To-dos whose own text matches the search query.
    pub(crate) match_count: usize,
}

/// Picks the rows to show from `todos`, which must list every parent before its children.
///
/// - Hiding done to-dos keeps a done one only while something under it is still open.
/// - A search keeps the matching to-dos and their ancestors, and ignores collapsed parents.
/// - Without a search, anything under a collapsed parent stays hidden.
pub(crate) fn filter_rows(todos: &[Todo], query: &SearchQuery, hide_done: bool) -> FilteredRows {
    let parent_index = parent_indices(todos);
    let survives_hiding = survives_hiding(todos, &parent_index, hide_done);
    let matches: Vec<bool> = todos
        .iter()
        .zip(&survives_hiding)
        .map(|(todo, &survives)| survives && query.matches(&todo.text))
        .collect();
    let leads_to_match = spread_to_ancestors(&matches, &parent_index);
    let under_collapsed = under_collapsed(todos, &parent_index);

    let is_visible = |index: usize| {
        if query.is_empty() {
            survives_hiding[index] && !under_collapsed[index]
        } else {
            leads_to_match[index]
        }
    };
    FilteredRows {
        visible: (0..todos.len())
            .filter(|&index| is_visible(index))
            .collect(),
        top_level_count: (0..todos.len())
            .filter(|&index| parent_index[index].is_none() && survives_hiding[index])
            .count(),
        hidden_done_count: survives_hiding
            .iter()
            .filter(|&&survives| !survives)
            .count(),
        match_count: matches.iter().filter(|&&matched| matched).count(),
    }
}

fn parent_indices(todos: &[Todo]) -> Vec<Option<usize>> {
    let index_of: HashMap<TodoId, usize> = todos
        .iter()
        .enumerate()
        .map(|(index, todo)| (todo.id, index))
        .collect();
    todos
        .iter()
        .map(|todo| {
            todo.parent_id
                .and_then(|parent| index_of.get(&parent).copied())
        })
        .collect()
}

/// Marks every flagged entry and all of its ancestors.
fn spread_to_ancestors(flags: &[bool], parent_index: &[Option<usize>]) -> Vec<bool> {
    let mut spread = flags.to_vec();
    // Children come after their parents, so walking backwards settles a child before its parent.
    for index in (0..spread.len()).rev() {
        if let Some(parent) = parent_index[index].filter(|_| spread[index]) {
            spread[parent] = true;
        }
    }
    spread
}

fn survives_hiding(todos: &[Todo], parent_index: &[Option<usize>], hide_done: bool) -> Vec<bool> {
    if !hide_done {
        return vec![true; todos.len()];
    }
    let open: Vec<bool> = todos.iter().map(|todo| !todo.done).collect();
    spread_to_ancestors(&open, parent_index)
}

fn under_collapsed(todos: &[Todo], parent_index: &[Option<usize>]) -> Vec<bool> {
    let mut hidden = vec![false; todos.len()];
    for index in 0..todos.len() {
        if let Some(parent) = parent_index[index] {
            hidden[index] = todos[parent].collapsed || hidden[parent];
        }
    }
    hidden
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ProjectId;

    fn todo(id: i64, parent: Option<i64>, text: &str, done: bool) -> Todo {
        Todo {
            id: TodoId(id),
            text: text.into(),
            created_at: 0,
            done,
            parent_id: parent.map(TodoId),
            collapsed: false,
            position: id,
            project_id: ProjectId(1),
        }
    }

    fn query(text: &str) -> SearchQuery {
        let mut query = SearchQuery::new();
        query.set(text);
        query
    }

    fn visible_texts<'a>(todos: &'a [Todo], rows: &FilteredRows) -> Vec<&'a str> {
        rows.visible
            .iter()
            .map(|&index| todos[index].text.as_str())
            .collect()
    }

    /// 이사 ─ 예약(완료) ─ 견적(완료)
    ///      └ 전입신고
    /// 운동(완료)
    fn sample() -> Vec<Todo> {
        vec![
            todo(1, None, "이사", false),
            todo(2, Some(1), "예약", true),
            todo(3, Some(2), "견적", true),
            todo(4, Some(1), "전입신고", false),
            todo(5, None, "운동", true),
        ]
    }

    #[test]
    fn without_filters_every_row_is_visible() {
        let todos = sample();
        let rows = filter_rows(&todos, &SearchQuery::new(), false);
        assert_eq!(rows.visible, [0, 1, 2, 3, 4]);
        assert_eq!(rows.top_level_count, 2);
        assert_eq!(rows.hidden_done_count, 0);
    }

    #[test]
    fn collapsed_parent_hides_its_whole_subtree() {
        let mut todos = sample();
        todos[0].collapsed = true;
        let rows = filter_rows(&todos, &SearchQuery::new(), false);
        assert_eq!(visible_texts(&todos, &rows), ["이사", "운동"]);
    }

    #[test]
    fn search_keeps_matches_with_their_ancestors() {
        let todos = sample();
        let rows = filter_rows(&todos, &query("견적"), false);
        assert_eq!(visible_texts(&todos, &rows), ["이사", "예약", "견적"]);
        assert_eq!(rows.match_count, 1);
        assert_eq!(rows.top_level_count, 2);
    }

    #[test]
    fn search_shows_matches_under_collapsed_parents() {
        let mut todos = sample();
        todos[0].collapsed = true;
        todos[1].collapsed = true;
        let rows = filter_rows(&todos, &query("견적"), false);
        assert_eq!(visible_texts(&todos, &rows), ["이사", "예약", "견적"]);
    }

    #[test]
    fn search_ignores_letter_case_and_drops_unrelated_rows() {
        let todos = vec![
            todo(1, None, "Fix README", false),
            todo(2, None, "장보기", false),
        ];
        let rows = filter_rows(&todos, &query("readme"), false);
        assert_eq!(visible_texts(&todos, &rows), ["Fix README"]);

        let rows = filter_rows(&todos, &query("없는 말"), false);
        assert!(rows.visible.is_empty());
        assert_eq!(rows.match_count, 0);
    }

    #[test]
    fn hiding_done_drops_done_subtrees_but_keeps_open_parents() {
        let todos = sample();
        let rows = filter_rows(&todos, &SearchQuery::new(), true);
        assert_eq!(visible_texts(&todos, &rows), ["이사", "전입신고"]);
        assert_eq!(rows.top_level_count, 1);
        assert_eq!(rows.hidden_done_count, 3);
    }

    #[test]
    fn hiding_done_keeps_a_done_parent_that_still_has_open_work() {
        let todos = vec![
            todo(1, None, "부모", true),
            todo(2, Some(1), "끝난 자식", true),
            todo(3, Some(1), "남은 자식", false),
        ];
        let rows = filter_rows(&todos, &SearchQuery::new(), true);
        assert_eq!(visible_texts(&todos, &rows), ["부모", "남은 자식"]);
        assert_eq!(rows.hidden_done_count, 1);
    }

    #[test]
    fn search_does_not_bring_back_hidden_done_matches() {
        let todos = sample();
        let rows = filter_rows(&todos, &query("견적"), true);
        assert!(rows.visible.is_empty());
        assert_eq!(rows.match_count, 0);

        let rows = filter_rows(&todos, &query("전입"), true);
        assert_eq!(visible_texts(&todos, &rows), ["이사", "전입신고"]);
        assert_eq!(rows.match_count, 1);
        assert_eq!(rows.hidden_done_count, 3);
    }
}
