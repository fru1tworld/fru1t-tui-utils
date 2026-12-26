mod lexer;

use std::ops::Range;

use ratatui::{
    style::{Color, Style},
    text::{Line, Span},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(crate) use self::lexer::lexeme_ranges;

const INDENT_GUIDE_STEP: usize = 4;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum IndentGuides {
    #[default]
    Shown,
    Hidden,
}

impl IndentGuides {
    pub fn toggled(self) -> Self {
        match self {
            Self::Shown => Self::Hidden,
            Self::Hidden => Self::Shown,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Code {
    pub text: String,
    tokens: Vec<Token>,
}

#[derive(Clone, Debug)]
struct Token {
    spans: Vec<Span<'static>>,
    range: Range<usize>,
    width: usize,
    whitespace: bool,
}

impl Code {
    pub fn plain(text: impl Into<String>) -> Self {
        Self::styled(vec![Span::raw(text.into())])
    }

    pub fn styled(spans: Vec<Span<'static>>) -> Self {
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        let mut offset = 0;
        let pieces: Vec<_> = spans
            .iter()
            .map(|span| {
                let range = offset..offset + span.content.len();
                offset = range.end;
                (range, span)
            })
            .collect();
        let tokens = lexeme_ranges(&text)
            .into_iter()
            .map(|range| {
                let start = pieces.partition_point(|(piece, _)| piece.end <= range.start);
                let spans = pieces[start..]
                    .iter()
                    .take_while(|(piece, _)| piece.start < range.end)
                    .map(|(piece, span)| {
                        let start = range.start.max(piece.start) - piece.start;
                        let end = range.end.min(piece.end) - piece.start;
                        Span::styled(span.content[start..end].to_owned(), span.style)
                    })
                    .collect();
                Token {
                    spans,
                    width: text[range.clone()].width(),
                    whitespace: text[range.clone()].chars().all(char::is_whitespace),
                    range,
                }
            })
            .collect();
        Self { text, tokens }
    }

    pub fn indent(&self) -> usize {
        leading_spaces(&self.text)
    }

    pub fn emphasize(&mut self, ranges: &[Range<usize>], style: Style) {
        let mut offset = 0;
        for token in &mut self.tokens {
            let mut spans = Vec::new();
            for span in &token.spans {
                let end = offset + span.content.len();
                let ranges_within_span = ranges
                    .iter()
                    .filter(|range| range.start < end && range.end > offset)
                    .map(|range| range.start.max(offset) - offset..range.end.min(end) - offset);
                push_emphasized(&mut spans, span, ranges_within_span, style);
                offset = end;
            }
            token.spans = spans;
        }
    }

    pub fn wrap_indented(
        &self,
        width: usize,
        trim: usize,
        guides: IndentGuides,
    ) -> Vec<Line<'static>> {
        let trim = trim.min(self.indent());
        let mut remaining_trim = trim;
        let spans = self
            .tokens
            .iter()
            .flat_map(|token| &token.spans)
            .filter_map(|span| {
                let cut = remaining_trim.min(span.content.len());
                remaining_trim -= cut;
                (cut < span.content.len())
                    .then(|| Span::styled(span.content[cut..].to_owned(), span.style))
            })
            .collect();
        let mut rows = Self::styled(spans).wrap(width);
        if guides == IndentGuides::Shown
            && let Some(first) = rows.first_mut()
        {
            draw_indent_guides(first, trim);
        }
        rows
    }

    pub fn wrap(&self, width: usize) -> Vec<Line<'static>> {
        let width = width.max(1);
        let mut lines = Vec::new();
        let mut spans = Vec::new();
        let mut used = 0;
        for token in &self.tokens {
            let fits_on_current_line = used + token.width <= width;
            let fits_on_empty_line = !token.whitespace && token.width <= width;
            if fits_on_current_line {
                spans.extend(token.spans.iter().cloned());
                used += token.width;
            } else if fits_on_empty_line {
                lines.push(Line::from(std::mem::take(&mut spans)));
                spans.extend(token.spans.iter().cloned());
                used = token.width;
            } else {
                for (grapheme, style) in self.styled_graphemes(token) {
                    let cells = grapheme.width();
                    if used > 0 && used + cells > width {
                        lines.push(Line::from(std::mem::take(&mut spans)));
                        used = 0;
                    }
                    spans.push(Span::styled(grapheme.to_owned(), style));
                    used += cells;
                }
            }
        }
        if !spans.is_empty() || lines.is_empty() {
            lines.push(Line::from(spans));
        }
        lines
    }

    fn styled_graphemes<'a>(&'a self, token: &'a Token) -> impl Iterator<Item = (&'a str, Style)> {
        let mut style_index = 0;
        let mut style_end = token.spans[0].content.len();
        self.text[token.range.clone()]
            .grapheme_indices(true)
            .map(move |(offset, grapheme)| {
                while offset >= style_end {
                    style_index += 1;
                    style_end += token.spans[style_index].content.len();
                }
                (grapheme, token.spans[style_index].style)
            })
    }
}

/// `span`을 나눠 `ranges`(span 안의 바이트 범위)에만 `emphasis`를 덧입힌다.
fn push_emphasized(
    spans: &mut Vec<Span<'static>>,
    span: &Span<'static>,
    ranges: impl Iterator<Item = Range<usize>>,
    emphasis: Style,
) {
    let piece = |range: Range<usize>, style| Span::styled(span.content[range].to_owned(), style);
    let mut plain_start = 0;
    for range in ranges {
        let emphasized_start = range.start.max(plain_start);
        if plain_start < emphasized_start {
            spans.push(piece(plain_start..emphasized_start, span.style));
        }
        spans.push(piece(
            emphasized_start..range.end,
            span.style.patch(emphasis),
        ));
        plain_start = range.end;
    }
    if plain_start < span.content.len() {
        spans.push(piece(plain_start..span.content.len(), span.style));
    }
}

fn leading_spaces(text: &str) -> usize {
    text.bytes().take_while(|&byte| byte == b' ').count()
}

fn draw_indent_guides(line: &mut Line<'static>, first_column: usize) {
    let mut spans = Vec::new();
    let mut column = first_column;
    let mut in_indent = true;
    for span in &line.spans {
        let spaces = if in_indent {
            leading_spaces(&span.content)
        } else {
            0
        };
        for _ in 0..spaces {
            let guide = column > 0 && column.is_multiple_of(INDENT_GUIDE_STEP);
            spans.push(if guide {
                Span::styled("│", span.style.fg(Color::DarkGray))
            } else {
                Span::styled(" ", span.style)
            });
            column += 1;
        }
        if spaces < span.content.len() {
            in_indent = false;
            spans.push(Span::styled(span.content[spaces..].to_owned(), span.style));
        }
    }
    line.spans = spans;
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Style;

    fn text(line: &Line<'_>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    #[test]
    fn wraps_tokens_independently_of_highlight_spans() {
        let source = "val requestId = \"hello world\" ?: fallbackValue";
        let code = Code::styled(vec![
            Span::styled("val request", Style::new().red()),
            Span::styled("Id = \"hello", Style::new().green()),
            Span::styled(" world\" ?: fallbackValue", Style::new().blue()),
        ]);
        let lines = code.wrap(13);
        assert_eq!(lines.iter().map(text).collect::<String>(), source);
        for token in ["requestId", "\"hello world\"", "?:", "fallbackValue"] {
            assert!(
                lines.iter().any(|line| text(line).contains(token)),
                "{token}"
            );
        }
        assert!(
            lines
                .iter()
                .flat_map(|line| &line.spans)
                .any(|span| span.style.fg == Style::new().green().fg)
        );
    }

    #[test]
    fn splits_overlong_tokens_and_preserves_graphemes() {
        let code = Code::plain("합계금액 cafe\u{301} 👩‍💻 12.25e-3 veryLongIdentifier");
        let lines = code.wrap(8);
        assert_eq!(lines.iter().map(text).collect::<String>(), code.text);
        for token in ["cafe\u{301}", "👩‍💻", "12.25e-3"] {
            assert!(
                lines.iter().any(|line| text(line).contains(token)),
                "{token}"
            );
        }
        assert!(lines.iter().all(|line| line.width() <= 8));
        assert_eq!(Code::plain("").wrap(0).len(), 1);
    }

    #[test]
    fn wraps_highlighted_korean_description_within_the_pane() {
        let prefix = "        \"사이클 규칙에 없는 슬롯의 ";
        let suffix = "통과 기준(0~100). 출력\"";
        let code = Code::styled(vec![
            Span::styled(prefix, Style::new().green()),
            Span::styled(suffix, Style::new().yellow()),
        ]);
        let lines = code.wrap_indented(23, 0, IndentGuides::Hidden);
        assert!(lines.iter().all(|line| line.width() <= 23));
        assert_eq!(lines.iter().map(text).collect::<String>(), code.text);
        for (style, expected) in [
            (Style::new().green(), prefix),
            (Style::new().yellow(), suffix),
        ] {
            let actual: String = lines
                .iter()
                .flat_map(|line| &line.spans)
                .filter(|span| span.style == style)
                .map(|span| span.content.as_ref())
                .collect();
            assert_eq!(actual, expected);
        }
    }
}
