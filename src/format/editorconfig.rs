//! `.editorconfig` support: the files from a file's folder up to the root
//! (or to one with `root = true`), their sections matched against the file,
//! turned into a settings layer. Unknown keys are ignored, as the format
//! asks.

use std::path::{Path, PathBuf};

use super::Layer;

/// The settings `.editorconfig` files give a file, and the files that gave
/// them (for the status message).
pub fn layer_for(path: &Path) -> (Layer, Vec<PathBuf>) {
    let mut files = Vec::new();
    let mut dir = path.parent();
    while let Some(d) = dir {
        let candidate = d.join(".editorconfig");
        if let Ok(text) = std::fs::read_to_string(&candidate) {
            let root = is_root(&text);
            files.push((candidate, text));
            if root {
                break;
            }
        }
        dir = d.parent();
    }
    let mut layer = Layer::default();
    let mut used = Vec::new();
    // Nearest file wins: apply from the outermost in.
    for (file, text) in files.iter().rev() {
        let base = file.parent().unwrap_or(Path::new(""));
        if apply(&mut layer, text, base, path) {
            used.push(file.clone());
        }
    }
    (layer, used)
}

fn is_root(text: &str) -> bool {
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            return false;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case("root") && v.trim().eq_ignore_ascii_case("true") {
                return true;
            }
        }
    }
    false
}

/// Applies the sections of one file that match `path`; true if any did.
fn apply(layer: &mut Layer, text: &str, base: &Path, path: &Path) -> bool {
    let rel = path.strip_prefix(base).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let mut active = false;
    let mut any = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            active = matches(section, &rel);
            continue;
        }
        if !active {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().to_ascii_lowercase();
        any = true;
        let flag = || match value.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
        match key.as_str() {
            "indent_style" => layer.indent = Some(value.clone()).filter(|v| v == "tab" || v == "space").map(|v| if v == "tab" { "tabs".into() } else { "spaces".into() }),
            "indent_size" if value == "tab" => layer.indent_size = None,
            "indent_size" => layer.indent_size = value.parse().ok().or(layer.indent_size),
            "tab_width" => layer.tab_width = value.parse().ok().or(layer.tab_width),
            "end_of_line" => layer.eol = Some(value.clone()).filter(|v| v == "lf" || v == "crlf").or(layer.eol.take()),
            "trim_trailing_whitespace" => layer.trim_trailing = flag().or(layer.trim_trailing),
            "insert_final_newline" => layer.final_newline = flag().or(layer.final_newline),
            _ => {}
        }
    }
    any
}

/// Whether an `.editorconfig` section pattern matches a path relative to the
/// file's folder: a pattern without `/` matches the file name at any depth.
pub fn matches(pattern: &str, rel: &str) -> bool {
    let pattern = pattern.trim();
    let full = if pattern.contains('/') { pattern.trim_start_matches('/').to_owned() } else { format!("**/{pattern}") };
    glob_regex(&full).is_some_and(|re| re.is_match(rel))
}

/// `*` (no `/`), `**`, `?`, `[abc]`, `[!abc]`, `{a,b}` as a regex.
pub fn glob_regex(glob: &str) -> Option<regex::Regex> {
    let mut re = String::from("^");
    let chars: Vec<char> = glob.chars().collect();
    let mut i = 0;
    let mut braces = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '*' if chars.get(i + 1) == Some(&'*') => {
                if chars.get(i + 2) == Some(&'/') {
                    re.push_str("(?:.*/)?");
                    i += 3;
                    continue;
                }
                re.push_str(".*");
                i += 2;
                continue;
            }
            '*' => re.push_str("[^/]*"),
            '?' => re.push_str("[^/]"),
            '[' => {
                let close = chars[i + 1..].iter().position(|&c| c == ']').map(|p| p + i + 1);
                match close {
                    Some(end) => {
                        let inner: String = chars[i + 1..end].iter().collect();
                        let inner = inner.strip_prefix('!').map_or(inner.clone(), |rest| format!("^{rest}"));
                        re.push('[');
                        re.push_str(&inner.replace('\\', "\\\\"));
                        re.push(']');
                        i = end + 1;
                        continue;
                    }
                    None => re.push_str("\\["),
                }
            }
            '{' => {
                braces += 1;
                re.push_str("(?:");
            }
            '}' if braces > 0 => {
                braces -= 1;
                re.push(')');
            }
            ',' if braces > 0 => re.push('|'),
            '\\' if i + 1 < chars.len() => {
                re.push_str(&regex::escape(&chars[i + 1].to_string()));
                i += 2;
                continue;
            }
            _ => re.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    re.push('$');
    regex::Regex::new(&re).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        assert!(matches("*", "src/a.rs"));
        assert!(matches("*.{js,ts}", "web/app.ts"));
        assert!(!matches("*.{js,ts}", "web/app.rs"));
        assert!(matches("src/**.rs", "src/a/b.rs"));
        assert!(matches("/Makefile", "Makefile"));
        assert!(!matches("/Makefile", "sub/Makefile"));
        assert!(matches("[Mm]akefile", "x/makefile"));
    }

    #[test]
    fn nearest_file_wins_and_root_stops() {
        let dir = std::env::temp_dir().join(format!("supreme-ec-{}", std::process::id()));
        let sub = dir.join("proj").join("src");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.join(".editorconfig"), "[*]\nindent_style = tab\n").unwrap();
        std::fs::write(dir.join("proj").join(".editorconfig"), "root = true\n[*]\nindent_style = space\nindent_size = 2\n[*.md]\ntrim_trailing_whitespace = false\n").unwrap();
        std::fs::write(sub.join(".editorconfig"), "[*.js]\nindent_size = 4\n").unwrap();
        let (layer, used) = layer_for(&sub.join("a.js"));
        assert_eq!(layer.indent.as_deref(), Some("spaces"));
        assert_eq!(layer.indent_size, Some(4));
        assert_eq!(used.len(), 2, "the file above root = true is not read");
        let (layer, _) = layer_for(&sub.join("b.md"));
        assert_eq!(layer.trim_trailing, Some(false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
