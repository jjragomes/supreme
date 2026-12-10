//! Terminals: sessions listed in the sidebar that fill the editor area.
//!
//! `engine` runs a shell on Alacritty's terminal library, `view` draws it
//! and sends it keys, `shell` decides what to run and reads back what the
//! bash hooks report, `keys` encodes keys. The renderer and input handling
//! started from `egui_term` 0.1 (MIT, Ilia Shvyrialkin).

pub mod engine;
#[cfg(windows)]
mod job;
pub mod keys;
pub mod shell;
pub mod view;

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui;

use engine::{Engine, Event};
use shell::{Launch, Mark, Settings};

/// How a session's row looks in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    /// Restored from last time, started when first shown.
    NotStarted,
    Idle,
    /// A command is running (known only with the bash hooks).
    Running,
    /// New output arrived while it wasn't shown.
    NewOutput,
    /// A command ended while it wasn't shown.
    Finished(i32),
    /// The shell itself ended.
    Exited(Option<i32>),
    /// The shell couldn't start.
    Failed,
}

pub struct Session {
    pub id: u64,
    /// Folder it started in; also its default name.
    pub folder: PathBuf,
    /// Name the user gave it.
    pub custom_name: Option<String>,
    /// Folder name, plus " 2", " 3"… when several share it.
    pub auto_name: String,
    pub engine: Option<Engine>,
    pub view: view::ViewState,
    pub launch: Option<Launch>,
    /// Command running now, from the hooks.
    pub running: Option<String>,
    /// Last command's exit status, until the session is looked at.
    pub finished: Option<i32>,
    pub unseen: bool,
    pub exited: Option<Option<i32>>,
    pub error: Option<String>,
    /// Current folder as the shell reported it (a path inside WSL on Windows).
    pub cwd: Option<String>,
    pub distro: Option<String>,
    pub started: Option<Instant>,
}

impl Session {
    pub fn new(id: u64, folder: PathBuf, custom_name: Option<String>) -> Self {
        Self {
            id,
            folder,
            custom_name,
            auto_name: String::new(),
            engine: None,
            view: view::ViewState::default(),
            launch: None,
            running: None,
            finished: None,
            unseen: false,
            exited: None,
            error: None,
            cwd: None,
            distro: None,
            started: None,
        }
    }

    pub fn name(&self) -> &str {
        self.custom_name.as_deref().unwrap_or(&self.auto_name)
    }

    pub fn folder_name(&self) -> String {
        folder_name(&self.folder)
    }

    pub fn status(&self) -> Status {
        if let Some(code) = self.exited {
            return Status::Exited(code);
        }
        if self.error.is_some() {
            return Status::Failed;
        }
        if self.engine.is_none() {
            return Status::NotStarted;
        }
        if self.running.is_some() {
            return Status::Running;
        }
        if let Some(code) = self.finished {
            return Status::Finished(code);
        }
        if self.unseen {
            return Status::NewOutput;
        }
        Status::Idle
    }

    /// Starts (or restarts) the shell.
    pub fn start(&mut self, settings: &Settings, ctx: &egui::Context) {
        self.engine = None;
        let launch = shell::launch(settings, &self.folder);
        self.distro = launch.distro.clone();
        self.running = None;
        self.finished = None;
        self.unseen = false;
        self.exited = None;
        self.cwd = None;
        self.view = view::ViewState::default();
        match Engine::spawn(&launch, ctx, self.id) {
            Ok(engine) => {
                self.engine = Some(engine);
                self.error = None;
                self.started = Some(Instant::now());
            }
            Err(e) => self.error = Some(format!("Couldn't start {}: {e}", launch.program)),
        }
        self.launch = Some(launch);
    }

    /// Reads what the shell did. `shown`: it's on screen, so nothing is unseen.
    /// Returns text to put on the clipboard, if a program copied some.
    pub fn poll(&mut self, theme: &view::Theme, shown: bool) -> Option<String> {
        let engine = self.engine.as_mut()?;
        engine.set_shown(shown);
        let mut copy = None;
        for event in engine.poll(&|i| theme.rgb(i)) {
            match event {
                Event::Output => {
                    if !shown {
                        self.unseen = true;
                    }
                }
                Event::Title(title) => match shell::parse_mark(&title) {
                    Some(Mark::Run(cmd)) => {
                        self.running = Some(cmd);
                        self.finished = None;
                    }
                    Some(Mark::Prompt { status, distro, cwd }) => {
                        let was_running = self.running.take().is_some();
                        if let (Some(code), true, false) = (status, was_running, shown) {
                            self.finished = Some(code);
                        }
                        if !distro.is_empty() {
                            self.distro = Some(distro);
                        }
                        self.cwd = Some(cwd);
                    }
                    None => {}
                },
                Event::Copy(text) => copy = Some(text),
                Event::Exit(code) => {
                    self.exited = Some(code);
                    self.running = None;
                }
            }
        }
        if shown {
            self.unseen = false;
            self.finished = None;
        }
        copy
    }

    /// A path printed in this session, as a file this program can open.
    #[cfg(test)]
    pub fn resolve(&self, printed: &str) -> PathBuf {
        resolve(printed, self.cwd.as_deref(), self.distro.as_deref(), &self.folder)
    }

    /// Where the shell is now, for the status bar.
    pub fn where_now(&self) -> String {
        match &self.cwd {
            Some(cwd) => cwd.clone(),
            None => self.folder.display().to_string(),
        }
    }
}

/// A path printed in a session (`cwd` and `distro` as the shell reported
/// them, `folder` where it started), as a file this program can open.
pub fn resolve(printed: &str, cwd: Option<&str>, distro: Option<&str>, folder: &Path) -> PathBuf {
    let printed = printed.strip_prefix("file://").unwrap_or(printed);
    let windows_abs = printed.len() > 2 && printed.as_bytes()[1] == b':';
    if printed.starts_with('/') || windows_abs || Path::new(printed).is_absolute() {
        return shell::host_path(printed, distro);
    }
    match cwd {
        Some(cwd) => shell::host_path(cwd, distro).join(printed),
        None => folder.join(printed),
    }
}

pub fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Gives sessions without a custom name "supreme", "supreme 2", …
pub fn assign_names(sessions: &mut [Session]) {
    let mut seen: Vec<String> = Vec::new();
    for s in sessions.iter_mut() {
        let base = s.folder_name();
        let n = seen.iter().filter(|b| **b == base).count();
        s.auto_name = if n == 0 { base.clone() } else { format!("{base} {}", n + 1) };
        seen.push(base);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_count_up_per_folder() {
        let mut v = vec![
            Session::new(1, "/p/supreme".into(), None),
            Session::new(2, "/p/tecbinary".into(), None),
            Session::new(3, "/p/supreme".into(), Some("build".into())),
            Session::new(4, "/p/supreme".into(), None),
        ];
        assign_names(&mut v);
        let names: Vec<&str> = v.iter().map(Session::name).collect();
        assert_eq!(names, ["supreme", "tecbinary", "build", "supreme 3"]);
    }

    #[test]
    fn relative_paths_resolve_against_the_reported_folder() {
        let mut s = Session::new(1, "/p/supreme".into(), None);
        assert_eq!(s.resolve("src/a.rs"), PathBuf::from("/p/supreme/src/a.rs"));
        s.cwd = Some("/p/supreme/src".into());
        assert_eq!(s.resolve("a.rs"), PathBuf::from("/p/supreme/src/a.rs"));
        assert_eq!(s.resolve("/etc/hosts"), PathBuf::from("/etc/hosts"));
    }
}
