//! The Format command: Format File and Format Selection.
//!
//! Settings come in layers, later ones winning: the base defaults, the
//! language's built-in defaults, `format.toml` (`[default]`, then
//! `[language.X]`, then the first matching `[[file]]`), then the project's
//! `.editorconfig`. Exactly one formatter rewrites the text: the base
//! algorithm (`passes.rs`), unless a plugin replaces it; plugins marked
//! "on top" then run on its output. The base algorithm only moves
//! whitespace, and its result is checked for that before it is used.

pub mod editorconfig;
pub mod lang;
pub mod passes;
pub mod plugin;
pub mod tokens;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;

use serde::Deserialize;

use lang::Lang;
use plugin::{Fail, Mode, Plugin};

pub const FILE: &str = "format.toml";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indent {
    /// Keep what the file uses (found from its lines).
    Auto,
    Tabs,
    Spaces,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BraceStyle {
    SameLine,
    NextLine,
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EolStyle {
    Keep,
    Lf,
    Crlf,
}

/// The settings one format runs with.
#[derive(Clone, Debug)]
pub struct Style {
    pub format: bool,
    pub indent: Indent,
    pub indent_size: Option<usize>,
    pub tab_width: usize,
    pub reindent: bool,
    pub brace_style: BraceStyle,
    pub split_blocks: bool,
    pub one_statement_per_line: bool,
    pub space_after_comma: bool,
    pub space_after_semicolon: bool,
    pub space_after_colon: bool,
    pub space_in_parens: bool,
    pub space_in_braces: bool,
    pub space_before_brace: bool,
    pub space_around_operators: bool,
    pub trim_trailing: bool,
    pub final_newline: bool,
    pub max_blank_lines: usize,
    pub eol: EolStyle,
    pub format_on_save: bool,
    pub plugins: Vec<Plugin>,
}

impl Style {
    /// The base defaults with a language's built-in ones on top.
    pub fn for_lang(lang: &Lang) -> Self {
        let mut s = Style {
            format: true,
            indent: Indent::Auto,
            indent_size: None,
            tab_width: 4,
            reindent: lang.tokens,
            brace_style: BraceStyle::SameLine,
            split_blocks: true,
            one_statement_per_line: true,
            space_after_comma: true,
            space_after_semicolon: true,
            space_after_colon: true,
            space_in_parens: false,
            space_in_braces: true,
            space_before_brace: true,
            space_around_operators: true,
            trim_trailing: true,
            final_newline: true,
            max_blank_lines: 2,
            eol: EolStyle::Keep,
            format_on_save: false,
            plugins: Vec::new(),
        };
        let d = lang.defaults;
        if let Some(tabs) = d.tabs {
            s.indent = if tabs { Indent::Tabs } else { Indent::Spaces };
        }
        if d.brace_keep {
            s.brace_style = BraceStyle::Keep;
        }
        if d.brace_next_line == Some(true) {
            s.brace_style = BraceStyle::NextLine;
        }
        if let Some(b) = d.space_in_braces {
            s.space_in_braces = b;
        }
        if let Some(r) = d.reindent {
            s.reindent = r;
        }
        s
    }

    fn apply(&mut self, l: &Layer, problems: &mut Vec<String>, at: &str) {
        let bad = |problems: &mut Vec<String>, key: &str, v: &str, ok: &str| problems.push(format!("{FILE}, {at}: {key} = \"{v}\" (use {ok})"));
        if let Some(v) = l.format {
            self.format = v;
        }
        if let Some(v) = &l.indent {
            match v.as_str() {
                "auto" => self.indent = Indent::Auto,
                "tabs" | "tab" => self.indent = Indent::Tabs,
                "spaces" | "space" => self.indent = Indent::Spaces,
                _ => bad(problems, "indent", v, "\"tabs\", \"spaces\" or \"auto\""),
            }
        }
        if l.indent_size.is_some() {
            self.indent_size = l.indent_size;
        }
        if let Some(v) = l.tab_width {
            self.tab_width = v.max(1);
        }
        if let Some(v) = &l.brace_style {
            match v.as_str() {
                "same_line" => self.brace_style = BraceStyle::SameLine,
                "next_line" => self.brace_style = BraceStyle::NextLine,
                "keep" => self.brace_style = BraceStyle::Keep,
                _ => bad(problems, "brace_style", v, "\"same_line\", \"next_line\" or \"keep\""),
            }
        }
        if let Some(v) = &l.eol {
            match v.as_str() {
                "keep" => self.eol = EolStyle::Keep,
                "lf" => self.eol = EolStyle::Lf,
                "crlf" => self.eol = EolStyle::Crlf,
                _ => bad(problems, "eol", v, "\"lf\", \"crlf\" or \"keep\""),
            }
        }
        let flags: [(&Option<bool>, &mut bool); 13] = [
            (&l.reindent, &mut self.reindent),
            (&l.split_blocks, &mut self.split_blocks),
            (&l.one_statement_per_line, &mut self.one_statement_per_line),
            (&l.space_after_comma, &mut self.space_after_comma),
            (&l.space_after_semicolon, &mut self.space_after_semicolon),
            (&l.space_after_colon, &mut self.space_after_colon),
            (&l.space_in_parens, &mut self.space_in_parens),
            (&l.space_in_braces, &mut self.space_in_braces),
            (&l.space_before_brace, &mut self.space_before_brace),
            (&l.space_around_operators, &mut self.space_around_operators),
            (&l.trim_trailing, &mut self.trim_trailing),
            (&l.final_newline, &mut self.final_newline),
            (&l.format_on_save, &mut self.format_on_save),
        ];
        for (from, to) in flags {
            if let Some(v) = from {
                *to = *v;
            }
        }
        if let Some(v) = l.max_blank_lines {
            self.max_blank_lines = v;
        }
        let specs: Option<Vec<PluginSpec>> = match (&l.plugin, &l.plugins) {
            (None, None) => None,
            (one, many) => Some(one.iter().chain(many.iter().flatten()).cloned().collect()),
        };
        if let Some(specs) = specs {
            self.plugins.clear();
            for spec in specs {
                let mode = match spec.mode.as_deref().unwrap_or("replace") {
                    "replace" => Mode::Replace,
                    "on top" | "on_top" | "ontop" => Mode::OnTop,
                    other => {
                        bad(problems, "mode", other, "\"replace\" or \"on top\"");
                        continue;
                    }
                };
                if spec.command.trim().is_empty() {
                    problems.push(format!("{FILE}, {at}: a plugin has an empty command"));
                    continue;
                }
                self.plugins.push(Plugin { command: spec.command, mode });
            }
        }
    }

    /// The replacing plugin, if any (the first one listed).
    pub fn replacer(&self) -> Option<&Plugin> {
        self.plugins.iter().find(|p| p.mode == Mode::Replace)
    }

    pub fn on_top(&self) -> impl Iterator<Item = &Plugin> {
        self.plugins.iter().filter(|p| p.mode == Mode::OnTop)
    }
}

/// One layer of settings, as written in format.toml or `.editorconfig`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub format: Option<bool>,
    pub indent: Option<String>,
    pub indent_size: Option<usize>,
    pub tab_width: Option<usize>,
    pub reindent: Option<bool>,
    pub brace_style: Option<String>,
    pub split_blocks: Option<bool>,
    pub one_statement_per_line: Option<bool>,
    pub space_after_comma: Option<bool>,
    pub space_after_semicolon: Option<bool>,
    pub space_after_colon: Option<bool>,
    pub space_in_parens: Option<bool>,
    pub space_in_braces: Option<bool>,
    pub space_before_brace: Option<bool>,
    pub space_around_operators: Option<bool>,
    pub trim_trailing: Option<bool>,
    pub final_newline: Option<bool>,
    pub max_blank_lines: Option<usize>,
    pub eol: Option<String>,
    pub format_on_save: Option<bool>,
    /// Off: ignore `.editorconfig` files (only read in `[default]`).
    pub editorconfig: Option<bool>,
    pub plugin: Option<PluginSpec>,
    pub plugins: Option<Vec<PluginSpec>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSpec {
    pub command: String,
    pub mode: Option<String>,
}

/// `format.toml`, parsed. A bad entry is reported and skipped.
#[derive(Default, Debug)]
pub struct Config {
    default: Layer,
    /// By lowercase language name.
    languages: BTreeMap<String, Layer>,
    files: Vec<(String, Layer)>,
    pub problems: Vec<String>,
}

impl Config {
    pub fn load(dir: &Path) -> Config {
        match crate::config::read(dir, FILE) {
            Ok(Some(text)) => Config::parse(&text),
            Ok(None) => Config::default(),
            Err(e) => Config { problems: vec![e], ..Config::default() },
        }
    }

    pub fn parse(text: &str) -> Config {
        let mut c = Config::default();
        let table: toml::Table = match crate::config::parse(FILE, text) {
            Ok(t) => t,
            Err(e) => {
                c.problems.push(e);
                return c;
            }
        };
        let layer = |v: toml::Value, at: &str, problems: &mut Vec<String>| -> Option<Layer> {
            Layer::deserialize(v).map_err(|e| problems.push(format!("{FILE}, {at}: {}", e.message()))).ok()
        };
        for (key, value) in table {
            match key.as_str() {
                "default" => c.default = layer(value, "[default]", &mut c.problems).unwrap_or_default(),
                "language" => match value {
                    toml::Value::Table(langs) => {
                        for (name, v) in langs {
                            if let Some(l) = layer(v, &format!("[language.{name}]"), &mut c.problems) {
                                c.languages.insert(name.to_lowercase(), l);
                            }
                        }
                    }
                    _ => c.problems.push(format!("{FILE}: language must be a table, as in [language.Go]")),
                },
                "file" => match value {
                    toml::Value::Array(items) => {
                        for (n, item) in items.into_iter().enumerate() {
                            let at = format!("[[file]] #{}", n + 1);
                            let toml::Value::Table(mut t) = item else {
                                c.problems.push(format!("{FILE}, {at}: expected a table"));
                                continue;
                            };
                            let Some(toml::Value::String(glob)) = t.remove("glob") else {
                                c.problems.push(format!("{FILE}, {at}: needs glob = \"…\""));
                                continue;
                            };
                            if let Some(l) = layer(toml::Value::Table(t), &at, &mut c.problems) {
                                c.files.push((glob, l));
                            }
                        }
                    }
                    _ => c.problems.push(format!("{FILE}: file must be a list of [[file]] tables")),
                },
                other => c.problems.push(format!("{FILE}: unknown section \"{other}\"")),
            }
        }
        c
    }

    /// The settings for a file, without reading `.editorconfig` (`style`
    /// does that too). Problems found here are already in `self.problems`
    /// or are value errors, returned for the status bar.
    fn configured(&self, path: Option<&Path>, language: &str, lang: &Lang) -> (Style, Vec<String>) {
        let mut problems = Vec::new();
        let mut s = Style::for_lang(lang);
        s.apply(&self.default, &mut problems, "[default]");
        // A language's own defaults beat [default]: Go keeps tabs even when
        // [default] says spaces. [language.X] can still change them.
        let own = Style::for_lang(lang);
        let d = lang.defaults;
        if d.tabs.is_some() {
            s.indent = own.indent;
        }
        if d.brace_keep || d.brace_next_line.is_some() {
            s.brace_style = own.brace_style;
        }
        if d.space_in_braces.is_some() {
            s.space_in_braces = own.space_in_braces;
        }
        if d.reindent.is_some() {
            s.reindent = own.reindent;
        }
        s.reindent &= lang.tokens;
        if let Some(l) = self.languages.get(&language.to_lowercase()) {
            s.apply(l, &mut problems, &format!("[language.{language}]"));
        }
        if let Some(path) = path {
            let p = path.to_string_lossy().replace('\\', "/");
            let hit = self.files.iter().find(|(glob, _)| {
                let g = if glob.starts_with('/') || glob.starts_with("**") { glob.clone() } else { format!("**/{glob}") };
                editorconfig::glob_regex(&g).is_some_and(|re| re.is_match(&p))
            });
            if let Some((glob, l)) = hit {
                s.apply(l, &mut problems, &format!("[[file]] {glob}"));
            }
        }
        (s, problems)
    }

    /// The settings for a file, `.editorconfig` included, and what was used.
    pub fn style(&self, path: Option<&Path>, language: &str) -> (Style, Vec<PathBuf>) {
        let lang = lang::for_syntax(language);
        let (mut s, _) = self.configured(path, language, &lang);
        let mut used = Vec::new();
        if self.default.editorconfig != Some(false) {
            if let Some(path) = path {
                let (layer, files) = editorconfig::layer_for(path);
                s.apply(&layer, &mut Vec::new(), ".editorconfig");
                used = files;
            }
        }
        (s, used)
    }

    /// Whether Save formats this file first (from format.toml only, so it
    /// needs no file reads).
    pub fn format_on_save(&self, path: Option<&Path>, language: &str) -> bool {
        let lang = lang::for_syntax(language);
        let (s, _) = self.configured(path, language, &lang);
        s.format && s.format_on_save
    }

    /// What Format File runs, for the palette: "base rules", "rustfmt",
    /// "base rules + ruff".
    pub fn describe(&self, path: Option<&Path>, language: &str) -> String {
        let lang = lang::for_syntax(language);
        let (s, _) = self.configured(path, language, &lang);
        if !s.format {
            return "off for this file".into();
        }
        let mut parts = vec![s.replacer().map_or_else(|| "base rules".to_owned(), |p| p.name().to_owned())];
        parts.extend(s.on_top().map(|p| p.name().to_owned()));
        parts.join(" + ")
    }
}

// ---- running a format ------------------------------------------------------

pub struct Request {
    pub text: String,
    pub path: Option<PathBuf>,
    pub language: String,
    /// Lines to format (0-based, end excluded); None formats the file.
    pub lines: Option<(usize, usize)>,
    pub config: Arc<Config>,
}

#[derive(Debug)]
pub struct Outcome {
    /// The whole new text of the tab.
    pub text: String,
    /// The line ending the tab now saves with, if the settings chose one.
    pub eol: Option<crate::fileio::Eol>,
    /// What ran, for the status bar ("Formatted with base rules + .editorconfig").
    pub summary: String,
}

/// Runs a format on a thread; the answer arrives on the channel.
pub fn start(req: Request) -> mpsc::Receiver<Result<Outcome, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(run(&req));
    });
    rx
}

pub fn run(req: &Request) -> Result<Outcome, String> {
    let lang = lang::for_syntax(&req.language);
    let (style, editorconfigs) = req.config.style(req.path.as_deref(), &req.language);
    if !style.format {
        return Err("Formatting is off for this file (format = false in format.toml)".into());
    }
    let path = req.path.as_deref();
    let mut used: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let whole = req.lines.is_none();
    let mut text = req.text.clone();

    let base = |text: &str, used: &mut Vec<String>| -> Result<String, String> {
        used.push("base rules".into());
        match req.lines {
            None => base_format(text, &lang, &style, false),
            Some((a, b)) => {
                let lines: Vec<&str> = text.split_inclusive('\n').collect();
                let (a, b) = (a.min(lines.len()), b.min(lines.len()));
                let chunk: String = lines[a..b].concat();
                let mut done = base_format(&chunk, &lang, &style, true)?;
                if chunk.ends_with('\n') && !done.ends_with('\n') {
                    done.push('\n');
                }
                Ok(format!("{}{}{}", lines[..a].concat(), done, lines[b..].concat()))
            }
        }
    };

    match style.replacer() {
        Some(p) if whole || p.takes_range() => match p.run(&text, path, req.lines.map(|(a, b)| (a + 1, b))) {
            Ok(out) => {
                text = out;
                used.push(p.name().to_owned());
            }
            Err(Fail::Missing) => {
                notes.push(format!("{} isn't installed", p.name()));
                text = base(&text, &mut used)?;
            }
            Err(Fail::Failed(e)) => return Err(e),
        },
        Some(p) => {
            notes.push(format!("{} formats whole files only", p.name()));
            text = base(&text, &mut used)?;
        }
        None => text = base(&text, &mut used)?,
    }
    for p in style.on_top() {
        if !whole && !p.takes_range() {
            notes.push(format!("{} skipped: whole files only", p.name()));
            continue;
        }
        match p.run(&text, path, req.lines.map(|(a, b)| (a + 1, b))) {
            Ok(out) => {
                text = out;
                used.push(p.name().to_owned());
            }
            Err(Fail::Missing) => notes.push(format!("{} isn't installed, skipped", p.name())),
            Err(Fail::Failed(e)) => return Err(e),
        }
    }
    if !editorconfigs.is_empty() {
        used.push(".editorconfig".into());
    }
    let eol = match style.eol {
        EolStyle::Keep => None,
        EolStyle::Lf => Some(crate::fileio::Eol::Lf),
        EolStyle::Crlf => Some(crate::fileio::Eol::Crlf),
    };
    let mut summary = format!("with {}", used.join(" + "));
    if !notes.is_empty() {
        summary.push_str(&format!(" ({})", notes.join("; ")));
    }
    Ok(Outcome { text, eol, summary })
}

/// The base algorithm on `text`, refused if it would change anything but
/// whitespace.
pub fn base_format(text: &str, lang: &Lang, style: &Style, selection: bool) -> Result<String, String> {
    let (unit, tab_width) = indent_unit(text, lang, style);
    let jsx = matches!(lang.name, "JavaScript" | "TypeScript") && (text.contains("</") || text.contains("/>"));
    let ctx = passes::Ctx { lang, style, unit, tab_width, selection, jsx };
    let out = passes::run(text, &ctx);
    let strip = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    if strip(&out) != strip(text) {
        return Err("Format refused: the base rules would have changed more than whitespace (a bug; the text is unchanged)".into());
    }
    Ok(out)
}

/// The indent step to write: from the settings, else what the file uses.
fn indent_unit(text: &str, lang: &Lang, style: &Style) -> (String, usize) {
    let tab_width = style.tab_width;
    let lines = || text.lines().filter(|l| !l.trim().is_empty());
    let tabs = lines().filter(|l| l.starts_with('\t')).count();
    let spaces = lines().filter(|l| l.starts_with(' ')).count();
    let use_tabs = match style.indent {
        Indent::Tabs => true,
        Indent::Spaces => false,
        Indent::Auto => tabs > spaces || (tabs == 0 && spaces == 0 && lang.defaults.tabs == Some(true)),
    };
    if use_tabs {
        return ("\t".into(), tab_width);
    }
    let size = style.indent_size.unwrap_or_else(|| {
        let widths = lines().filter(|l| !l.starts_with('\t')).map(|l| l.len() - l.trim_start_matches(' ').len());
        passes::detect_unit(widths, lang.defaults.indent_size.unwrap_or(4))
    });
    (" ".repeat(size.clamp(1, 16)), tab_width)
}

pub const TEMPLATE: &str = r##"# Format settings for "Format: Format File" (Alt+Shift+F) and
# "Format: Format Selection". Save this file and the editor picks up the
# change. Order, later winning: [default], a language's own defaults (Go
# uses tabs), [language.X], the first matching [[file]], then the
# project's .editorconfig.

[default]
# indent = "auto"             # "tabs", "spaces", or "auto": keep what the file uses
# indent_size = 4             # spaces per level (auto: found from the file)
# tab_width = 4
# reindent = true             # recompute indentation from brackets
# brace_style = "same_line"   # "next_line" or "keep"
# split_blocks = true         # what follows { on a new line, } on its own line
# one_statement_per_line = true
# space_after_comma = true
# space_after_semicolon = true
# space_after_colon = true    # key: value
# space_in_parens = false     # f(a, b), not f( a, b )
# space_in_braces = true      # { a, b }, not {a, b}
# space_before_brace = true   # if (x) {
# space_around_operators = true
# trim_trailing = true
# final_newline = true
# max_blank_lines = 2
# eol = "keep"                # "lf" or "crlf"
# format_on_save = false
# editorconfig = true         # read the project's .editorconfig files

# Names match the syntax names in the status bar.
# [language.Go]
# indent = "tabs"

# [language.Markdown]
# max_blank_lines = 1

# An external formatter: reads the file on stdin, prints the result.
# {file} is the file's path; {line_start} and {line_end} a selection's lines.
# mode = "replace" runs it instead of the base rules; "on top" after them.
# [language.Rust]
# plugin = { command = "rustfmt --emit stdout --edition 2021", mode = "replace" }
#
# [language.JavaScript]
# plugin = { command = "prettier --stdin-filepath {file}", mode = "replace" }
#
# [language.Python]
# plugins = [
#   { command = "ruff check --select I --fix --stdin-filename {file} -", mode = "on top" },
# ]

# A pattern instead of a language: the first match wins.
# [[file]]
# glob = "**/*.min.js"
# format = false
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_and_problems() {
        let c = Config::parse(
            "[default]\nindent = \"spaces\"\nmax_blank_lines = 1\n[language.Go]\nspace_in_braces = true\n[language.Rust]\nplugin = { command = \"rustfmt\", mode = \"replace\" }\n[[file]]\nglob = \"*.min.js\"\nformat = false\n[language.Python]\nbad_key = 1\n",
        );
        assert_eq!(c.problems.len(), 1, "{:?}", c.problems);
        assert!(c.problems[0].contains("bad_key"));
        let (go, _) = c.configured(Some(Path::new("/p/a.go")), "Go", &lang::for_syntax("Go"));
        assert_eq!(go.indent, Indent::Tabs, "Go's own default beats [default]");
        assert!(go.space_in_braces);
        assert_eq!(go.max_blank_lines, 1);
        assert_eq!(c.describe(None, "Rust"), "rustfmt");
        assert_eq!(c.describe(Some(Path::new("/p/x.min.js")), "JavaScript"), "off for this file");
        assert_eq!(c.describe(Some(Path::new("/p/x.js")), "JavaScript"), "base rules");
        let bad = Config::parse("[default]\nbrace_style = \"sideways\"\n");
        let (_, problems) = bad.configured(None, "C", &lang::for_syntax("C"));
        assert_eq!(problems.len(), 1);
        assert!(Config::parse(TEMPLATE).problems.is_empty());
    }

    #[test]
    fn selection_and_whole_file() {
        let config = Arc::new(Config::default());
        let text = "fn a(){\nlet x=1;\n}\nfn b(){\nlet y=2;\n}\n";
        let req = |lines| Request { text: text.into(), path: None, language: "Rust".into(), lines, config: config.clone() };
        let all = run(&req(None)).unwrap();
        assert_eq!(all.text, "fn a() {\n    let x = 1;\n}\nfn b() {\n    let y = 2;\n}\n");
        let part = run(&req(Some((3, 6)))).unwrap();
        assert_eq!(part.text, "fn a(){\nlet x=1;\n}\nfn b() {\n    let y = 2;\n}\n");
        assert_eq!(part.summary, "with base rules");
    }

    #[test]
    fn indent_unit_follows_the_file() {
        let lang = lang::for_syntax("JavaScript");
        let style = Style::for_lang(&lang);
        assert_eq!(indent_unit("a {\n  b\n}\n", &lang, &style).0, "  ");
        assert_eq!(indent_unit("a {\n\tb\n}\n", &lang, &style).0, "\t");
        assert_eq!(indent_unit("a\n", &lang::for_syntax("Go"), &Style::for_lang(&lang::for_syntax("Go"))).0, "\t");
    }

    #[test]
    fn one_line_json_is_laid_out() {
        let lang = lang::for_syntax("JSON");
        let style = Style::for_lang(&lang);
        let text = r#"{"user":{"id":10482,"active":true,"roles":["admin","editor"],"prefs":{"theme":"dark","language":null},"tags":[],"meta":{},"orders":[{"id":"ORD-901","items":["Keyboard","USB-C Cable"]},{"id":"ORD-902","items":["Mousepad"]}]}}"#;
        let want = r#"{
  "user": {
    "id": 10482,
    "active": true,
    "roles": [
      "admin",
      "editor"
    ],
    "prefs": {
      "theme": "dark",
      "language": null
    },
    "tags": [],
    "meta": {},
    "orders": [
      {
        "id": "ORD-901",
        "items": [
          "Keyboard",
          "USB-C Cable"
        ]
      },
      {
        "id": "ORD-902",
        "items": [
          "Mousepad"
        ]
      }
    ]
  }
}
"#;
        let out = base_format(text, &lang, &style, false).unwrap();
        assert_eq!(out, want);
        // Formatting again changes nothing, and a file indented with 4 keeps 4.
        assert_eq!(base_format(&out, &lang, &style, false).unwrap(), want);
        let four = "{\n    \"a\": [1,2]\n}\n";
        assert_eq!(base_format(four, &lang, &style, false).unwrap(), "{\n    \"a\": [\n        1,\n        2\n    ]\n}\n");
        // Commas and brackets inside strings are text.
        let s = "{\"a\":\"x, {y} [z]\"}";
        assert_eq!(base_format(s, &lang, &style, false).unwrap(), "{\n  \"a\": \"x, {y} [z]\"\n}\n");
    }

    #[cfg(unix)]
    #[test]
    fn plugins_replace_or_run_on_top() {
        let c = Config::parse("[language.Rust]\nplugins = [{ command = \"tr a-z A-Z\", mode = \"on top\" }]\n[language.Go]\nplugin = { command = \"no-such-fmt-xyz\" }\n");
        let config = Arc::new(c);
        let out = run(&Request { text: "fn a(){}\n".into(), path: None, language: "Rust".into(), lines: None, config: config.clone() }).unwrap();
        assert_eq!(out.text, "FN A() {}\n");
        assert_eq!(out.summary, "with base rules + tr");
        let out = run(&Request { text: "func a(){}\n".into(), path: None, language: "Go".into(), lines: None, config }).unwrap();
        assert_eq!(out.text, "func a() {}\n");
        assert!(out.summary.contains("no-such-fmt-xyz isn't installed"), "{}", out.summary);
    }
}

#[cfg(test)]
mod corpus {
    use super::*;

    /// Formats every file listed in `$FORMAT_CORPUS` (one path per line):
    /// the result must be stable on a second run; prints how many lines
    /// changed. `FORMAT_CORPUS=list cargo test -- --ignored --nocapture corpus`
    #[test]
    #[ignore]
    fn corpus() {
        let Ok(list) = std::env::var("FORMAT_CORPUS") else { return };
        let list = std::fs::read_to_string(list).unwrap();
        let config = Arc::new(Config::default());
        for path in list.lines().filter(|l| !l.is_empty()) {
            let Ok(text) = std::fs::read_to_string(path) else { continue };
            let language = match path.rsplit('.').next().unwrap_or("") {
                "rs" => "Rust",
                "py" => "Python",
                "js" => "JavaScript",
                "json" => "JSON",
                "sh" => "Bourne Again Shell (bash)",
                "go" => "Go",
                _ => "Plain Text",
            };
            let req = |text: &str| Request { text: text.into(), path: None, language: language.into(), lines: None, config: config.clone() };
            let once = match run(&req(&text)) {
                Ok(o) => o.text,
                Err(e) => {
                    println!("REFUSED {path}: {e}");
                    continue;
                }
            };
            let twice = run(&req(&once)).unwrap().text;
            if let Ok(dir) = std::env::var("FORMAT_OUT") {
                let name = path.trim_start_matches('/').replace('/', "_");
                std::fs::write(std::path::Path::new(&dir).join(name), &once).unwrap();
            }
            let changed = text.lines().zip(once.lines()).filter(|(a, b)| a != b).count() + text.lines().count().abs_diff(once.lines().count());
            println!("{} {changed:5} / {:5} {path}", if once == twice { "stable  " } else { "UNSTABLE" }, text.lines().count());
            if std::env::var("FORMAT_TOKENS").is_ok_and(|p| path.ends_with(&p)) {
                let toks = tokens::tokenize(&text, &lang::for_syntax(language));
                let lines = tokens::line_numbers(&toks);
                for (k, t) in toks.iter().enumerate() {
                    if matches!(t.kind, tokens::Kind::Str | tokens::Kind::Comment) && t.text.contains('\n') {
                        println!("  {:?} line {} spans {} lines: {:?}", t.kind, lines[k] + 1, t.text.matches('\n').count(), &t.text[..t.text.len().min(50)]);
                    }
                }
            }
            if std::env::var("FORMAT_DIFF").is_ok_and(|p| path.ends_with(&p)) {
                let first = text.lines().zip(once.lines()).position(|(a, b)| a != b).unwrap_or(0);
                for (n, l) in text.lines().enumerate().skip(first.saturating_sub(6)).take(first.min(6)) {
                    println!("    {:4} {l}", n + 1);
                }
                for (a, b) in text.lines().zip(once.lines()).filter(|(a, b)| a != b).take(6) {
                    println!("  - {a}\n  + {b}");
                }
            }
        }
    }
}
