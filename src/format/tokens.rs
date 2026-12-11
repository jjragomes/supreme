//! Splits text into tokens with a language table, so the passes can tell a
//! real `,` or `{` from one inside a string or comment. Concatenating the
//! tokens gives back the text exactly.

use super::lang::Lang;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Spaces and tabs (never a line break).
    Space,
    /// `\n` or `\r\n`.
    Newline,
    /// A name, keyword or number.
    Word,
    /// A string, character or regex literal; may span lines.
    Str,
    /// A comment; a block comment may span lines.
    Comment,
    /// One of `, ; : ( ) [ ] { }`.
    Punct,
    Op,
    /// Anything else (`@`, `#`, `\`).
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tok {
    pub kind: Kind,
    pub text: String,
}

impl Tok {
    pub fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self { kind, text: text.into() }
    }

    /// Not whitespace or a line break.
    pub fn is_code(&self) -> bool {
        !matches!(self.kind, Kind::Space | Kind::Newline)
    }

    pub fn is(&self, kind: Kind, text: &str) -> bool {
        self.kind == kind && self.text == text
    }

    pub fn punct(&self, text: &str) -> bool {
        self.is(Kind::Punct, text)
    }

    pub fn opener(&self) -> bool {
        self.kind == Kind::Punct && matches!(self.text.as_str(), "(" | "[" | "{")
    }

    pub fn closer(&self) -> bool {
        self.kind == Kind::Punct && matches!(self.text.as_str(), ")" | "]" | "}")
    }
}

pub fn tokenize(text: &str, lang: &Lang) -> Vec<Tok> {
    let ops = lang.operators();
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let c = rest.chars().next().unwrap_or('\0');
        let (kind, len) = next(rest, c, lang, &ops, last_code(&out));
        let len = len.max(c.len_utf8());
        out.push(Tok::new(kind, &rest[..len]));
        i += len;
    }
    if lang.macro_rules {
        out = fold_macro_rules(out);
    }
    out
}

/// `r"…"`, `r#"…"#`, `br##"…"##`: the length, if `rest` starts one.
fn raw_string(rest: &str) -> Option<usize> {
    let after_b = rest.strip_prefix('b').unwrap_or(rest);
    let body = after_b.strip_prefix('r')?;
    let hashes = body.len() - body.trim_start_matches('#').len();
    if !body[hashes..].starts_with('"') {
        return None;
    }
    let close = format!("\"{}", "#".repeat(hashes));
    let start = rest.len() - body.len() + hashes + 1;
    Some(rest[start..].find(&close).map_or(rest.len(), |k| start + k + close.len()))
}

/// Folds each `macro_rules! name { … }` body into one string token, so no
/// pass touches its `$($x:expr),*` patterns.
fn fold_macro_rules(toks: Vec<Tok>) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::with_capacity(toks.len());
    let mut k = 0;
    while k < toks.len() {
        let codes: Vec<usize> = toks[k..].iter().enumerate().filter(|(_, t)| t.is_code()).map(|(n, _)| k + n).take(4).collect();
        let starts = toks[k].is(Kind::Word, "macro_rules")
            && codes.len() == 4
            && toks[codes[1]].text == "!"
            && toks[codes[2]].kind == Kind::Word
            && (toks[codes[3]].punct("{") || toks[codes[3]].punct("("));
        if !starts {
            out.push(toks[k].clone());
            k += 1;
            continue;
        }
        let open = codes[3];
        out.extend(toks[k..open].iter().cloned());
        let (o, c) = if toks[open].text == "{" { ("{", "}") } else { ("(", ")") };
        let mut depth = 0;
        let mut end = toks.len() - 1;
        for (n, t) in toks.iter().enumerate().skip(open) {
            if t.punct(o) {
                depth += 1;
            } else if t.punct(c) {
                depth -= 1;
                if depth == 0 {
                    end = n;
                    break;
                }
            }
        }
        out.push(Tok::new(Kind::Str, join(&toks[open..=end])));
        k = end + 1;
    }
    out
}

fn last_code(toks: &[Tok]) -> Option<&Tok> {
    toks.iter().rev().find(|t| t.is_code())
}

fn next(rest: &str, c: char, lang: &Lang, ops: &[&str], prev: Option<&Tok>) -> (Kind, usize) {
    if rest.starts_with("\r\n") {
        return (Kind::Newline, 2);
    }
    if c == '\n' {
        return (Kind::Newline, 1);
    }
    if c == ' ' || c == '\t' || c == '\r' {
        return (Kind::Space, take_space(rest).max(1));
    }
    for lc in lang.line_comments {
        if rest.starts_with(lc) {
            return (Kind::Comment, line_end(rest));
        }
    }
    for (open, close) in lang.block_comments {
        if let Some(after) = rest.strip_prefix(open) {
            let end = after.find(close).map_or(rest.len(), |k| open.len() + k + close.len());
            return (Kind::Comment, end);
        }
    }
    if lang.triple_quotes && (rest.starts_with("\"\"\"") || rest.starts_with("'''")) {
        let q = &rest[..3];
        return (Kind::Str, scan_until(rest, 3, q, true));
    }
    if lang.long_quotes.contains(&c) {
        let mut buf = [0u8; 4];
        // Go's `raw` strings have no escapes; JS templates and Rust strings do.
        let escapes = c != '`' || lang.regex;
        return (Kind::Str, scan_until(rest, 1, c.encode_utf8(&mut buf), escapes));
    }
    if lang.quotes.contains(&c) {
        if c == '\'' && lang.lifetimes && !char_literal(rest) {
            return (Kind::Word, 1 + word_len(&rest[1..], lang));
        }
        return (Kind::Str, scan_line(rest, c));
    }
    if c == '/' && lang.regex && regex_allowed(prev, lang) {
        if let Some(len) = regex_len(rest) {
            return (Kind::Str, len);
        }
    }
    if lang.raw_strings {
        if let Some(len) = raw_string(rest) {
            return (Kind::Str, len);
        }
    }
    // `.25` is a number where a value is expected (`x * .25`, `f(a, .5)`).
    let leading_dot = c == '.' && rest[1..].starts_with(|d: char| d.is_ascii_digit()) && regex_allowed(prev, lang);
    if c.is_ascii_digit() || leading_dot {
        return (Kind::Word, number_len(rest));
    }
    if is_word_char(c, lang) {
        return (Kind::Word, word_len(rest, lang));
    }
    if let Some(op) = ops.iter().find(|op| rest.starts_with(**op)) {
        return (Kind::Op, op.len());
    }
    if matches!(c, ',' | ';' | ':' | '(' | ')' | '[' | ']' | '{' | '}') {
        return (Kind::Punct, 1);
    }
    (Kind::Other, c.len_utf8())
}

fn take_space(rest: &str) -> usize {
    let mut len = 0;
    for (k, ch) in rest.char_indices() {
        match ch {
            ' ' | '\t' => len = k + 1,
            '\r' if !rest[k..].starts_with("\r\n") => len = k + 1,
            _ => break,
        }
    }
    len
}

/// Up to (not including) the line break.
fn line_end(rest: &str) -> usize {
    match rest.find('\n') {
        Some(k) if k > 0 && rest.as_bytes()[k - 1] == b'\r' => k - 1,
        Some(k) => k,
        None => rest.len(),
    }
}

fn is_word_char(c: char, lang: &Lang) -> bool {
    c.is_alphanumeric() || c == '_' || lang.word_chars.contains(&c)
}

fn word_len(rest: &str, lang: &Lang) -> usize {
    rest.find(|ch: char| !is_word_char(ch, lang)).unwrap_or(rest.len())
}

/// `12`, `0x1F`, `1.5e-3`, `10_000u32`: the sign after an exponent belongs to it.
fn number_len(rest: &str) -> usize {
    let b = rest.as_bytes();
    let hex = rest.starts_with("0x") || rest.starts_with("0X");
    let mut k = 0;
    while k < b.len() {
        let ch = b[k];
        let digit_next = b.get(k + 1).is_some_and(u8::is_ascii_digit);
        let part = ch.is_ascii_alphanumeric()
            || ch == b'_'
            || (ch == b'.' && digit_next && !rest[..k].contains('.'))
            || ((ch == b'-' || ch == b'+') && !hex && k > 0 && matches!(b[k - 1], b'e' | b'E') && digit_next);
        if !part {
            break;
        }
        k += 1;
    }
    k.max(1)
}

/// A string on one line: up to the closing quote, or the line's end if it
/// never closes (so a stray quote can't swallow the file).
fn scan_line(rest: &str, quote: char) -> usize {
    let mut esc = false;
    for (k, ch) in rest.char_indices().skip(1) {
        if ch == '\n' {
            return line_end(rest);
        }
        if esc {
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == quote {
            return k + 1;
        }
    }
    rest.len()
}

/// A string that may span lines, from `skip` bytes in to the end of `close`.
fn scan_until(rest: &str, skip: usize, close: &str, escapes: bool) -> usize {
    let mut k = skip;
    while k < rest.len() {
        let tail = &rest[k..];
        if escapes && tail.starts_with('\\') {
            k += 1 + tail[1..].chars().next().map_or(0, char::len_utf8);
            continue;
        }
        if tail.starts_with(close) {
            return k + close.len();
        }
        k += tail.chars().next().map_or(1, char::len_utf8);
    }
    rest.len()
}

/// `'a'`, `'\n'`, `'\u{1F600}'` rather than the lifetime `'a`.
fn char_literal(rest: &str) -> bool {
    let mut chars = rest.chars().skip(1);
    match chars.next() {
        Some('\\') => true,
        Some(_) => chars.next() == Some('\''),
        None => false,
    }
}

/// A `/` starts a regex where a value is expected, not after one.
fn regex_allowed(prev: Option<&Tok>, lang: &Lang) -> bool {
    match prev {
        None => true,
        Some(t) => match t.kind {
            Kind::Op | Kind::Other => true,
            Kind::Punct => !matches!(t.text.as_str(), ")" | "]" | "}"),
            Kind::Word => lang.is_keyword(&t.text),
            _ => false,
        },
    }
}

fn regex_len(rest: &str) -> Option<usize> {
    if rest.starts_with("//") || rest.starts_with("/*") {
        return None;
    }
    let (mut esc, mut class) = (false, false);
    for (k, ch) in rest.char_indices().skip(1) {
        match ch {
            '\n' => return None,
            _ if esc => esc = false,
            '\\' => esc = true,
            '[' => class = true,
            ']' => class = false,
            '/' if !class => {
                let flags = rest[k + 1..].find(|f: char| !f.is_ascii_alphabetic()).unwrap_or(rest.len() - k - 1);
                return Some(k + 1 + flags);
            }
            _ => {}
        }
    }
    None
}

/// Index ranges of each line's tokens, without the line break.
pub fn lines(toks: &[Tok]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (k, t) in toks.iter().enumerate() {
        if t.kind == Kind::Newline {
            out.push(start..k);
            start = k + 1;
        }
    }
    out.push(start..toks.len());
    out
}

/// For each line, whether it starts inside a string (its text is content,
/// not layout) or inside a block comment.
pub fn line_starts(toks: &[Tok]) -> Vec<Inside> {
    let mut out = vec![Inside::Code];
    for t in toks {
        if t.kind == Kind::Newline {
            out.push(Inside::Code);
        }
        let breaks = t.text.matches('\n').count();
        if breaks > 0 && t.kind != Kind::Newline {
            let inside = if t.kind == Kind::Str { Inside::Str } else { Inside::Comment };
            for _ in 0..breaks {
                out.push(inside);
            }
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Inside {
    Code,
    Str,
    Comment,
}

/// Each `{`'s matching `}` and back, ignoring other brackets.
pub fn brace_pairs(toks: &[Tok]) -> Vec<Option<usize>> {
    let mut pair = vec![None; toks.len()];
    let mut stack = Vec::new();
    for (k, t) in toks.iter().enumerate() {
        if t.punct("{") {
            stack.push(k);
        } else if t.punct("}") {
            if let Some(o) = stack.pop() {
                pair[o] = Some(k);
                pair[k] = Some(o);
            }
        }
    }
    pair
}

/// The line number of every token.
pub fn line_numbers(toks: &[Tok]) -> Vec<usize> {
    let mut n = 0;
    toks.iter()
        .map(|t| {
            let here = n;
            n += t.text.matches('\n').count();
            here
        })
        .collect()
}

pub fn join(toks: &[Tok]) -> String {
    toks.iter().map(|t| t.text.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::super::lang::for_syntax;
    use super::*;

    fn kinds(text: &str, lang: &str) -> Vec<(Kind, String)> {
        tokenize(text, &for_syntax(lang)).into_iter().filter(Tok::is_code).map(|t| (t.kind, t.text)).collect()
    }

    #[test]
    fn round_trips_and_keeps_strings_whole() {
        for (text, lang) in [
            ("let s = \"a, {b}\"; // c, d\r\nx", "Rust"),
            ("const r = /a,b[/]/g; f(`x ${y}\n,`)", "JavaScript"),
            ("s = '''a,\n{b}'''\n", "Python"),
            ("fn f<'a>(x: &'a str) -> char { 'x' }", "Rust"),
            ("let s = r##\"a \"# {b}\"##; macro_rules! m { ($x:expr),* => {{ $x }} }", "Rust"),
            ("unterminated \"string\nnext, line", "C"),
        ] {
            let toks = tokenize(text, &for_syntax(lang));
            assert_eq!(join(&toks), text);
        }
        let k = kinds("let s = \"a, {b}\"; // c, d", "Rust");
        assert!(k.contains(&(Kind::Str, "\"a, {b}\"".into())));
        assert!(k.contains(&(Kind::Comment, "// c, d".into())));
        let k = kinds("fn f<'a>(x: &'a str) -> char { 'x' }", "Rust");
        assert!(k.contains(&(Kind::Word, "'a".into())));
        assert!(k.contains(&(Kind::Str, "'x'".into())));
        let k = kinds("let s = r#\"a, \"{b}\"#; macro_rules! m { ($x:expr) => {} } x", "Rust");
        assert!(k.contains(&(Kind::Str, "r#\"a, \"{b}\"#".into())));
        assert!(k.contains(&(Kind::Str, "{ ($x:expr) => {} }".into())));
        let k = kinds("x = a / b / c; y = /re/i", "JavaScript");
        assert_eq!(k.iter().filter(|t| t.0 == Kind::Str).count(), 1);
    }

    #[test]
    fn numbers_and_operators() {
        let k = kinds("a<<=1e-5+0x1E-2", "C");
        let texts: Vec<&str> = k.iter().map(|t| t.1.as_str()).collect();
        assert_eq!(texts, ["a", "<<=", "1e-5", "+", "0x1E", "-", "2"]);
    }

    #[test]
    fn lines_inside_strings_are_marked() {
        let toks = tokenize("a = `x\ny`\n/* c\n d */\nz", &for_syntax("JavaScript"));
        assert_eq!(line_starts(&toks), [Inside::Code, Inside::Str, Inside::Code, Inside::Comment, Inside::Code]);
    }
}
