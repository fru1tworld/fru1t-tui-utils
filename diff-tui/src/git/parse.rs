use std::{collections::HashMap, ffi::OsString, path::PathBuf};

use anyhow::{Context, Result, bail, ensure};

use super::{Change, ChangeStatus, LineCount};

const BINARY_COUNT: &[u8] = b"-";

pub(super) fn nul_separated(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split(|byte| *byte == 0)
}

#[cfg(unix)]
pub(super) fn decode_path(bytes: &[u8]) -> Result<OsString> {
    use std::os::unix::ffi::OsStringExt;
    Ok(OsString::from_vec(bytes.to_vec()))
}

#[cfg(not(unix))]
pub(super) fn decode_path(bytes: &[u8]) -> Result<OsString> {
    Ok(String::from_utf8(bytes.to_vec())
        .context("Git 경로가 올바른 UTF-8이 아닙니다")?
        .into())
}

pub(super) fn parse_line_counts(bytes: &[u8]) -> Result<HashMap<PathBuf, LineCount>> {
    let mut counts = HashMap::new();
    let mut records = nul_separated(bytes);
    while let Some(record) = records.next() {
        if record.is_empty() {
            ensure!(
                records.next().is_none(),
                "git diff --numstat 항목이 비어 있습니다"
            );
            break;
        }
        let mut fields = record.splitn(3, |byte| *byte == b'\t');
        let added = fields.next().context("추가 줄 수가 없습니다")?;
        let deleted = fields.next().context("삭제 줄 수가 없습니다")?;
        let name = fields.next().context("변경 파일 경로가 없습니다")?;
        let is_rename = name.is_empty();
        let path = if is_rename {
            next_path(&mut records, "이름 변경 원본 경로가 없습니다")?;
            next_path(&mut records, "이름 변경 대상 경로가 없습니다")?
        } else {
            PathBuf::from(decode_path(name)?)
        };
        counts.insert(path, parse_line_count(added, deleted)?);
    }
    Ok(counts)
}

fn parse_line_count(added: &[u8], deleted: &[u8]) -> Result<LineCount> {
    if added == BINARY_COUNT && deleted == BINARY_COUNT {
        return Ok(LineCount::Binary);
    }
    Ok(LineCount::Lines {
        additions: std::str::from_utf8(added)?.parse()?,
        deletions: std::str::from_utf8(deleted)?.parse()?,
    })
}

/// `git diff --raw`가 알려 주는 한 파일의 양쪽 모드와 blob 해시.
#[derive(Clone)]
pub(super) struct RawSides {
    /// 이전 모드, 새 모드, 이전 blob 해시.
    pub before_new_oid: String,
    /// 작업 트리 내용이 index와 다르면 Git이 계산하지 않아 0으로만 채워진다.
    pub new_oid: String,
}

/// `git diff --raw -z` 출력을 변경 목록과 경로별 blob 정보로 나눈다.
pub(super) fn parse_changes(bytes: &[u8]) -> Result<(Vec<Change>, HashMap<PathBuf, RawSides>)> {
    let mut fields = nul_separated(bytes).peekable();
    let mut changes = Vec::new();
    let mut sides = HashMap::new();
    while let Some(meta) = fields.next() {
        if meta.is_empty() && fields.peek().is_none() {
            break;
        }
        let (status, raw_sides) = parse_raw_meta(meta)?;
        let first = next_path(&mut fields, "git diff 경로가 없습니다")?;
        let (old_path, path) = if status.has_two_paths() {
            let destination = next_path(&mut fields, "이름 변경 대상 경로가 없습니다")?;
            (Some(first), destination)
        } else {
            (None, first)
        };
        sides.insert(path.clone(), raw_sides);
        changes.push(Change {
            status,
            path,
            old_path,
        });
    }
    Ok((changes, sides))
}

/// `:<이전 모드> <새 모드> <이전 해시> <새 해시> <상태>` 한 항목을 읽는다.
fn parse_raw_meta(meta: &[u8]) -> Result<(ChangeStatus, RawSides)> {
    let meta = std::str::from_utf8(meta)?;
    let Some((before_status, status)) = meta.rsplit_once(' ') else {
        bail!("git diff --raw 항목을 읽을 수 없습니다");
    };
    let Some((before_new_oid, new_oid)) = before_status.rsplit_once(' ') else {
        bail!("git diff --raw 항목에 blob 해시가 없습니다");
    };
    let Some(&code) = status.as_bytes().first() else {
        bail!("git diff 상태가 비어 있습니다");
    };
    let sides = RawSides {
        before_new_oid: before_new_oid.trim_start_matches(':').to_owned(),
        new_oid: new_oid.to_owned(),
    };
    Ok((ChangeStatus::from_git(code), sides))
}

fn next_path<'a>(
    fields: &mut impl Iterator<Item = &'a [u8]>,
    missing: &'static str,
) -> Result<PathBuf> {
    let field = fields
        .next()
        .filter(|field| !field.is_empty())
        .context(missing)?;
    Ok(PathBuf::from(decode_path(field)?))
}
