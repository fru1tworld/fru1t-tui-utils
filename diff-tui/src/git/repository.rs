use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use anyhow::{Context, Result, ensure};

use super::{
    BranchBase, Change, ChangeStatus, Comparison, ContextLines, DiffLine, LineCount, Mode,
    Snapshot, Sources, Whitespace,
    change::display_path,
    escape_controls,
    parse::{RawSides, decode_path, nul_separated, parse_changes, parse_line_counts},
    parse_patch,
};

enum Revision<'a> {
    Index,
    Commit(&'a str),
}

const PLAIN_DIFF_ARGS: [&str; 4] = [
    "--no-ext-diff",
    "--no-textconv",
    "--color=never",
    "--no-relative",
];
const PATCH_ARG: &str = "--patch";
const NUMSTAT_ARGS: [&str; 2] = ["--numstat", "-z"];
const RAW_ARGS: [&str; 3] = ["--raw", "--no-abbrev", "-z"];
const UNTRACKED_ID_PREFIX: &str = "untracked";
/// `git hash-object` 한 번에 넘기는 경로 수. 명령줄 길이 한도를 넘지 않게 나눈다.
const HASH_BATCH: usize = 256;

pub struct Repository {
    pub root: PathBuf,
}

impl Repository {
    pub fn open(path: &Path) -> Result<Self> {
        let repo = Self {
            root: path.to_owned(),
        };
        let output = repo.run(&["rev-parse", "--show-toplevel"])?;
        let bytes = output.strip_suffix(b"\n").unwrap_or(&output);
        Ok(Self {
            root: PathBuf::from(decode_path(bytes)?),
        })
    }

    fn command(&self) -> Command {
        let mut command = Command::new("git");
        command
            .current_dir(&self.root)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args([
                "--no-pager",
                "--literal-pathspecs",
                "-c",
                "core.quotePath=false",
            ])
            .stdin(Stdio::null());
        command
    }

    fn checked(output: Output) -> Result<Vec<u8>> {
        ensure!(output.status.success(), "{}", stderr_message(&output));
        Ok(output.stdout)
    }

    fn stdout(command: &mut Command) -> Result<Vec<u8>> {
        Self::checked(command.output()?)
    }

    fn run(&self, args: &[&str]) -> Result<Vec<u8>> {
        Self::checked(
            self.command()
                .args(args)
                .output()
                .context("git을 실행할 수 없습니다")?,
        )
    }

    fn resolve(&self, revision: &str) -> Result<String> {
        let bytes = self
            .run(&[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{revision}^{{commit}}"),
            ])
            .with_context(|| format!("리비전을 찾을 수 없습니다: {}", escape_controls(revision)))?;
        trimmed_text(bytes)
    }

    fn head(&self) -> Result<Option<String>> {
        let output = self
            .command()
            .args(["rev-parse", "--verify", "--quiet", "HEAD"])
            .output()?;
        let is_unborn = output.status.code() == Some(1);
        if is_unborn {
            return Ok(None);
        }
        trimmed_text(Self::checked(output)?).map(Some)
    }

    fn empty_tree(&self) -> Result<String> {
        trimmed_text(self.run(&["hash-object", "-t", "tree", "--stdin"])?)
    }

    fn resolve_mode(&self, mode: &Mode) -> Result<Comparison> {
        Ok(match mode {
            Mode::Working => Comparison::Working {
                base: match self.head()? {
                    Some(head) => head,
                    None => self.empty_tree()?,
                },
            },
            Mode::Unstaged => Comparison::Unstaged,
            Mode::Staged => Comparison::Staged { base: self.head()? },
            Mode::Branches { from, to, base } => {
                let to_commit = self.resolve(to)?;
                let from_commit = self.resolve(from)?;
                Comparison::Between {
                    from: match base {
                        BranchBase::Tip => from_commit,
                        BranchBase::MergeBase => self
                            .merge_base(&from_commit, &to_commit)?
                            .with_context(|| no_merge_base_message(from, to))?,
                    },
                    to: to_commit,
                }
            }
        })
    }

    /// 두 커밋의 공통 조상. 히스토리가 이어져 있지 않으면 `None`.
    fn merge_base(&self, from: &str, to: &str) -> Result<Option<String>> {
        let output = self.command().args(["merge-base", from, to]).output()?;
        let is_unrelated = output.status.code() == Some(1);
        if is_unrelated {
            return Ok(None);
        }
        trimmed_text(Self::checked(output)?).map(Some)
    }

    pub fn snapshot(&self, mode: &Mode) -> Result<Snapshot> {
        let comparison = self.resolve_mode(mode)?;
        let raw = Self::stdout(self.diff_command(&comparison).args(RAW_ARGS).arg("--"))?;
        let (mut changes, sides) = parse_changes(&raw)?;
        if *mode == Mode::Working {
            self.add_untracked(&mut changes)?;
            changes.sort_by(|left, right| left.path.cmp(&right.path));
        }
        let line_counts = self.line_counts(&comparison, &changes)?;
        let content_ids = self.content_ids(&comparison, &changes, &sides)?;
        Ok(Snapshot {
            comparison,
            changes,
            line_counts,
            content_ids,
        })
    }

    /// 파일마다 양쪽 모드와 blob 해시를 이어 붙인다. 문맥 줄 수나 공백 옵션과 무관하다.
    fn content_ids(
        &self,
        comparison: &Comparison,
        changes: &[Change],
        sides: &HashMap<PathBuf, RawSides>,
    ) -> Result<Vec<String>> {
        let mut ids: Vec<RawSides> = changes
            .iter()
            .map(|change| match sides.get(&change.path).cloned() {
                Some(sides) if change.status != ChangeStatus::Untracked => sides,
                _ => RawSides {
                    before_new_oid: UNTRACKED_ID_PREFIX.into(),
                    new_oid: String::new(),
                },
            })
            .collect();
        if comparison.reads_worktree() {
            self.hash_worktree_sides(changes, &mut ids)?;
        }
        Ok(ids
            .into_iter()
            .map(|sides| format!("{} {}", sides.before_new_oid, sides.new_oid))
            .collect())
    }

    /// Git이 해시를 비워 둔 작업 트리 쪽 파일을 직접 해시한다.
    fn hash_worktree_sides(&self, changes: &[Change], ids: &mut [RawSides]) -> Result<()> {
        let unhashed: Vec<usize> = (0..changes.len())
            .filter(|&index| {
                changes[index].status.has_new_side()
                    && is_null_oid(&ids[index].new_oid)
                    && self.is_regular_file(&changes[index].path)
            })
            .collect();
        for batch in unhashed.chunks(HASH_BATCH) {
            let paths = batch.iter().map(|&index| &changes[index].path);
            let output = Self::stdout(self.command().args(["hash-object", "--"]).args(paths))?;
            let hashes = String::from_utf8(output)?;
            ensure!(
                hashes.lines().count() == batch.len(),
                "git hash-object 결과 수가 파일 수와 다릅니다"
            );
            for (&index, hash) in batch.iter().zip(hashes.lines()) {
                ids[index].new_oid = hash.to_owned();
            }
        }
        Ok(())
    }

    fn is_regular_file(&self, path: &Path) -> bool {
        fs::symlink_metadata(self.root.join(path)).is_ok_and(|metadata| metadata.is_file())
    }

    fn line_counts(&self, comparison: &Comparison, changes: &[Change]) -> Result<Vec<LineCount>> {
        let stats = Self::stdout(self.diff_command(comparison).args(NUMSTAT_ARGS).arg("--"))?;
        let tracked = parse_line_counts(&stats)?;
        changes
            .iter()
            .map(|change| {
                if change.status == ChangeStatus::Untracked {
                    self.untracked_line_count(&change.path)
                } else {
                    Ok(tracked
                        .get(&change.path)
                        .copied()
                        .unwrap_or(LineCount::NONE))
                }
            })
            .collect()
    }

    fn untracked_line_count(&self, path: &Path) -> Result<LineCount> {
        let stats = self.untracked_diff(path, &NUMSTAT_ARGS)?;
        let counts = parse_line_counts(&stats)?;
        Ok(counts.into_values().next().unwrap_or(LineCount::NONE))
    }

    fn add_untracked(&self, changes: &mut Vec<Change>) -> Result<()> {
        let untracked = self.run(&["ls-files", "--others", "--exclude-standard", "-z"])?;
        for path in nul_separated(&untracked).filter(|path| !path.is_empty()) {
            let path = PathBuf::from(decode_path(path)?);
            if let Some(staged_deletion) = changes.iter_mut().find(|change| change.path == path) {
                staged_deletion.status = ChangeStatus::Untracked;
                staged_deletion.old_path = None;
            } else {
                changes.push(Change::untracked(path));
            }
        }
        Ok(())
    }

    fn diff_command(&self, comparison: &Comparison) -> Command {
        let mut command = self.command();
        command.arg("diff").args(PLAIN_DIFF_ARGS).args([
            "--find-renames",
            "--ignore-submodules=none",
            "--submodule=short",
        ]);
        match comparison {
            Comparison::Working { base } => {
                command.arg(base);
            }
            Comparison::Unstaged => {}
            Comparison::Staged { base } => {
                command.arg("--cached").args(base);
            }
            Comparison::Between { from, to } => {
                command.args([from, to]);
            }
        }
        command
    }

    pub fn patch(
        &self,
        snapshot: &Snapshot,
        change: &Change,
        whitespace: Whitespace,
        context: ContextLines,
    ) -> Result<Vec<DiffLine>> {
        let unified = context.diff_arg();
        let output = if change.status == ChangeStatus::Untracked {
            self.untracked_patch(&change.path, whitespace, &unified)?
        } else {
            Self::stdout(
                self.diff_command(&snapshot.comparison)
                    .args(whitespace.diff_arg())
                    .args([PATCH_ARG, &unified])
                    .arg("--")
                    .args(&change.old_path)
                    .arg(&change.path),
            )?
        };
        Ok(parse_patch(&String::from_utf8_lossy(&output)))
    }

    fn untracked_patch(
        &self,
        path: &Path,
        whitespace: Whitespace,
        unified: &str,
    ) -> Result<Vec<u8>> {
        let mut args = vec![PATCH_ARG, unified];
        args.extend(whitespace.diff_arg());
        self.untracked_diff(path, &args)
    }

    fn untracked_diff(&self, path: &Path, args: &[&str]) -> Result<Vec<u8>> {
        let output = self
            .command()
            .args(["diff", "--no-index"])
            .args(PLAIN_DIFF_ARGS)
            .args(args)
            .args(["--", "/dev/null"])
            .arg(path)
            .output()
            .context("추적하지 않는 파일의 diff를 읽을 수 없습니다")?;
        let identical_or_different = matches!(output.status.code(), Some(0 | 1));
        ensure!(
            identical_or_different,
            "추적하지 않는 파일을 읽을 수 없습니다: {}: {}",
            display_path(path),
            stderr_message(&output)
        );
        Ok(output.stdout)
    }

    pub fn sources(&self, snapshot: &Snapshot, change: &Change) -> Result<Sources> {
        Ok(Sources {
            old: self.old_source(&snapshot.comparison, change)?,
            new: self.new_source(&snapshot.comparison, change)?,
        })
    }

    fn old_source(&self, comparison: &Comparison, change: &Change) -> Result<Option<String>> {
        if !change.status.has_old_side() {
            return Ok(None);
        }
        let path = change.old_path.as_deref().unwrap_or(&change.path);
        match comparison {
            Comparison::Working { base }
            | Comparison::Between { from: base, .. }
            | Comparison::Staged { base: Some(base) } => self.blob(Revision::Commit(base), path),
            Comparison::Staged { base: None } => Ok(None),
            Comparison::Unstaged => self.blob(Revision::Index, path),
        }
    }

    fn new_source(&self, comparison: &Comparison, change: &Change) -> Result<Option<String>> {
        if !change.status.has_new_side() {
            return Ok(None);
        }
        match comparison {
            Comparison::Between { to, .. } => self.blob(Revision::Commit(to), &change.path),
            Comparison::Staged { .. } => self.blob(Revision::Index, &change.path),
            Comparison::Working { .. } | Comparison::Unstaged => self.working_source(&change.path),
        }
    }

    fn blob(&self, revision: Revision<'_>, path: &Path) -> Result<Option<String>> {
        let mut object = OsString::from(match revision {
            Revision::Index => ":".to_owned(),
            Revision::Commit(commit) => format!("{commit}:"),
        });
        object.push(path);
        let object_type = Self::stdout(self.command().args(["cat-file", "-t"]).arg(&object))?;
        let is_submodule_commit_or_tree = object_type != b"blob\n";
        if is_submodule_commit_or_tree {
            return Ok(None);
        }
        let content = Self::stdout(self.command().args(["cat-file", "blob"]).arg(object))?;
        Ok(Some(String::from_utf8_lossy(&content).into_owned()))
    }

    fn working_source(&self, path: &Path) -> Result<Option<String>> {
        let path = self.root.join(path);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if metadata.is_dir() {
            return Ok(None);
        }
        if metadata.file_type().is_symlink() {
            return Ok(Some(fs::read_link(path)?.to_string_lossy().into_owned()));
        }
        Ok(Some(String::from_utf8_lossy(&fs::read(path)?).into_owned()))
    }

    pub fn branches(&self) -> Result<Vec<String>> {
        let bytes = self.run(&[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/",
            "refs/remotes/",
        ])?;
        Ok(String::from_utf8(bytes)?
            .lines()
            .filter(|line| !line.ends_with("/HEAD"))
            .map(str::to_owned)
            .collect())
    }
}

fn no_merge_base_message(from: &str, to: &str) -> String {
    format!(
        "{}와(과) {} 사이에 공통 조상(merge-base)이 없습니다. tip 직접 비교(TUI의 m, CLI의 --tips)를 사용하세요",
        escape_controls(from),
        escape_controls(to)
    )
}

fn is_null_oid(oid: &str) -> bool {
    oid.bytes().all(|byte| byte == b'0')
}

fn stderr_message(output: &Output) -> String {
    escape_controls(String::from_utf8_lossy(&output.stderr).trim())
}

fn trimmed_text(bytes: Vec<u8>) -> Result<String> {
    Ok(String::from_utf8(bytes)?.trim().to_owned())
}
