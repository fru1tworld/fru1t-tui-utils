use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

const OPERATOR_CHARS: &str = "+-*/%=!<>:&|^?~.";

pub(crate) fn lexeme_ranges(text: &str) -> Vec<Range<usize>> {
    let graphemes: Vec<_> = text.grapheme_indices(true).collect();
    let mut ranges = Vec::new();
    let mut cursor = 0;
    while cursor < graphemes.len() {
        let start = cursor;
        cursor = lexeme_end(&graphemes, start);
        let end = graphemes
            .get(cursor)
            .map_or(text.len(), |(offset, _)| *offset);
        ranges.push(graphemes[start].0..end);
    }
    ranges
}

fn lexeme_end(graphemes: &[(usize, &str)], start: usize) -> usize {
    let current = graphemes[start].1;
    if matches!(current, "\"" | "'" | "`") {
        match quoted_literal_end(graphemes, start) {
            Some(end) => end,
            None if current == "'" => start + 1,
            None => graphemes.len(),
        }
    } else if is_whitespace(current) {
        advance_while(graphemes, start + 1, is_whitespace)
    } else if is_digit(current) {
        number_end(graphemes, start)
    } else if is_identifier(current) {
        advance_while(graphemes, start + 1, is_identifier)
    } else if is_operator(current) {
        advance_while(graphemes, start + 1, is_operator)
    } else {
        start + 1
    }
}

fn quoted_literal_end(graphemes: &[(usize, &str)], start: usize) -> Option<usize> {
    let quote = graphemes[start].1;
    let is_quote_at = |index: usize| {
        graphemes
            .get(index)
            .is_some_and(|(_, value)| *value == quote)
    };
    let delimiter = if is_quote_at(start + 1) && is_quote_at(start + 2) {
        3
    } else {
        1
    };
    let mut cursor = start + delimiter;
    while cursor < graphemes.len() {
        if graphemes[cursor].1 == "\\" {
            cursor += 2;
        } else if (0..delimiter).all(|offset| is_quote_at(cursor + offset)) {
            return Some(cursor + delimiter);
        } else {
            cursor += 1;
        }
    }
    None
}

fn number_end(graphemes: &[(usize, &str)], start: usize) -> usize {
    let mut cursor = start + 1;
    while let Some(&(_, next)) = graphemes.get(cursor) {
        let exponent_sign =
            matches!(next, "+" | "-") && matches!(graphemes[cursor - 1].1, "e" | "E" | "p" | "P");
        let decimal_point = next == "."
            && graphemes
                .get(cursor + 1)
                .is_some_and(|(_, after)| is_digit(after));
        if is_identifier(next) || exponent_sign || decimal_point {
            cursor += 1;
        } else {
            break;
        }
    }
    cursor
}

fn advance_while(
    graphemes: &[(usize, &str)],
    mut cursor: usize,
    accepts: fn(&str) -> bool,
) -> usize {
    while graphemes
        .get(cursor)
        .is_some_and(|(_, grapheme)| accepts(grapheme))
    {
        cursor += 1;
    }
    cursor
}

fn is_whitespace(grapheme: &str) -> bool {
    grapheme.chars().all(char::is_whitespace)
}

fn is_digit(grapheme: &str) -> bool {
    grapheme.chars().all(|ch| ch.is_ascii_digit())
}

fn is_identifier(grapheme: &str) -> bool {
    grapheme
        .chars()
        .next()
        .is_some_and(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$')
}

fn is_operator(grapheme: &str) -> bool {
    grapheme.len() == 1 && OPERATOR_CHARS.contains(grapheme)
}
