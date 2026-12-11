//! The base algorithm: small passes run in a fixed order, each a function
//! from text to text that only moves whitespace and line breaks. A language
//! changes the result through its table (`lang.rs`) and the settings, never
//! with a formatter of its own.

use super::lang::{Cases, Lang};
use super::tokens::{self, Inside, Kind, Tok};
use super::{BraceStyle, Style};

pub struct Ctx<'a> {
    pub lang: &'a Lang,
    pub style: &'a Style,
    /// One indent level: a tab or N spaces.
    pub unit: String,
    pub tab_width: usize,
    /// Formatting a selection: indentation stays relative to its first
    /// line, and the file's final newline isn't touched.
    pub selection: bool,
    /// JavaScript with JSX in it: `=` and `{ }` inside tags aren't code
    /// spacing, so the operator pass stays off.
    pub jsx: bool,
}

pub trait Pass {
    fn enabled(&self, ctx: &Ctx) -> bool;
    fn apply(&self, text: &str, ctx: &Ctx) -> String;
}

/// The passes in the order they run: each later one sees the layout the
/// earlier ones made.
pub fn base() -> Vec<Box<dyn Pass>> {
    vec![
        Box::new(LineEndings),
        Box::new(BraceLines),
        Box::new(ValueLines),
        Box::new(StatementLines),
        Box::new(Spacing(Rules::Punctuation)),
        Box::new(Spacing(Rules::Braces)),
        Box::new(Spacing(Rules::Operators)),
        Box::new(Reindent),
        Box::new(TrailingWhitespace),
        Box::new(BlankLines),
        Box::new(FinalNewline),
    ]
}

pub fn run(text: &str, ctx: &Ctx) -> String {
    let mut text = text.to_owned();
    for pass in base() {
        if pass.enabled(ctx) {
            text = pass.apply(&text, ctx);
        }
    }
    text
}

// ---- 1. Line endings ------------------------------------------------------

/// Editing text has `\n` endings; a mixed file keeps some `\r\n`. With an
/// `eol` setting they all become `\n`, and the tab saves with that ending.
struct LineEndings;

impl Pass for LineEndings {
    fn enabled(&self, ctx: &Ctx) -> bool {
        ctx.style.eol != super::EolStyle::Keep
    }
    fn apply(&self, text: &str, _: &Ctx) -> String {
        text.replace("\r\n", "\n")
    }
}

// ---- shared: line breaks inserted between tokens --------------------------

#[derive(Default, Clone, Copy)]
struct Break {
    before: bool,
    after: bool,
    /// Join this token to the previous code token's line, after one space.
    join: bool,
}

/// Rebuilds the text with the breaks applied. A new line copies the
/// indentation of the line it was split from; Re-indent fixes it later.
fn emit(toks: &[Tok], breaks: &[Break]) -> String {
    let mut out: Vec<Tok> = Vec::with_capacity(toks.len() + 16);
    let mut k = 0;
    while k < toks.len() {
        let b = breaks[k];
        if b.join {
            while out.last().is_some_and(|t| !t.is_code()) {
                out.pop();
            }
            out.push(Tok::new(Kind::Space, " "));
        } else if b.before {
            new_line(&mut out);
        }
        out.push(toks[k].clone());
        k += 1;
        if b.after {
            new_line(&mut out);
            while k < toks.len() && toks[k].kind == Kind::Space {
                k += 1;
            }
        }
    }
    tokens::join(&out)
}

fn new_line(out: &mut Vec<Tok>) {
    while out.last().is_some_and(|t| t.kind == Kind::Space) {
        out.pop();
    }
    let start = out.iter().rposition(|t| t.kind == Kind::Newline).map_or(0, |n| n + 1);
    let indent = out.get(start).filter(|t| t.kind == Kind::Space).map(|t| t.text.clone());
    out.push(Tok::new(Kind::Newline, "\n"));
    if let Some(indent) = indent {
        out.push(Tok::new(Kind::Space, indent));
    }
}

/// The next code token on the same line, if any.
fn next_on_line(toks: &[Tok], k: usize) -> Option<usize> {
    toks.iter().enumerate().skip(k + 1).take_while(|(_, t)| t.kind != Kind::Newline).find(|(_, t)| t.is_code()).map(|(n, _)| n)
}

/// The previous code token on the same line, if any.
fn prev_on_line(toks: &[Tok], k: usize) -> Option<usize> {
    toks[..k].iter().rposition(|t| t.is_code() || t.kind == Kind::Newline).filter(|&n| toks[n].is_code())
}

fn prev_code(toks: &[Tok], k: usize) -> Option<usize> {
    toks[..k].iter().rposition(Tok::is_code)
}

/// Lines (by number) that start with `#` in a language with a preprocessor.
fn preprocessor_lines(toks: &[Tok], lang: &Lang) -> Vec<bool> {
    let line = tokens::line_numbers(toks);
    let mut out = vec![false; line.last().map_or(1, |l| l + 1) + 1];
    if !lang.preprocessor {
        return out;
    }
    let mut seen = usize::MAX;
    for (k, t) in toks.iter().enumerate() {
        if t.is_code() && line[k] != seen {
            seen = line[k];
            out[line[k]] = t.text.starts_with('#');
        }
    }
    out
}

/// A `{` that opens a block rather than a value: after `)`, a keyword, or
/// (in most languages) a name, as in `Foo {`.
fn opens_block(toks: &[Tok], brace: usize, lang: &Lang) -> bool {
    let Some(p) = prev_code(toks, brace) else { return false };
    let t = &toks[p];
    if t.punct(")") {
        return true;
    }
    // `-> Vec<T> {`, `class A<T> {`
    if t.is(Kind::Op, ">") && lang.brace_after_word {
        return true;
    }
    if t.kind != Kind::Word {
        return false;
    }
    if lang.brace_after_word || lang.is_keyword(&t.text) {
        return true;
    }
    // Go: `if x {` is a block, `T{1, 2}` a value.
    let start = toks[..brace].iter().rposition(|t| t.kind == Kind::Newline).map_or(0, |n| n + 1);
    toks[start..brace].iter().find(|t| t.is_code()).is_some_and(|f| matches!(f.text.as_str(), "if" | "for" | "switch" | "select" | "else"))
}

// ---- 2. Brace lines -------------------------------------------------------

struct BraceLines;

impl Pass for BraceLines {
    fn enabled(&self, ctx: &Ctx) -> bool {
        ctx.lang.tokens && ctx.lang.braces && (ctx.style.split_blocks || ctx.style.brace_style != BraceStyle::Keep)
    }
    fn apply(&self, text: &str, ctx: &Ctx) -> String {
        let toks = tokens::tokenize(text, ctx.lang);
        let pairs = tokens::brace_pairs(&toks);
        let line = tokens::line_numbers(&toks);
        let pre = preprocessor_lines(&toks, ctx.lang);
        let mut breaks = vec![Break::default(); toks.len()];
        for (k, t) in toks.iter().enumerate() {
            if pre.get(line[k]).copied().unwrap_or(false) {
                continue;
            }
            let spans = pairs[k].is_some_and(|other| line[other] != line[k]);
            if t.punct("{") && spans {
                if ctx.style.split_blocks && next_on_line(&toks, k).is_some_and(|n| toks[n].kind != Kind::Comment && !toks[n].punct("{")) {
                    breaks[k].after = true;
                }
                let before = prev_on_line(&toks, k);
                match ctx.style.brace_style {
                    BraceStyle::SameLine if before.is_none() => {
                        // `{` alone at the start of a line: join it to the line above.
                        if let Some(p) = prev_code(&toks, k) {
                            let joinable = (toks[p].punct(")") || toks[p].kind == Kind::Word)
                                && line[p] + 1 == line[k]
                                && !pre.get(line[p]).copied().unwrap_or(false)
                                && one_line_header(&toks, p, &line);
                            if joinable {
                                breaks[k].join = true;
                            }
                        }
                    }
                    BraceStyle::NextLine if before.is_some() && opens_block(&toks, k, ctx.lang) => breaks[k].before = true,
                    _ => {}
                }
            } else if t.punct("}") && spans && ctx.style.split_blocks && prev_on_line(&toks, k).is_some() {
                breaks[k].before = true;
            }
        }
        emit(&toks, &breaks)
    }
}

/// The line holding token `p` is a whole statement header on its own: the
/// line before it ended a statement or block. After a header that spans
/// lines (`if a\n    || b`), a `{` on its own line stays there, as rustfmt
/// and most C styles write it.
fn one_line_header(toks: &[Tok], p: usize, line: &[usize]) -> bool {
    let start = toks[..p].iter().rposition(|t| t.kind == Kind::Newline).map_or(0, |n| n + 1);
    let first = toks[start..=p].iter().find(|t| t.is_code());
    if first.is_some_and(continues) {
        return false;
    }
    let before = toks[..start].iter().rposition(|t| t.is_code() && t.kind != Kind::Comment);
    match before {
        None => true,
        Some(b) => line[b] < line[p] && (toks[b].punct(";") || toks[b].punct("{") || toks[b].punct("}") || toks[b].kind == Kind::Comment),
    }
}

// ---- 2b. Value lines (data) -----------------------------------------------

/// Lays data out one value per line (languages with `expand`, like JSON):
/// a non-empty `{` or `[` ends its line, its closer starts one, and each
/// `,` inside them ends one. Empty `{}` and `[]` stay as they are, and a
/// comment at the end of a line stays there.
struct ValueLines;

impl Pass for ValueLines {
    fn enabled(&self, ctx: &Ctx) -> bool {
        ctx.lang.tokens && ctx.lang.expand && ctx.style.split_blocks
    }
    fn apply(&self, text: &str, ctx: &Ctx) -> String {
        let toks = tokens::tokenize(text, ctx.lang);
        let mut breaks = vec![Break::default(); toks.len()];
        // Whether each open `{`/`[` holds anything (and so is laid out).
        let mut open: Vec<bool> = Vec::new();
        let next_code = |k: usize| toks.iter().skip(k + 1).find(|t| t.is_code());
        // Something other than a comment follows on this line.
        let more_on_line = |k: usize| next_on_line(&toks, k).is_some_and(|n| toks[n].kind != Kind::Comment);
        for (k, t) in toks.iter().enumerate() {
            if t.punct("{") || t.punct("[") {
                let full = next_code(k).is_some_and(|n| !n.closer());
                open.push(full);
                if full && more_on_line(k) {
                    breaks[k].after = true;
                }
            } else if t.punct("}") || t.punct("]") {
                if open.pop().unwrap_or(false) && prev_on_line(&toks, k).is_some() {
                    breaks[k].before = true;
                }
            } else if t.punct(",") && open.last().copied().unwrap_or(false) && more_on_line(k) && !next_code(k).is_some_and(Tok::closer) {
                breaks[k].after = true;
            }
        }
        emit(&toks, &breaks)
    }
}

// ---- 3. Statement lines ---------------------------------------------------

struct StatementLines;

impl Pass for StatementLines {
    fn enabled(&self, ctx: &Ctx) -> bool {
        ctx.lang.tokens && ctx.lang.statements && ctx.style.one_statement_per_line
    }
    fn apply(&self, text: &str, ctx: &Ctx) -> String {
        let toks = tokens::tokenize(text, ctx.lang);
        let pairs = tokens::brace_pairs(&toks);
        let line = tokens::line_numbers(&toks);
        let pre = preprocessor_lines(&toks, ctx.lang);
        let mut breaks = vec![Break::default(); toks.len()];
        // Bracket depth inside the current `{ }`; each block starts at 0.
        let mut depth = 0usize;
        let mut blocks: Vec<(usize, usize)> = Vec::new(); // (brace index, depth outside it)
        // A `for`/`if` header line (Go: `for i := 0; i < n; i++ {`) keeps its `;`.
        let mut header_line = None;
        for (k, t) in toks.iter().enumerate() {
            if t.kind == Kind::Word && prev_on_line(&toks, k).is_none() && matches!(t.text.as_str(), "for" | "if" | "switch" | "while") {
                header_line = Some(line[k]);
            }
            match (t.kind, t.text.as_str()) {
                (Kind::Punct, "(" | "[") => depth += 1,
                (Kind::Punct, ")" | "]") => depth = depth.saturating_sub(1),
                (Kind::Punct, "{") => {
                    if header_line == Some(line[k]) {
                        header_line = None;
                    }
                    blocks.push((k, depth));
                    depth = 0;
                }
                (Kind::Punct, "}") => depth = blocks.pop().map_or(0, |(_, d)| d),
                (Kind::Punct, ";") => {
                    let one_line_block = blocks.last().is_some_and(|&(b, _)| pairs[b].is_some_and(|c| line[c] == line[b]));
                    let split = depth == 0
                        && !one_line_block
                        && header_line != Some(line[k])
                        && !pre.get(line[k]).copied().unwrap_or(false)
                        && next_on_line(&toks, k).is_some_and(|n| toks[n].kind != Kind::Comment && !toks[n].punct("}"));
                    if split {
                        breaks[k].after = true;
                    }
                }
                _ => {}
            }
        }
        emit(&toks, &breaks)
    }
}

// ---- 4-6. Spacing within a line --------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rules {
    /// `, ; :` and the inside of `( ) [ ] { }`.
    Punctuation,
    /// Space before a block's `{`; none between a call's name and `(`.
    Braces,
    Operators,
}

struct Spacing(Rules);

impl Pass for Spacing {
    fn enabled(&self, ctx: &Ctx) -> bool {
        ctx.lang.tokens
            && match self.0 {
                Rules::Punctuation => true,
                Rules::Braces => true,
                Rules::Operators => ctx.style.space_around_operators && !ctx.jsx,
            }
    }
    fn apply(&self, text: &str, ctx: &Ctx) -> String {
        let toks = tokens::tokenize(text, ctx.lang);
        let facts = Facts::new(&toks, ctx.lang);
        let pre = preprocessor_lines(&toks, ctx.lang);
        let mut line = 0;
        let mut out = String::with_capacity(text.len() + text.len() / 16);
        let mut prev: Option<usize> = None;
        let mut pending = String::new();
        for (k, t) in toks.iter().enumerate() {
            match t.kind {
                Kind::Newline => {
                    out.push_str(&pending);
                    pending.clear();
                    out.push_str(&t.text);
                    prev = None;
                    line += 1;
                }
                Kind::Space if prev.is_some() => pending.push_str(&t.text),
                Kind::Space => out.push_str(&t.text),
                _ => {
                    if let Some(a) = prev {
                        let gap = if pre.get(line).copied().unwrap_or(false) { None } else { self.gap(&toks, a, k, &facts, ctx) };
                        match gap {
                            Some(s) => out.push_str(s),
                            None => out.push_str(&pending),
                        }
                    }
                    pending.clear();
                    out.push_str(&t.text);
                    line += t.text.matches('\n').count();
                    prev = Some(k);
                }
            }
        }
        out.push_str(&pending);
        out
    }
}

/// What each token is, found in one pass over the code: unary or binary,
/// a ternary `:`, inside `[ ]` or `( )`.
struct Facts {
    /// `{` `}` of a Rust path list, `use a::{b, c}`: written tight.
    path_brace: Vec<bool>,
    /// `{` `}` whose partner is on the same line (`{ a }`); a `}` whose `{`
    /// is elsewhere (or outside a selection) keeps its spacing.
    same_line: Vec<bool>,
    /// A generator's `*` (`function*`, `yield*`, `*gen()`): left as written.
    star: Vec<bool>,
    unary: Vec<bool>,
    ternary: Vec<bool>,
    in_square: Vec<bool>,
    in_paren: Vec<bool>,
}

impl Facts {
    fn new(toks: &[Tok], lang: &Lang) -> Self {
        let n = toks.len();
        let pairs = tokens::brace_pairs(toks);
        let line = tokens::line_numbers(toks);
        let same_line = (0..n).map(|k| pairs[k].is_some_and(|o| line[o] == line[k])).collect();
        let mut f = Facts { path_brace: vec![false; n], same_line, star: vec![false; n], unary: vec![false; n], ternary: vec![false; n], in_square: vec![false; n], in_paren: vec![false; n] };
        let mut stack: Vec<char> = Vec::new();
        let mut braces: Vec<usize> = Vec::new();
        let mut open_q = 0usize;
        let q_spaced = lang.spaced.contains(&"?");
        let mut prev: Option<&Tok> = None;
        for (k, t) in toks.iter().enumerate() {
            if !t.is_code() || t.kind == Kind::Comment {
                continue;
            }
            f.in_square[k] = stack.last() == Some(&'[');
            f.in_paren[k] = stack.last() == Some(&'(');
            match (t.kind, t.text.as_str()) {
                (Kind::Punct, "(") => stack.push('('),
                (Kind::Punct, "[") => stack.push('['),
                (Kind::Punct, "{") => {
                    stack.push('{');
                    braces.push(k);
                    f.path_brace[k] = prev.is_some_and(|p| p.is(Kind::Op, "::"));
                    open_q = 0;
                }
                (Kind::Punct, ")" | "]") => {
                    stack.pop();
                }
                (Kind::Punct, "}") => {
                    stack.pop();
                    f.path_brace[k] = braces.pop().is_some_and(|o| f.path_brace[o]);
                    open_q = 0;
                }
                (Kind::Punct, ";") => open_q = 0,
                (Kind::Op, "?") if q_spaced || toks.get(k.wrapping_sub(1)).is_some_and(|s| s.kind == Kind::Space) => open_q += 1,
                (Kind::Punct, ":") if open_q > 0 => {
                    open_q -= 1;
                    f.ternary[k] = true;
                }
                _ => {}
            }
            if t.is(Kind::Op, "*") && lang.regex {
                f.star[k] = prev.is_some_and(|p| p.is(Kind::Word, "function") || p.is(Kind::Word, "yield")) || value_expected(prev, lang);
            }
            if t.kind == Kind::Op {
                let op = t.text.as_str();
                f.unary[k] = (lang.prefix.contains(&op) || lang.either.contains(&op)) && value_expected(prev, lang);
            }
            prev = Some(t);
        }
        f
    }
}

/// True where an operator would start a value (`= -1`, `(-1`, `return -1`).
fn value_expected(prev: Option<&Tok>, lang: &Lang) -> bool {
    match prev {
        None => true,
        Some(p) => match p.kind {
            Kind::Op => !matches!(p.text.as_str(), "++" | "--" | "?" | "!!"),
            Kind::Punct => !matches!(p.text.as_str(), ")" | "]" | "}"),
            Kind::Word => lang.before_value(&p.text),
            Kind::Other => true,
            _ => false,
        },
    }
}

impl Spacing {
    /// The whitespace to put between tokens `a` and `b` on one line, or
    /// None to keep what's there.
    fn gap(&self, toks: &[Tok], a: usize, b: usize, f: &Facts, ctx: &Ctx) -> Option<&'static str> {
        let (ta, tb) = (&toks[a], &toks[b]);
        if ta.kind == Kind::Comment || tb.kind == Kind::Comment {
            return None;
        }
        match self.0 {
            Rules::Punctuation => punctuation(ta, tb, a, b, f, ctx),
            Rules::Braces => braces(toks, ta, tb, b, ctx),
            Rules::Operators => operators(ta, tb, a, b, f, ctx),
        }
    }
}

fn space(on: bool) -> Option<&'static str> {
    Some(if on { " " } else { "" })
}

fn punctuation(ta: &Tok, tb: &Tok, a: usize, b: usize, f: &Facts, ctx: &Ctx) -> Option<&'static str> {
    let st = ctx.style;
    if tb.punct(",") || tb.punct(";") {
        return Some("");
    }
    if ta.punct(",") {
        return if tb.closer() { None } else { st.space_after_comma.then_some(" ") };
    }
    if ta.punct(";") {
        return match tb.text.as_str() {
            ")" | "]" | ";" => Some(""),
            "}" => space(st.space_in_braces),
            _ => st.space_after_semicolon.then_some(" "),
        };
    }
    if ctx.lang.colon {
        if tb.punct(":") && !f.ternary[b] && !f.in_square[b] {
            return Some("");
        }
        if ta.punct(":") && !f.ternary[a] && !f.in_square[a] {
            return if tb.closer() { None } else { st.space_after_colon.then_some(" ") };
        }
    }
    let round = |t: &Tok| t.punct("(") || t.punct("[");
    let round_close = |t: &Tok| t.punct(")") || t.punct("]");
    if round(ta) {
        return if round_close(tb) { Some("") } else { space(st.space_in_parens) };
    }
    if round_close(tb) {
        return space(st.space_in_parens);
    }
    if ta.punct("{") {
        return if tb.punct("}") || f.path_brace[a] { Some("") } else { space(st.space_in_braces) };
    }
    if tb.punct("}") {
        return if f.path_brace[b] {
            Some("")
        } else if f.same_line[b] {
            space(st.space_in_braces)
        } else {
            None
        };
    }
    None
}

fn braces(toks: &[Tok], ta: &Tok, tb: &Tok, b: usize, ctx: &Ctx) -> Option<&'static str> {
    if tb.punct("{") && ctx.style.space_before_brace && opens_block(toks, b, ctx.lang) {
        return Some(" ");
    }
    // `if (x)`, `while (x)`: one space after a control keyword (not a
    // method that happens to share its name, as in `m.lock()`).
    let method = prev_code(toks, b)
        .and_then(|a| prev_code(toks, a))
        .is_some_and(|p| toks[p].kind == Kind::Op && matches!(toks[p].text.as_str(), "." | "::" | "->" | "?."));
    if tb.punct("(") && ta.kind == Kind::Word && ctx.lang.braces && CONTROL.contains(&ta.text.as_str()) && !method {
        return Some(" ");
    }
    if method && tb.punct("(") && ta.kind == Kind::Word {
        return Some("");
    }
    // A call: `print (x)` → `print(x)`; other keywords keep theirs.
    if tb.punct("(") && ta.kind == Kind::Word && !ctx.lang.is_keyword(&ta.text) && !ta.text.starts_with(|c: char| c.is_ascii_digit()) {
        return Some("");
    }
    None
}

const CONTROL: &[&str] = &["if", "for", "while", "switch", "catch", "foreach", "lock", "using", "fixed", "synchronized"];

fn operators(ta: &Tok, tb: &Tok, a: usize, b: usize, f: &Facts, ctx: &Ctx) -> Option<&'static str> {
    let lang = ctx.lang;
    if tb.punct(",") || tb.punct(";") || tb.closer() || ta.opener() && ta.text != "{" {
        return None;
    }
    if f.ternary[a] || f.ternary[b] {
        return Some(" ");
    }
    if f.star[a] || f.star[b] {
        return None;
    }
    let binary = |t: &Tok, k: usize| {
        t.kind == Kind::Op
            && !(lang.kwargs && t.text == "=" && f.in_paren[k])
            && (lang.spaced.contains(&t.text.as_str()) || (lang.either.contains(&t.text.as_str()) && !f.unary[k]))
    };
    let tight = |t: &Tok| t.kind == Kind::Op && lang.tight.contains(&t.text.as_str());
    let keyword = |t: &Tok| t.kind == Kind::Word && lang.is_keyword(&t.text);
    if binary(ta, a) {
        return Some(" ");
    }
    if binary(tb, b) && ta.kind != Kind::Op && !ta.opener() {
        return Some(" ");
    }
    if ta.kind == Kind::Op && f.unary[a] {
        return Some("");
    }
    if tight(tb) && !keyword(ta) {
        return Some("");
    }
    if tight(ta) && !keyword(tb) {
        return Some("");
    }
    None
}

// ---- 7. Re-indent ---------------------------------------------------------

struct Reindent;

struct Open {
    /// Level of the lines inside.
    inner: usize,
    /// Level of the line it opened on; its closer goes back to it.
    outer: usize,
    switch: bool,
    case_level: Option<usize>,
    /// `{` rather than `(` or `[`.
    brace: bool,
}

impl Pass for Reindent {
    fn enabled(&self, ctx: &Ctx) -> bool {
        ctx.lang.tokens && ctx.style.reindent
    }
    fn apply(&self, text: &str, ctx: &Ctx) -> String {
        if ctx.lang.braces {
            by_brackets(text, ctx)
        } else {
            convert_style(text, ctx)
        }
    }
}

/// One line's new indentation: a level (plus extra spaces, for the ` *`
/// of a block comment), or None to keep the line as it is.
type Placed = Option<(usize, &'static str)>;

fn by_brackets(text: &str, ctx: &Ctx) -> String {
    let toks = tokens::tokenize(text, ctx.lang);
    // Logical lines: a string or comment that spans lines is one token, so
    // its inner lines belong to the line it starts on and are kept as written.
    let lines = tokens::lines(&toks);
    let mut stack: Vec<Open> = Vec::new();
    // The last code token of the previous code line: a line after one that
    // ends in `=` or `+` carries it on.
    let mut last: Option<usize> = None;
    let mut placed: Vec<Placed> = Vec::with_capacity(lines.len());
    let mut bodies: Vec<String> = Vec::with_capacity(lines.len());
    let mut comment_line: Vec<bool> = Vec::with_capacity(lines.len());
    // The level of the previous line when it held only closers (`)`, `})`):
    // a `.method()` after it chains on that call, at the same level.
    let mut closers_only: Option<usize> = None;
    for range in &lines {
        let body = tokens::join(&toks[range.clone()]);
        let code: Vec<usize> = range.clone().filter(|&k| toks[k].is_code()).collect();
        let Some(&first) = code.first() else {
            bodies.push(String::new());
            placed.push(Some((0, "")));
            comment_line.push(false);
            continue;
        };
        if ctx.lang.preprocessor && toks[first].text.starts_with('#') {
            bodies.push(body);
            placed.push(None);
            comment_line.push(false);
            continue;
        }
        let here = stack.last().map_or(0, |o| o.case_level.map_or(o.inner, |c| c + 1));
        let mut level = here;
        let mut n = 0;
        let mut closed = false;
        while n < code.len() && toks[code[n]].closer() {
            closed = true;
            level = stack.pop().map_or(0, |o| o.outer);
            n += 1;
        }
        if !closed {
            if let Some(top) = stack.last_mut().filter(|o| o.switch) {
                let t = &toks[first];
                if t.kind == Kind::Word && matches!(t.text.as_str(), "case" | "default") {
                    level = match ctx.lang.cases {
                        Some(Cases::Flat) => top.outer,
                        _ => top.inner,
                    };
                    top.case_level = Some(level);
                }
            }
        }
        // Inside `( )` or `[ ]` the bracket already indents the line.
        let in_block = stack.last().map_or(true, |o| o.brace);
        let after_op = in_block && last.is_some_and(|l| ends_open(&toks[l], ctx.lang)) && !toks[first].opener();
        // `.method()` lines always step in; `&& b` lines only outside brackets.
        let leading = continues(&toks[first]) && (in_block || toks[first].text.contains('.'));
        let continued = !closed && (leading || after_op);
        let chained = toks[first].kind == Kind::Op && toks[first].text.contains('.') && closers_only.is_some();
        let shown = if chained { closers_only.unwrap_or(level) } else { level + usize::from(continued) };
        let only_closers = code.iter().all(|&k| toks[k].closer() || toks[k].punct(",") || toks[k].punct(";"));
        closers_only = only_closers.then_some(shown);
        // The brackets after the leading closers, from this line's level.
        let mut cur = shown;
        let switch = toks[first].kind == Kind::Word && matches!(toks[first].text.as_str(), "switch" | "select");
        for &k in &code[n..] {
            let t = &toks[k];
            if t.opener() {
                stack.push(Open { inner: cur + 1, outer: cur, switch: switch && t.text == "{", case_level: None, brace: t.text == "{" });
            } else if t.closer() {
                if let Some(o) = stack.pop() {
                    cur = o.outer;
                }
            }
        }
        if let Some(&l) = code.iter().rev().find(|&&k| toks[k].kind != Kind::Comment) {
            last = Some(l);
        }
        // A block comment's ` * ` lines follow its first line.
        let stars = toks[first].kind == Kind::Comment
            && toks[first].text.contains('\n')
            && !code.iter().any(|&k| toks[k].kind == Kind::Str && toks[k].text.contains('\n'));
        bodies.push(body.trim_start_matches([' ', '\t']).to_owned());
        placed.push(Some((shown, if stars { STARS } else { "" })));
        let only_comments = code.iter().all(|&k| toks[k].kind == Kind::Comment);
        if !only_comments {
            // Comment lines right above a `.method()` line belong to it.
            if continued {
                for i in (0..placed.len() - 1).rev() {
                    if !comment_line[i] {
                        break;
                    }
                    if let Some((l, _)) = placed[i].as_mut() {
                        *l = shown;
                    }
                }
            }
        }
        comment_line.push(only_comments);
    }
    render(text, &placed, &bodies, ctx)
}

/// Marks a block comment whose ` * ` lines are re-indented with it.
const STARS: &str = "*";

/// A line ending in a binary operator (`x =`, `a +`) continues on the next.
fn ends_open(t: &Tok, lang: &Lang) -> bool {
    t.kind == Kind::Op && (lang.spaced.contains(&t.text.as_str()) || lang.either.contains(&t.text.as_str())) && t.text != "?"
}

/// A line that carries on the previous one: `.then(…)`, `&& b`, `? x`.
fn continues(first: &Tok) -> bool {
    first.kind == Kind::Op && matches!(first.text.as_str(), "." | "?." | "&&" | "||" | "??" | "+" | "|>" | "?" | "->")
}

/// Writes each line with its new indentation. In a selection, levels are
/// counted from its first line, which keeps the indentation it had.
fn render(original: &str, placed: &[Placed], bodies: &[String], ctx: &Ctx) -> String {
    let (base, first_level) = if ctx.selection {
        let k = placed.iter().zip(bodies).position(|(p, b)| p.is_some() && !b.trim().is_empty());
        let base: String = k
            .and_then(|k| original.split('\n').nth(k))
            .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').collect())
            .unwrap_or_default();
        (base, k.and_then(|k| placed[k]).map_or(0, |p| p.0))
    } else {
        (String::new(), 0)
    };
    let mut out = String::with_capacity(original.len());
    for (i, (place, body)) in placed.iter().zip(bodies).enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match place {
            Some((level, extra)) if !body.trim().is_empty() => {
                let indent = format!("{base}{}", ctx.unit.repeat(level.saturating_sub(first_level)));
                if *extra == STARS {
                    for (n, l) in body.split('\n').enumerate() {
                        let t = l.trim_start_matches([' ', '\t']);
                        match n {
                            0 => out.push_str(&indent),
                            _ => out.push('\n'),
                        }
                        if n > 0 && t.starts_with('*') {
                            out.push_str(&indent);
                            out.push(' ');
                            out.push_str(t);
                        } else {
                            out.push_str(if n == 0 { t } else { l });
                        }
                    }
                } else {
                    out.push_str(&indent);
                    out.push_str(body);
                }
            }
            Some(_) => out.push_str(body.trim_start_matches([' ', '\t'])),
            None => out.push_str(body),
        }
    }
    out
}

/// Languages without block braces (Python): the nesting is the
/// indentation, so only its style changes, level for level.
fn convert_style(text: &str, ctx: &Ctx) -> String {
    let toks = tokens::tokenize(text, ctx.lang);
    let starts = tokens::line_starts(&toks);
    let width = |l: &str| -> usize {
        l.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| if c == '\t' { ctx.tab_width } else { 1 }).sum()
    };
    let lines: Vec<&str> = text.split('\n').collect();
    let code = |i: usize| starts.get(i).copied().unwrap_or(Inside::Code) == Inside::Code && !lines[i].trim().is_empty();
    let old_unit = detect_unit(lines.iter().enumerate().filter(|(i, _)| code(*i)).map(|(_, l)| width(l)), ctx.tab_width);
    let mut out = String::with_capacity(text.len());
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if code(i) {
            let w = width(line);
            out.push_str(&ctx.unit.repeat(w / old_unit));
            out.push_str(&" ".repeat(w % old_unit));
            out.push_str(line.trim_start_matches([' ', '\t']));
        } else {
            out.push_str(line);
        }
    }
    out
}

/// The indent step a file uses: the most common increase from one line to
/// the next (2, 4, …); `tab_width` for tabs.
pub fn detect_unit(widths: impl Iterator<Item = usize>, fallback: usize) -> usize {
    let mut counts = [0usize; 9];
    let mut last = 0;
    for w in widths {
        if w > last && w - last <= 8 {
            counts[w - last] += 1;
        }
        last = w;
    }
    (1..=8).max_by_key(|&d| (counts[d], d == fallback)).filter(|&d| counts[d] > 0).unwrap_or(fallback)
}

// ---- 8-10. Line ends, blank lines, final newline --------------------------

/// Per line, whether it starts inside a string (its text is content).
fn in_string(text: &str, lang: &Lang) -> Vec<bool> {
    if !lang.tokens {
        return vec![false; text.split('\n').count()];
    }
    tokens::line_starts(&tokens::tokenize(text, lang)).into_iter().map(|i| i == Inside::Str).collect()
}

struct TrailingWhitespace;

impl Pass for TrailingWhitespace {
    fn enabled(&self, ctx: &Ctx) -> bool {
        ctx.style.trim_trailing
    }
    fn apply(&self, text: &str, ctx: &Ctx) -> String {
        let strings = in_string(text, ctx.lang);
        let lines: Vec<&str> = text.split('\n').collect();
        let mut out = String::with_capacity(text.len());
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            // A line that ends inside a string keeps its trailing spaces.
            if strings.get(i + 1).copied().unwrap_or(false) {
                out.push_str(line);
                continue;
            }
            let (body, cr) = line.strip_suffix('\r').map_or((*line, ""), |b| (b, "\r"));
            let trimmed = body.trim_end_matches([' ', '\t']);
            out.push_str(trimmed);
            if ctx.lang.keep_double_space && !trimmed.is_empty() && body.len() - trimmed.len() >= 2 {
                out.push_str("  ");
            }
            out.push_str(cr);
        }
        out
    }
}

struct BlankLines;

impl Pass for BlankLines {
    fn enabled(&self, _: &Ctx) -> bool {
        true
    }
    fn apply(&self, text: &str, ctx: &Ctx) -> String {
        let strings = in_string(text, ctx.lang);
        let lines: Vec<&str> = text.split('\n').collect();
        let blank = |i: usize| lines[i].trim().is_empty() && !strings.get(i).copied().unwrap_or(false);
        let braces = ctx.lang.braces && ctx.lang.tokens;
        let mut keep = vec![true; lines.len()];
        let mut run = 0;
        for (i, k) in keep.iter_mut().enumerate() {
            if !blank(i) {
                run = 0;
                continue;
            }
            run += 1;
            if run > ctx.style.max_blank_lines {
                *k = false;
            }
        }
        if braces {
            // None right after a `{` line or right before a `}` line.
            for (i, k) in keep.iter_mut().enumerate() {
                if !blank(i) {
                    continue;
                }
                let before = (0..i).rev().find(|&j| !blank(j));
                let after = (i + 1..lines.len()).find(|&j| !blank(j));
                let opens = before.is_some_and(|j| !strings[j] && lines[j].trim_end().ends_with('{'));
                let closes = after.is_some_and(|j| !strings[j] && lines[j].trim_start().starts_with('}'));
                if opens || closes {
                    *k = false;
                }
            }
        }
        lines.iter().zip(keep).filter(|(_, k)| *k).map(|(l, _)| *l).collect::<Vec<_>>().join("\n")
    }
}

struct FinalNewline;

impl Pass for FinalNewline {
    fn enabled(&self, ctx: &Ctx) -> bool {
        ctx.style.final_newline && !ctx.selection
    }
    fn apply(&self, text: &str, _: &Ctx) -> String {
        let body = text.trim_end_matches(['\n', '\r', ' ', '\t']);
        if body.is_empty() {
            String::new()
        } else {
            format!("{body}\n")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::lang::for_syntax;
    use super::*;

    fn fmt(lang: &str, text: &str) -> String {
        fmt_with(lang, text, |_| {})
    }

    fn fmt_with(lang: &str, text: &str, tweak: impl FnOnce(&mut Style)) -> String {
        let lang = for_syntax(lang);
        let mut style = Style::for_lang(&lang);
        tweak(&mut style);
        let ctx = Ctx { lang: &lang, style: &style, unit: "    ".into(), tab_width: 4, selection: false, jsx: false };
        let out = run(text, &ctx);
        let strip = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert_eq!(strip(&out), strip(text), "only whitespace may change");
        out
    }

    #[test]
    fn braces_statements_and_spacing_in_c_like_code() {
        let out = fmt("JavaScript", "function f(a,b){let x=a+b;return x}\n");
        assert_eq!(out, "function f(a, b) { let x = a + b; return x }\n");
        let out = fmt("JavaScript", "function f(a,b){let x=a+b;return x;\n}\n");
        assert_eq!(out, "function f(a, b) {\n    let x = a + b;\n    return x;\n}\n");
        let out = fmt("Java", "class A\n{\n  void f( int a ) {  g(a , b) ;}\n}");
        assert_eq!(out, "class A {\n    void f(int a) { g(a, b); }\n}\n");
    }

    #[test]
    fn strings_and_comments_are_left_alone() {
        let text = "let s = \"a,b {c}\";  // x,y {z}\nlet t = 'q';\n";
        assert_eq!(fmt("JavaScript", text), text);
        let text = "s = '''a,b\n   {c}   \n'''\n";
        assert_eq!(fmt("Python", text), text);
    }

    #[test]
    fn unary_binary_and_ternary() {
        assert_eq!(fmt("JavaScript", "x=-1+f(-a)-b?c:d;\n"), "x = -1 + f(-a) - b ? c : d;\n");
        assert_eq!(fmt("JavaScript", "y=a*b;function* g(){yield* h()}\n"), "y = a * b;\nfunction* g() { yield* h() }\n");
        assert_eq!(fmt("Rust", "let x=&mut *y;let z=a*b;\n"), "let x = &mut *y;\nlet z = a * b;\n");
        assert_eq!(fmt("Rust", "fn f<'a>(x:&'a str)->Vec<&str>{vec![x]}\n"), "fn f<'a>(x: &'a str) -> Vec<&str> { vec![x] }\n");
        assert_eq!(fmt("Python", "def f(a:int,b=2)->int:\n    return g(a, key=b)[1:-1]\n"), "def f(a: int, b=2) -> int:\n    return g(a, key=b)[1:-1]\n");
    }

    #[test]
    fn reindent_follows_brackets_and_cases() {
        let text = "function f() {\nif (a &&\nb) {\ng(function() {\nx();\n});\n}\nswitch (y) {\ncase 1:\nz();\nbreak;\ndefault:\nw();\n}\n}\n";
        let want = "function f() {\n    if (a &&\n        b) {\n        g(function() {\n            x();\n        });\n    }\n    switch (y) {\n        case 1:\n            z();\n            break;\n        default:\n            w();\n    }\n}\n";
        assert_eq!(fmt("JavaScript", text), want);
        let go = "func f() {\nswitch x {\ncase 1:\ny()\n}\nfor i := 0; i < n; i++ {\n}\n}\n";
        let want = "func f() {\n\tswitch x {\n\tcase 1:\n\t\ty()\n\t}\n\tfor i := 0; i < n; i++ {\n\t}\n}\n";
        let lang = for_syntax("Go");
        let style = Style::for_lang(&lang);
        let ctx = Ctx { lang: &lang, style: &style, unit: "\t".into(), tab_width: 4, selection: false, jsx: false };
        assert_eq!(run(go, &ctx), want);
    }

    #[test]
    fn brace_styles() {
        let text = "if (a)\n{\n    b();\n}\n";
        assert_eq!(fmt("JavaScript", text), "if (a) {\n    b();\n}\n");
        let out = fmt_with("C#", "if (a) {\n    b();\n}\n", |_| {});
        assert_eq!(out, "if (a)\n{\n    b();\n}\n");
        let keep = fmt_with("JavaScript", text, |s| s.brace_style = BraceStyle::Keep);
        assert_eq!(keep, text);
    }

    #[test]
    fn line_passes() {
        assert_eq!(fmt("Plain Text", "a  \n\n\n\n\nb\t\n\n\n"), "a\n\n\nb\n");
        assert_eq!(fmt("Markdown", "line one   \nline two\n"), "line one  \nline two\n");
        assert_eq!(fmt("JavaScript", "if (a) {\n\n    b();\n\n}\n"), "if (a) {\n    b();\n}\n");
    }

    #[test]
    fn python_indent_style_converts_level_for_level() {
        let text = "def f():\n  if a:\n    return 1\n  x = (1,\n       2)\n";
        let out = fmt("Python", text);
        assert_eq!(out, "def f():\n    if a:\n        return 1\n    x = (1,\n             2)\n");
    }

    #[test]
    fn selection_keeps_its_base_indent() {
        let lang = for_syntax("JavaScript");
        let style = Style::for_lang(&lang);
        let ctx = Ctx { lang: &lang, style: &style, unit: "  ".into(), tab_width: 4, selection: true, jsx: false };
        assert_eq!(run("    if(a){\n  b( 1 );\n         }\n", &ctx), "    if (a) {\n      b(1);\n    }\n");
        // A `}` whose `{` is outside the selection keeps its spacing.
        assert_eq!(run("if(x){y=1}\nreturn sum}\n", &ctx), "if (x) { y = 1 }\nreturn sum}\n");
    }

    #[test]
    fn block_comments_and_multiline_strings() {
        let text = "class A {\n/**\n   * Doc.\n   */\nvoid f() {\nString s = \"a\";\n}\n}\n";
        assert_eq!(fmt("Java", text), "class A {\n    /**\n     * Doc.\n     */\n    void f() {\n        String s = \"a\";\n    }\n}\n");
        let text = "fn f() {\nlet s = \"one\n  two {\n\";\nlet t = 1;\n}\n";
        assert_eq!(fmt("Rust", text), "fn f() {\n    let s = \"one\n  two {\n\";\n    let t = 1;\n}\n");
    }

    #[test]
    fn unit_detection() {
        assert_eq!(detect_unit([0, 2, 4, 2, 4, 6].into_iter(), 4), 2);
        assert_eq!(detect_unit([0, 4, 8, 4].into_iter(), 4), 4);
        assert_eq!(detect_unit(std::iter::empty(), 4), 4);
    }
}
