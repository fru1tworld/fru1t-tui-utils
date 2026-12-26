use std::io::Write;
use std::process::{Command, Stdio};

const COMMANDS: &[(&str, &[&str])] = &[
    ("pbcopy", &[]),
    ("wl-copy", &[]),
    ("xclip", &["-selection", "clipboard"]),
    ("xsel", &["--clipboard", "--input"]),
];

/// Copies `text` with the first clipboard command that succeeds.
pub fn copy(text: &str) -> Result<(), String> {
    let mut last_error = None;
    for (program, args) in COMMANDS {
        match write_to(program, args, text) {
            Ok(()) => return Ok(()),
            Err(reason) => last_error = Some(format!("{program}: {reason}")),
        }
    }
    Err(last_error
        .unwrap_or_else(|| "클립보드 명령을 찾을 수 없어요 (pbcopy/wl-copy/xclip/xsel)".into()))
}

fn write_to(program: &str, args: &[&str], text: &str) -> Result<(), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;

    let write_result = child
        .stdin
        .take()
        .expect("stdin은 piped로 열어 두었다")
        .write_all(text.as_bytes());
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    write_result.map_err(|error| error.to_string())?;

    if output.status.success() {
        return Ok(());
    }
    Err(first_stderr_line(&output.stderr).unwrap_or_else(|| format!("종료 코드 {}", output.status)))
}

fn first_stderr_line(stderr: &[u8]) -> Option<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
}
