//! What the base formatter knows about each language: how to find its
//! strings and comments (so it never touches them), which characters are
//! block braces and statement ends, and how each operator is spaced.
//!
//! A language missing here still gets the passes that need no tokens
//! (trailing whitespace, blank lines, final newline).

/// How `case`/`default` lines sit inside a `switch { }`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cases {
    /// `case` one level in from `switch`, its body one more (C, Java, JS).
    Indented,
    /// `case` at the `switch` line's level, its body one in (Go, Swift).
    Flat,
}

pub struct Lang {
    pub name: &'static str,
    /// Tokens are known: the spacing and line passes can run.
    pub tokens: bool,
    pub line_comments: &'static [&'static str],
    pub block_comments: &'static [(&'static str, &'static str)],
    /// String quotes with backslash escapes, ending at the line's end.
    pub quotes: &'static [char],
    /// Quotes whose strings may span lines (JS templates, Go raw strings).
    pub long_quotes: &'static [char],
    /// Python's `"""` and `'''`.
    pub triple_quotes: bool,
    /// `/regex/` literals (JavaScript, TypeScript).
    pub regex: bool,
    /// `'a` is a lifetime, not a character literal, unless it closes (Rust).
    pub lifetimes: bool,
    /// Rust's `r"…"`, `r#"…"#`, `br"…"`: no escapes, may span lines.
    pub raw_strings: bool,
    /// Rust's `macro_rules! name { … }`: the body is a pattern language,
    /// kept exactly as written.
    pub macro_rules: bool,
    /// Characters that may appear in names besides letters, digits and `_`.
    pub word_chars: &'static [char],
    /// `{ }` are blocks: Brace lines and Re-indent by brackets apply.
    pub braces: bool,
    /// `;` ends statements, so splitting `a(); b();` is safe.
    pub statements: bool,
    /// Data, not code (JSON): every value goes on its own line. A non-empty
    /// `{` or `[` ends its line, its closer starts one, and so does each `,`
    /// between them.
    pub expand: bool,
    /// Lines starting with `#` are preprocessor lines, left as they are (C).
    pub preprocessor: bool,
    /// `:` gets no space before and one after (`key: value`). Off where `:`
    /// means too many things (C++ `class A : B`, CSS `a:hover`).
    pub colon: bool,
    /// Operators with one space on each side.
    pub spaced: &'static [&'static str],
    /// Operators that are binary or unary by position (`a - b`, `-1`).
    pub either: &'static [&'static str],
    /// Prefix-only operators: no space after (`!x`).
    pub prefix: &'static [&'static str],
    /// Never spaced (`a.b`, `a::b`).
    pub tight: &'static [&'static str],
    /// Recognised as one token but left as written (`*` for pointers,
    /// `<` for generics, `++`).
    pub leave: &'static [&'static str],
    /// `=` inside `( )` is left as written (Python keyword arguments).
    pub kwargs: bool,
    /// Words after which `(` keeps its space and an operator is unary.
    pub keywords: &'static [&'static str],
    /// A `{` after a plain word opens a block (`Foo {`); off for Go, where
    /// `T{1, 2}` is a value.
    pub brace_after_word: bool,
    pub cases: Option<Cases>,
    /// Two trailing spaces mean something (a Markdown line break).
    pub keep_double_space: bool,
    /// Built-in settings for this language, under the user's own.
    pub defaults: Defaults,
}

#[derive(Clone, Copy, Default)]
pub struct Defaults {
    pub tabs: Option<bool>,
    pub brace_next_line: Option<bool>,
    pub brace_keep: bool,
    pub space_in_braces: Option<bool>,
    pub reindent: Option<bool>,
    /// Spaces per level when the file shows none (one-line JSON).
    pub indent_size: Option<usize>,
}

const C_COMMENTS: &[(&str, &str)] = &[("/*", "*/")];
const KEYWORDS: &[&str] = &[
    "if", "for", "while", "switch", "catch", "return", "and", "or", "not", "in", "of", "elif", "with", "when",
    "match", "typeof", "instanceof", "await", "yield", "new", "delete", "throw", "case", "lambda", "sizeof", "foreach",
    "until", "unless", "else", "do", "is", "as", "assert", "function", "func", "fn", "using", "lock", "fixed",
    "synchronized", "try", "defer", "go", "select", "loop", "impl", "where", "dyn", "mut", "ref", "move", "let",
    "const", "var", "val", "static", "pub", "use", "import", "from", "export", "default", "void", "echo", "print",
    "unsafe", "async", "except", "raise", "del", "global", "nonlocal", "pass", "super", "this", "self", "then",
];

/// Words after which a value starts, so `-x` there is unary: `return -1`.
/// Narrower than `KEYWORDS`, which also holds names like `from` and
/// `switch` that are often plain variables.
const VALUE_KEYWORDS: &[&str] = &[
    "return", "case", "in", "of", "typeof", "instanceof", "await", "yield", "throw", "else", "and", "or", "not", "is",
    "mut", "const", "dyn", "impl", "delete", "new", "void", "if", "while", "match", "when", "let", "var", "val", "elif",
    "assert", "echo", "print", "raise", "del", "lambda", "do", "then", "ref", "for", "as",
];

// Operator sets. Longer operators are matched first, so `<<=` beats `<<`.
const ASSIGN: &[&str] = &["=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "&&=", "||=", "??=", "**="];
const COMPARE: &[&str] = &["==", "!=", "<=", ">=", "===", "!=="];

macro_rules! ops {
    ($($set:expr),* ; $($op:expr),*) => {{
        const N: usize = 0 $(+ $set.len())* $(+ { let _ = $op; 1 })*;
        const ALL: [&str; N] = {
            let mut out = [""; N];
            let mut k = 0;
            $( let s: &[&str] = $set; let mut i = 0; while i < s.len() { out[k] = s[i]; k += 1; i += 1; } )*
            $( out[k] = $op; k += 1; )*
            let _ = k;
            out
        };
        &ALL
    }};
}

const C_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "?", "<", ">", "<<", ">>");
const CPP_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "?");
const JAVA_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "?", "*", "&", "->");
const CS_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "*", "&", "=>", "??");
const JS_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "?", "=>", "??", "**", "&", "*");
const TS_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "=>", "??", "**", "&", "*");
const GO_SPACED: &[&str] = ops!(ASSIGN, COMPARE; ":=", "&&", "||", "/", "%", "^", "|", "<", ">", "<<", ">>", "&^");
const RUST_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "||", "/", "%", "^", "+", "=>", "->");
const PY_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "/", "//", "%", "^", "|", "&", "<", ">", "<<", ">>", "->", ":=", "//=", "@=");
const PHP_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "=>", "??", "*", ".=", "<", ">", "<=>");
const KOTLIN_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "*", "->", "?:");
const SWIFT_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "*", "&", "->", "??");
const DART_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "*", "&", "=>", "??", "~/");
const SCALA_SPACED: &[&str] = ops!(ASSIGN, COMPARE; "&&", "||", "/", "%", "^", "|", "*", "&", "=>", "<-", "<", ">");

const EITHER: &[&str] = &["-", "+"];
const PREFIX: &[&str] = &["!", "~"];
const COMMON_LEAVE: &[&str] = &["++", "--", "...", ".."];

fn c_like(name: &'static str) -> Lang {
    Lang {
        name,
        tokens: true,
        line_comments: &["//"],
        block_comments: C_COMMENTS,
        quotes: &['"', '\''],
        long_quotes: &[],
        triple_quotes: false,
        regex: false,
        lifetimes: false,
        raw_strings: false,
        macro_rules: false,
        word_chars: &[],
        braces: true,
        statements: true,
        expand: false,
        preprocessor: false,
        colon: false,
        spaced: C_SPACED,
        either: EITHER,
        prefix: PREFIX,
        tight: &[".", "->", "::"],
        leave: &["++", "--", "...", "*", "&"],
        kwargs: false,
        keywords: KEYWORDS,
        brace_after_word: true,
        cases: Some(Cases::Indented),
        keep_double_space: false,
        defaults: Defaults::default(),
    }
}

/// A language that only gets the passes needing no tokens.
fn plain(name: &'static str) -> Lang {
    Lang {
        tokens: false,
        braces: false,
        statements: false,
        cases: None,
        spaced: &[],
        either: &[],
        prefix: &[],
        tight: &[],
        leave: &[],
        line_comments: &[],
        block_comments: &[],
        quotes: &[],
        ..c_like(name)
    }
}

/// The table for a syntax name as Supreme shows it ("Rust", "C#", …).
pub fn for_syntax(name: &str) -> Lang {
    let base = c_like;
    match name {
        "C" | "Objective-C" | "CMake C Header" => Lang { preprocessor: true, defaults: Defaults { brace_keep: true, ..Defaults::default() }, ..base("C") },
        "C++" | "Objective-C++" | "CMake C++ Header" => Lang {
            preprocessor: true,
            spaced: CPP_SPACED,
            leave: &["++", "--", "...", "*", "&", "<", ">", "<<", ">>", "<<=", ">>="],
            defaults: Defaults { brace_keep: true, ..Defaults::default() },
            ..base("C++")
        },
        "C#" => Lang {
            spaced: CS_SPACED,
            tight: &[".", "::", "?."],
            leave: &["++", "--", "?", "<", ">", "<<", ">>", "!"],
            prefix: &["~"],
            word_chars: &['@'],
            defaults: Defaults { brace_next_line: Some(true), ..Defaults::default() },
            ..base("C#")
        },
        "Java" | "Groovy" => Lang {
            spaced: JAVA_SPACED,
            tight: &[".", "::"],
            leave: &["++", "--", "...", "<", ">", "<<", ">>", ">>>", "<<=", ">>=", ">>>="],
            ..base("Java")
        },
        "JavaScript" | "JavaScript (Rails)" | "TypeScript" | "TypeScriptReact" | "Vue Component" | "Svelte" => {
            let ts = name.starts_with("TypeScript");
            Lang {
                regex: true,
                long_quotes: &['`'],
                word_chars: &['$'],
                colon: true,
                spaced: if ts { TS_SPACED } else { JS_SPACED },
                tight: &[".", "?."],
                leave: if ts {
                    &["++", "--", "...", "<", ">", "<<", ">>", ">>>", "?", "!"]
                } else {
                    &["++", "--", "...", "<", ">", "<<", ">>", ">>>"]
                },
                prefix: if ts { &["~"] } else { PREFIX },
                ..base(if ts { "TypeScript" } else { "JavaScript" })
            }
        }
        "Go" => Lang {
            long_quotes: &['`'],
            colon: true,
            spaced: GO_SPACED,
            either: &["-", "+", "<-"],
            tight: &["."],
            leave: &["++", "--", "...", "*", "&"],
            brace_after_word: false,
            cases: Some(Cases::Flat),
            defaults: Defaults { tabs: Some(true), space_in_braces: Some(false), ..Defaults::default() },
            ..base("Go")
        },
        "Rust" => Lang {
            quotes: &['\''],
            long_quotes: &['"'],
            lifetimes: true,
            raw_strings: true,
            macro_rules: true,
            colon: true,
            spaced: RUST_SPACED,
            either: &["-", "*", "&", "&&"],
            tight: &[".", "::"],
            leave: &["..", "..=", "...", "<", ">", "<<", ">>", "<<=", ">>=", "|", "?"],
            cases: None,
            ..base("Rust")
        },
        "PHP" => Lang {
            quotes: &[],
            long_quotes: &['"', '\''],
            line_comments: &["//", "#"],
            word_chars: &['$'],
            colon: true,
            spaced: PHP_SPACED,
            tight: &["->", "::", "?->"],
            leave: &["++", "--", "...", ".", "?", "&", "<?php", "<?=", "?>"],
            ..base("PHP")
        },
        "Kotlin" => Lang {
            long_quotes: &[],
            spaced: KOTLIN_SPACED,
            tight: &[".", "?.", "::"],
            leave: &["++", "--", "..", "!!", "?", "<", ">", "&", "|"],
            cases: None,
            ..base("Kotlin")
        },
        "Swift" => Lang {
            colon: true,
            spaced: SWIFT_SPACED,
            tight: &["."],
            leave: &["++", "--", "...", "..<", "?", "!", "<", ">", "<<", ">>"],
            prefix: &["~"],
            cases: Some(Cases::Flat),
            ..base("Swift")
        },
        "Dart" => Lang {
            colon: true,
            spaced: DART_SPACED,
            tight: &[".", "?."],
            leave: &["++", "--", "...", "..", "?", "!", "<", ">", "<<", ">>"],
            prefix: &["~"],
            ..base("Dart")
        },
        "Scala" => Lang { colon: true, spaced: SCALA_SPACED, tight: &["."], leave: COMMON_LEAVE, cases: None, ..base("Scala") },
        "CSS" | "SCSS" | "Less" => Lang {
            line_comments: if name == "CSS" { &[] } else { &["//"] },
            word_chars: &['-', '#', '.', '@', '%', '!', '$'],
            spaced: &[],
            either: &[],
            prefix: &[],
            tight: &[],
            leave: &[],
            cases: None,
            keywords: &["and", "not", "or", "only"],
            ..base("CSS")
        },
        "JSON" => Lang {
            colon: true,
            statements: false,
            expand: true,
            defaults: Defaults { space_in_braces: Some(false), indent_size: Some(2), ..Defaults::default() },
            spaced: &[],
            either: &["-"],
            prefix: &[],
            tight: &[],
            leave: &[],
            cases: None,
            ..base("JSON")
        },
        "Python" => Lang {
            line_comments: &["#"],
            block_comments: &[],
            triple_quotes: true,
            braces: false,
            statements: false,
            colon: true,
            spaced: PY_SPACED,
            either: &["-", "+"],
            prefix: &["~"],
            tight: &["."],
            leave: &["*", "**", "**=", "...", "@"],
            kwargs: true,
            cases: None,
            defaults: Defaults { space_in_braces: Some(false), ..Defaults::default() },
            ..base("Python")
        },
        "Makefile" => Lang { defaults: Defaults { tabs: Some(true), reindent: Some(false), ..Defaults::default() }, ..plain("Makefile") },
        "Markdown" | "MultiMarkdown" => Lang { keep_double_space: true, ..plain("Markdown") },
        other => plain(static_name(other)),
    }
}

/// Language names outside the table, for messages; anything else reads as
/// "this language".
fn static_name(name: &str) -> &'static str {
    match name {
        "Plain Text" => "Plain Text",
        _ => "this language",
    }
}

impl Lang {
    /// Every operator, longest first, as the tokenizer matches them.
    pub fn operators(&self) -> Vec<&'static str> {
        let mut all: Vec<&'static str> = Vec::new();
        for set in [self.spaced, self.either, self.prefix, self.tight, self.leave] {
            for op in set {
                if !all.contains(op) {
                    all.push(op);
                }
            }
        }
        all.sort_by_key(|op| std::cmp::Reverse(op.len()));
        all
    }

    pub fn is_keyword(&self, word: &str) -> bool {
        self.keywords.contains(&word)
    }

    /// A value is expected after this word (`return -1`, `&mut *x`).
    pub fn before_value(&self, word: &str) -> bool {
        VALUE_KEYWORDS.contains(&word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operator_sets_are_built_and_ordered() {
        let rust = for_syntax("Rust");
        let ops = rust.operators();
        assert!(ops.iter().position(|o| *o == "<<=").unwrap() < ops.iter().position(|o| *o == "<").unwrap());
        assert!(C_SPACED.contains(&"<<=") && C_SPACED.contains(&">>"));
        assert!(!for_syntax("YAML").tokens);
        assert!(for_syntax("Go").defaults.tabs == Some(true));
        assert_eq!(for_syntax("SCSS").name, "CSS");
        assert!(!for_syntax("Sass").tokens, "indented Sass has no braces");
    }
}
