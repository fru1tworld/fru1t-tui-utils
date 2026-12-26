use super::escape_controls;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    Header,
    Hunk,
    Context,
    Added,
    Removed,
}

impl LineKind {
    pub fn is_code(self) -> bool {
        matches!(self, Self::Context | Self::Added | Self::Removed)
    }

    pub fn is_change(self) -> bool {
        matches!(self, Self::Added | Self::Removed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub text: String,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub kind: LineKind,
}

pub(crate) fn parse_patch(patch: &str) -> Vec<DiffLine> {
    let (mut old_number, mut new_number) = (0, 0);
    let mut in_hunk = false;
    patch
        .lines()
        .map(|text| {
            let mut line = DiffLine {
                text: escape_controls(text),
                old: None,
                new: None,
                kind: LineKind::Header,
            };
            if text.starts_with("diff --git ") {
                in_hunk = false;
            } else if text.starts_with("@@ ") {
                line.kind = LineKind::Hunk;
                if let Some((old_start, new_start)) = hunk_starts(text) {
                    old_number = old_start;
                    new_number = new_start;
                    in_hunk = true;
                }
            } else if in_hunk {
                match text.as_bytes().first() {
                    Some(b'+') => {
                        line.kind = LineKind::Added;
                        line.new = Some(new_number);
                        new_number += 1;
                    }
                    Some(b'-') => {
                        line.kind = LineKind::Removed;
                        line.old = Some(old_number);
                        old_number += 1;
                    }
                    Some(b' ') => {
                        line.kind = LineKind::Context;
                        line.old = Some(old_number);
                        line.new = Some(new_number);
                        old_number += 1;
                        new_number += 1;
                    }
                    _ => {}
                }
            }
            line
        })
        .collect()
}

fn hunk_starts(header: &str) -> Option<(usize, usize)> {
    let mut ranges = header.split_whitespace().skip(1);
    let mut start =
        || -> Option<usize> { ranges.next()?.get(1..)?.split(',').next()?.parse().ok() };
    Some((start()?, start()?))
}
