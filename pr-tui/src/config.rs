//! 사용자 설정 파일. 사람으로 치지 않는 봇 계정을 읽는다.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// 설정 파일 위치를 바꾸는 환경 변수.
const CONFIG_ENV_VAR: &str = "PR_TUI_CONFIG";
/// 홈 디렉터리 아래 설정 파일의 기본 위치. macOS에서도 `gh`처럼 `~/.config`를 쓴다.
const DEFAULT_RELATIVE_PATH: &str = ".config/pr-tui/config.toml";

#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    /// 사람으로 치지 않는 User 타입 봇 계정.
    #[serde(default)]
    pub bot_logins: Vec<String>,
}

impl Config {
    /// `path`의 설정을 읽는다. 파일이 없으면 기본값이고, 있는데 잘못됐으면 경로와 원인을 담은 오류다.
    pub(crate) fn read(path: &Path) -> Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("설정 파일을 읽을 수 없습니다: {}", path.display()));
            }
        };
        Self::parse(&text).with_context(|| format!("설정 파일이 잘못됐습니다: {}", path.display()))
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text)?;
        if config.bot_logins.iter().any(|login| is_blank(login)) {
            bail!("bot_logins에 빈 이름이 있습니다");
        }
        Ok(config)
    }
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// 설정 파일 경로. 환경 변수가 먼저이고, 없으면 홈 디렉터리 아래 기본 위치다.
pub(crate) fn path() -> Result<PathBuf> {
    path_from(std::env::var_os(CONFIG_ENV_VAR), dirs::home_dir())
}

fn path_from(overridden: Option<OsString>, home: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = overridden.filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let Some(home) = home else {
        bail!("홈 디렉터리를 찾을 수 없습니다. {CONFIG_ENV_VAR}로 설정 파일 경로를 지정해 주세요");
    };
    Ok(home.join(DEFAULT_RELATIVE_PATH))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = "bot_logins = [\"some-ci-bot\", \"another-bot\"]\n";

    fn error_of(text: &str) -> String {
        format!("{:#}", Config::parse(text).unwrap_err())
    }

    #[test]
    fn a_missing_file_means_no_bots() {
        let directory = tempfile::tempdir().unwrap();

        let config = Config::read(&directory.path().join("config.toml")).unwrap();

        assert_eq!(config, Config::default());
        assert!(config.bot_logins.is_empty());
    }

    #[test]
    fn an_empty_file_means_the_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn bot_logins_are_read() {
        let config = Config::parse(FULL).unwrap();

        assert_eq!(config.bot_logins, ["some-ci-bot", "another-bot"]);
    }

    #[test]
    fn the_example_file_is_valid() {
        let config = Config::parse(include_str!("../config.example.toml")).unwrap();

        assert_eq!(config.bot_logins, ["some-ci-bot"]);
    }

    #[test]
    fn a_file_is_read_from_disk() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, FULL).unwrap();

        let config = Config::read(&path).unwrap();

        assert_eq!(config, Config::parse(FULL).unwrap());
    }

    #[test]
    fn a_broken_file_reports_its_path_and_the_cause() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "bot_logins = [").unwrap();

        let error = format!("{:#}", Config::read(&path).unwrap_err());

        assert!(error.contains("설정 파일이 잘못됐습니다"), "{error}");
        assert!(error.contains(&path.display().to_string()), "{error}");
        assert!(error.contains("line 1"), "{error}");
    }

    #[test]
    fn an_unreadable_path_is_an_error() {
        let directory = tempfile::tempdir().unwrap();

        let error = format!("{:#}", Config::read(directory.path()).unwrap_err());

        assert!(error.contains("설정 파일을 읽을 수 없습니다"), "{error}");
    }

    #[test]
    fn unknown_keys_are_rejected_with_the_path() {
        assert!(error_of("bots = []").contains("unknown field `bots`"));
        assert!(error_of("[[tabs]]\nlabel = \"회사\"").contains("unknown field `tabs`"));

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "theme = \"dark\"").unwrap();
        let error = format!("{:#}", Config::read(&path).unwrap_err());
        assert!(error.contains(&path.display().to_string()), "{error}");
        assert!(error.contains("unknown field `theme`"), "{error}");
    }

    #[test]
    fn wrong_types_and_blank_names_are_rejected() {
        assert!(error_of("bot_logins = \"some-ci-bot\"").contains("bot_logins"));
        assert_eq!(
            error_of("bot_logins = [\" \"]"),
            "bot_logins에 빈 이름이 있습니다"
        );
    }

    #[test]
    fn the_environment_variable_overrides_the_default_path() {
        let home = Some(PathBuf::from("/home/octocat"));

        assert_eq!(
            path_from(Some("/tmp/custom.toml".into()), home.clone()).unwrap(),
            PathBuf::from("/tmp/custom.toml")
        );
        assert_eq!(
            path_from(None, home.clone()).unwrap(),
            PathBuf::from("/home/octocat/.config/pr-tui/config.toml")
        );
        assert_eq!(
            path_from(Some(OsString::new()), home).unwrap(),
            PathBuf::from("/home/octocat/.config/pr-tui/config.toml")
        );
        assert!(path_from(None, None).is_err());
    }
}
