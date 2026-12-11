//! External formatters: a command that reads the file on stdin and writes
//! the formatted text to stdout, run in the file's folder so the project's
//! own config applies. Files in WSL, opened from the Windows build, run the
//! command inside that distro.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Takes the base algorithm's place.
    Replace,
    /// Runs after whichever formatter ran, on its output.
    OnTop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub command: String,
    pub mode: Mode,
}

pub enum Fail {
    /// The program isn't installed (or not on PATH).
    Missing,
    Failed(String),
}

pub const TIMEOUT: Duration = Duration::from_secs(10);

impl Plugin {
    /// The program's name, for messages: `rustfmt` from `rustfmt --emit stdout`.
    pub fn name(&self) -> &str {
        self.command.split_whitespace().next().unwrap_or("formatter")
    }

    /// It can format part of a file (its command uses the line range).
    pub fn takes_range(&self) -> bool {
        self.command.contains("{line_start}") || self.command.contains("{line_end}")
    }

    /// Runs it on `text`. `lines` is the 1-based line range of a selection.
    pub fn run(&self, text: &str, path: Option<&Path>, lines: Option<(usize, usize)>) -> Result<String, Fail> {
        let wsl = path.and_then(crate::term::shell::wsl_split).filter(|_| cfg!(windows));
        let file = match (&wsl, path) {
            (Some((_, linux)), _) => linux.clone(),
            (None, Some(p)) => p.to_string_lossy().into_owned(),
            (None, None) => "untitled".into(),
        };
        let posix = wsl.is_some() || !cfg!(windows);
        let (start, end) = lines.unwrap_or((1, text.lines().count().max(1)));
        let command = self
            .command
            .replace("{file}", &quote(&file, posix))
            .replace("{line_start}", &start.to_string())
            .replace("{line_end}", &end.to_string());
        let dir = path.and_then(Path::parent);
        let mut cmd = shell(&command, wsl.as_ref().map(|(d, linux)| (d.as_str(), linux.as_str())), dir);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Fail::Missing),
            Err(e) => return Err(Fail::Failed(format!("can't start {}: {e}", self.name()))),
        };
        let input = text.as_bytes().to_vec();
        let mut stdin = child.stdin.take();
        let writer = std::thread::spawn(move || {
            if let Some(s) = stdin.as_mut() {
                let _ = s.write_all(&input);
            }
        });
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let out = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(s) = stdout.as_mut() {
                let _ = s.read_to_end(&mut buf);
            }
            buf
        });
        let err = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(s) = stderr.as_mut() {
                let _ = s.read_to_end(&mut buf);
            }
            buf
        });
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() > TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Fail::Failed(format!("{} took over {} s and was stopped", self.name(), TIMEOUT.as_secs())));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(e) => return Err(Fail::Failed(e.to_string())),
            }
        };
        let _ = writer.join();
        let out = out.join().unwrap_or_default();
        let err = err.join().unwrap_or_default();
        // 127: sh's "command not found"; 9009: cmd's.
        if matches!(status.code(), Some(127) | Some(9009)) {
            return Err(Fail::Missing);
        }
        if !status.success() {
            let msg = String::from_utf8_lossy(&err);
            let first = msg.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
            let code = status.code().map_or_else(|| "was stopped".to_owned(), |c| format!("exited with {c}"));
            return Err(Fail::Failed(if first.is_empty() { format!("{} {code}", self.name()) } else { format!("{}: {first}", self.name()) }));
        }
        let mut out = String::from_utf8(out).map_err(|_| Fail::Failed(format!("{} printed text that isn't UTF-8", self.name())))?;
        if out.is_empty() && !text.trim().is_empty() {
            return Err(Fail::Failed(format!("{} printed nothing", self.name())));
        }
        if !text.contains('\r') && out.contains("\r\n") {
            out = out.replace("\r\n", "\n");
        }
        Ok(out)
    }
}

fn quote(s: &str, posix: bool) -> String {
    if posix {
        format!("'{}'", s.replace('\'', "'\\''"))
    } else {
        format!("\"{s}\"")
    }
}

fn shell(command: &str, wsl: Option<(&str, &str)>, dir: Option<&Path>) -> Command {
    let mut cmd;
    if let Some((distro, linux_file)) = wsl {
        let linux_dir = linux_file.rsplit_once('/').map_or("/", |(d, _)| if d.is_empty() { "/" } else { d });
        cmd = Command::new("wsl.exe");
        cmd.args(["-d", distro, "--cd", linux_dir, "--", "sh", "-c", command]);
    } else if cfg!(windows) {
        cmd = Command::new("cmd");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.raw_arg(format!("/D /S /C \"{command}\""));
        }
        if let Some(d) = dir {
            cmd.current_dir(d);
        }
    } else {
        cmd = Command::new("sh");
        cmd.args(["-c", command]);
        if let Some(d) = dir {
            cmd.current_dir(d);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn p(command: &str, mode: Mode) -> Plugin {
        Plugin { command: command.into(), mode }
    }

    #[test]
    fn runs_reports_and_times_out() {
        let up = p("tr a-z A-Z", Mode::Replace);
        assert_eq!(up.run("abc\n", None, None).ok(), Some("ABC\n".into()));
        assert!(matches!(p("no-such-formatter-xyz", Mode::Replace).run("a", None, None), Err(Fail::Missing)));
        match p("echo bad input >&2; exit 2", Mode::Replace).run("a", None, None) {
            Err(Fail::Failed(m)) => assert_eq!(m, "echo: bad input"),
            _ => panic!("expected a failure"),
        }
        assert!(matches!(p("cat >/dev/null", Mode::Replace).run("a", None, None), Err(Fail::Failed(_))), "empty output is refused");
        let lines = p("echo {line_start}-{line_end} {file}", Mode::OnTop);
        assert_eq!(lines.run("x", Some(Path::new("/tmp/it's.txt")), Some((2, 3))).ok(), Some("2-3 /tmp/it's.txt\n".into()));
    }
}
