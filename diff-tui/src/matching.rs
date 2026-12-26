use std::{ops::Range, time::Instant};

use similar::{Algorithm, DiffTag, capture_diff_slices_deadline, get_diff_ratio};
use unicode_segmentation::UnicodeSegmentation;

use crate::wrap::lexeme_ranges;

const MAX_ALIGNMENT_CELLS: usize = 4096;
const MIN_PAIR_SIMILARITY: f32 = 0.5;

pub fn changed_words(
    before: &str,
    after: &str,
    deadline: Instant,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let old_ranges = lexeme_ranges(before);
    let new_ranges = lexeme_ranges(after);
    let old = slices(before, &old_ranges);
    let new = slices(after, &new_ranges);
    let byte_span = |ranges: &[Range<usize>], lexemes: Range<usize>| {
        ranges[lexemes.start].start..ranges[lexemes.end - 1].end
    };
    let mut removed = Vec::new();
    let mut added = Vec::new();
    for op in capture_diff_slices_deadline(Algorithm::Myers, &old, &new, Some(deadline)) {
        let (tag, old_lexemes, new_lexemes) = op.as_tag_tuple();
        if tag == DiffTag::Equal {
            continue;
        }
        if !old_lexemes.is_empty() {
            removed.push(byte_span(&old_ranges, old_lexemes));
        }
        if !new_lexemes.is_empty() {
            added.push(byte_span(&new_ranges, new_lexemes));
        }
    }
    (removed, added)
}

fn slices<'a>(text: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
    ranges.iter().map(|range| &text[range.clone()]).collect()
}

type LinePair = (Option<usize>, Option<usize>);

pub fn align_lines(before: &[&str], after: &[&str], deadline: Instant) -> Vec<LinePair> {
    let positional = || positional_pairs(before.len(), after.len());
    let too_large = before.len().saturating_mul(after.len()) > MAX_ALIGNMENT_CELLS;
    let single_replacement = before.len() == 1 && after.len() == 1;
    if before.is_empty()
        || after.is_empty()
        || single_replacement
        || too_large
        || Instant::now() >= deadline
    {
        return positional();
    }
    match AlignmentTable::fill(before, after, deadline) {
        Some(table) => table.pairs(),
        None => positional(),
    }
}

/// `(i, j)` 칸은 `before[i..]`와 `after[j..]`를 맞췄을 때의 최고 점수를 담는다.
struct AlignmentTable {
    before: usize,
    after: usize,
    scores: Vec<f32>,
    pair_here: Vec<bool>,
}

impl AlignmentTable {
    fn fill(before: &[&str], after: &[&str], deadline: Instant) -> Option<Self> {
        let old: Vec<_> = before
            .iter()
            .map(|line| significant_graphemes(line))
            .collect();
        let new: Vec<_> = after
            .iter()
            .map(|line| significant_graphemes(line))
            .collect();
        let cells = (before.len() + 1) * (after.len() + 1);
        let mut table = Self {
            before: before.len(),
            after: after.len(),
            scores: vec![0.0; cells],
            pair_here: vec![false; cells],
        };
        for i in (0..before.len()).rev() {
            for j in (0..after.len()).rev() {
                if Instant::now() >= deadline {
                    return None;
                }
                let ratio = similarity(&old[i], &new[j], deadline);
                let without_pair = table.score(i + 1, j).max(table.score(i, j + 1));
                let with_pair = ratio * ratio + table.score(i + 1, j + 1);
                let pair = ratio >= MIN_PAIR_SIMILARITY && with_pair >= without_pair;
                let cell = table.cell(i, j);
                table.pair_here[cell] = pair;
                table.scores[cell] = if pair { with_pair } else { without_pair };
            }
        }
        Some(table)
    }

    fn cell(&self, i: usize, j: usize) -> usize {
        i * (self.after + 1) + j
    }

    fn score(&self, i: usize, j: usize) -> f32 {
        self.scores[self.cell(i, j)]
    }

    fn pairs(&self) -> Vec<LinePair> {
        let mut pairs = Vec::new();
        let (mut i, mut j) = (0, 0);
        while i < self.before || j < self.after {
            let both_remain = i < self.before && j < self.after;
            if both_remain && self.pair_here[self.cell(i, j)] {
                pairs.push((Some(i), Some(j)));
                i += 1;
                j += 1;
            } else if i < self.before
                && (j == self.after || self.score(i + 1, j) >= self.score(i, j + 1))
            {
                pairs.push((Some(i), None));
                i += 1;
            } else {
                pairs.push((None, Some(j)));
                j += 1;
            }
        }
        pairs
    }
}

fn positional_pairs(before: usize, after: usize) -> Vec<LinePair> {
    (0..before.max(after))
        .map(|index| {
            (
                (index < before).then_some(index),
                (index < after).then_some(index),
            )
        })
        .collect()
}

fn significant_graphemes(line: &str) -> Vec<&str> {
    line.graphemes(true)
        .filter(|grapheme| !grapheme.chars().all(char::is_whitespace))
        .collect()
}

fn similarity(old: &[&str], new: &[&str], deadline: Instant) -> f32 {
    let ops = capture_diff_slices_deadline(Algorithm::Myers, old, new, Some(deadline));
    get_diff_ratio(&ops, old.len(), new.len())
}
