//! Diff 的語法上色（輕量）：只分註解、字串、數字、關鍵字四種。
//!
//! 不用 tree-sitter 或 syntect：不必帶上語法檔、C 的編譯與它們各自的授權；Diff 看的是改了什麼，
//! 這四種已經足夠分辨程式碼與註解、字串。一行一行看；區塊註解與多行字串跨行時，
//! 同一個區塊裡記住狀態（區塊從檔案中間開始，開頭當成不在註解裡）。
#![cfg_attr(not(unix), allow(dead_code))]

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Comment,
    Str,
    Num,
    Keyword,
}

pub struct Lang {
    /// 行註解的開頭（`//`、`#`、`--`）。
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    /// 字串的引號。
    quotes: &'static [char],
    /// Python 的三引號字串（可以跨行）。
    triple: bool,
    /// `'` 只在像字元字面值（`'a'`、`'\n'`）時才是字串：Rust 的生命週期也用 `'`。
    char_literals: bool,
    /// `#` 只有在行首或空白後面才是註解（shell 的 `$#`、`${#x}`）。
    hash_after_space: bool,
    keywords: &'static [&'static str],
}

const RUST: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];
const PYTHON: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "False", "finally", "for", "from", "global", "if", "import", "in", "is",
    "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return", "self", "True", "try",
    "while", "with", "yield",
];
const JS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "type",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "yield",
];
const GO: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "false",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "nil",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "true",
    "type",
    "var",
];
const C: &[&str] = &[
    "auto",
    "bool",
    "break",
    "case",
    "char",
    "class",
    "const",
    "constexpr",
    "continue",
    "default",
    "delete",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "false",
    "float",
    "for",
    "if",
    "include",
    "inline",
    "int",
    "long",
    "namespace",
    "new",
    "nullptr",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "template",
    "this",
    "true",
    "typedef",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "while",
];
const JVM: &[&str] = &[
    "abstract",
    "break",
    "case",
    "catch",
    "class",
    "continue",
    "data",
    "default",
    "do",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "for",
    "fun",
    "func",
    "guard",
    "if",
    "implements",
    "import",
    "in",
    "interface",
    "is",
    "let",
    "new",
    "nil",
    "null",
    "object",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "self",
    "static",
    "struct",
    "super",
    "switch",
    "this",
    "throw",
    "throws",
    "true",
    "try",
    "val",
    "var",
    "void",
    "when",
    "while",
];
const SHELL: &[&str] = &[
    "case", "do", "done", "elif", "else", "esac", "exit", "export", "fi", "for", "function", "if",
    "in", "local", "return", "set", "then", "until", "while",
];
const DATA: &[&str] = &["true", "false", "null"];

const fn lang(
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    keywords: &'static [&'static str],
) -> Lang {
    Lang {
        line,
        block,
        quotes,
        triple: false,
        char_literals: false,
        hash_after_space: false,
        keywords,
    }
}

static L_RUST: Lang = Lang {
    char_literals: true,
    ..lang(&["//"], Some(("/*", "*/")), &['"', '\''], RUST)
};
static L_PYTHON: Lang = Lang {
    triple: true,
    ..lang(&["#"], None, &['"', '\''], PYTHON)
};
static L_JS: Lang = lang(&["//"], Some(("/*", "*/")), &['"', '\'', '`'], JS);
static L_GO: Lang = lang(&["//"], Some(("/*", "*/")), &['"', '\'', '`'], GO);
static L_C: Lang = lang(&["//"], Some(("/*", "*/")), &['"', '\''], C);
static L_JVM: Lang = lang(&["//"], Some(("/*", "*/")), &['"', '\''], JVM);
static L_SHELL: Lang = Lang {
    hash_after_space: true,
    ..lang(&["#"], None, &['"', '\''], SHELL)
};
static L_CONF: Lang = Lang {
    hash_after_space: true,
    ..lang(&["#"], None, &['"', '\''], DATA)
};
static L_JSON: Lang = lang(&[], None, &['"'], DATA);
static L_SQL: Lang = lang(&["--"], Some(("/*", "*/")), &['\''], &[]);
static L_CSS: Lang = lang(&[], Some(("/*", "*/")), &['"', '\''], &[]);

/// 依副檔名（或檔名）選語言；不認得的不上色。
pub fn lang_for(path: &str) -> Option<&'static Lang> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    Some(match ext.to_ascii_lowercase().as_str() {
        "rs" => &L_RUST,
        "py" | "pyi" => &L_PYTHON,
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" => &L_JS,
        "go" => &L_GO,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "m" | "mm" | "zig" => &L_C,
        "java" | "kt" | "kts" | "swift" | "scala" | "cs" | "dart" => &L_JVM,
        "sh" | "bash" | "zsh" | "fish" => &L_SHELL,
        "toml" | "yaml" | "yml" | "ini" | "conf" | "rb" => &L_CONF,
        "json" => &L_JSON,
        "sql" => &L_SQL,
        "css" | "scss" | "less" => &L_CSS,
        _ => match name {
            "Makefile" | "Dockerfile" | "Gemfile" | "Rakefile" => &L_SHELL,
            _ => return None,
        },
    })
}

/// 跨行的狀態：在區塊註解裡、或在三引號字串裡（記著是哪一種引號）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    block: bool,
    triple: Option<char>,
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// 一行的上色範圍（位元組）。`state` 是上一行結束時的狀態，會更新成這一行結束時的。
pub fn line(lang: &Lang, state: &mut State, text: &str) -> Vec<(Range<usize>, Tok)> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let n = text.len();
    let mut i = 0;
    // 上一行留下來的區塊註解、三引號字串。
    if state.block {
        let (_, close) = lang.block.expect("block state without block comments");
        match text.find(close) {
            Some(j) => {
                out.push((0..j + close.len(), Tok::Comment));
                i = j + close.len();
                state.block = false;
            }
            None => {
                out.push((0..n, Tok::Comment));
                return out;
            }
        }
    } else if let Some(q) = state.triple {
        let close: String = [q; 3].iter().collect();
        match text.find(&close) {
            Some(j) => {
                out.push((0..j + 3, Tok::Str));
                i = j + 3;
                state.triple = None;
            }
            None => {
                out.push((0..n, Tok::Str));
                return out;
            }
        }
    }
    while i < n {
        let rest = &text[i..];
        let c = rest.chars().next().unwrap();
        // 行註解
        if let Some(m) = lang.line.iter().find(|m| rest.starts_with(**m)) {
            let ok = !(lang.hash_after_space && *m == "#")
                || i == 0
                || text[..i].ends_with(char::is_whitespace);
            if ok {
                out.push((i..n, Tok::Comment));
                return out;
            }
        }
        // 區塊註解
        if let Some((open, close)) = lang.block
            && rest.starts_with(open)
        {
            match rest[open.len()..].find(close) {
                Some(j) => {
                    let end = i + open.len() + j + close.len();
                    out.push((i..end, Tok::Comment));
                    i = end;
                }
                None => {
                    out.push((i..n, Tok::Comment));
                    state.block = true;
                    return out;
                }
            }
            continue;
        }
        // 字串
        if lang.quotes.contains(&c) {
            if lang.triple && rest.starts_with(&[c, c, c].iter().collect::<String>()) {
                let close: String = [c; 3].iter().collect();
                match rest[3..].find(&close) {
                    Some(j) => {
                        let end = i + 3 + j + 3;
                        out.push((i..end, Tok::Str));
                        i = end;
                    }
                    None => {
                        out.push((i..n, Tok::Str));
                        state.triple = Some(c);
                        return out;
                    }
                }
                continue;
            }
            if c == '\'' && lang.char_literals {
                // 'a'、'\n'、'\u{1F600}'：結尾的引號要很近；不是的話是生命週期（'a、'static）。
                let close = rest[1..]
                    .char_indices()
                    .take(10)
                    .find(|&(_, ch)| ch == '\'')
                    .map(|(j, _)| j);
                let literal = match close {
                    Some(j) => {
                        let inner = &rest[1..1 + j];
                        inner.chars().count() == 1 || inner.starts_with('\\')
                    }
                    None => false,
                };
                if !literal {
                    i += 1;
                    continue;
                }
            }
            // 找結尾的引號（跳過跳脫字元）；這一行沒有結尾就到行尾。
            let mut j = i + c.len_utf8();
            let mut end = n;
            while j < n {
                let ch = text[j..].chars().next().unwrap();
                if ch == '\\' {
                    j += 1 + text[j + 1..].chars().next().map_or(0, char::len_utf8);
                    continue;
                }
                j += ch.len_utf8();
                if ch == c {
                    end = j;
                    break;
                }
            }
            out.push((i..end.min(n), Tok::Str));
            i = end.min(n);
            continue;
        }
        // 數字（前面不是識別字）
        if c.is_ascii_digit() && (i == 0 || !ident_char(b[i - 1] as char)) {
            let len = rest
                .find(|ch: char| !(ident_char(ch) || ch == '.'))
                .unwrap_or(rest.len());
            out.push((i..i + len, Tok::Num));
            i += len;
            continue;
        }
        // 識別字與關鍵字
        if c.is_ascii_alphabetic() || c == '_' {
            let len = rest.find(|ch: char| !ident_char(ch)).unwrap_or(rest.len());
            if lang.keywords.contains(&&rest[..len]) {
                out.push((i..i + len, Tok::Keyword));
            }
            i += len;
            continue;
        }
        i += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(path: &str, lines: &[&str]) -> Vec<String> {
        let lang = lang_for(path).unwrap();
        let mut st = State::default();
        lines
            .iter()
            .map(|l| {
                line(lang, &mut st, l)
                    .into_iter()
                    .map(|(r, t)| format!("{t:?}:{}", &l[r]))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    #[test]
    fn rust() {
        assert_eq!(
            show(
                "src/a.rs",
                &[
                    "pub fn f<'a>(x: &'a str) -> u32 { // 註解",
                    "    let c = '\\n'; let s = \"a \\\" b\"; 0x1F + 10u32 /* 區塊",
                    "    還在註解 */ return 3;",
                    "    let é = \"中文\"; x2",
                ]
            ),
            [
                "Keyword:pub Keyword:fn Comment:// 註解",
                "Keyword:let Str:'\\n' Keyword:let Str:\"a \\\" b\" Num:0x1F Num:10u32 Comment:/* 區塊",
                "Comment:    還在註解 */ Keyword:return Num:3",
                "Keyword:let Str:\"中文\"",
            ]
        );
    }

    #[test]
    fn python_and_shell() {
        assert_eq!(
            show(
                "x.py",
                &[
                    "def f(): # 說明",
                    "    s = \"\"\"開始",
                    "    結束\"\"\" if True else None"
                ]
            ),
            [
                "Keyword:def Comment:# 說明",
                "Str:\"\"\"開始",
                "Str:    結束\"\"\" Keyword:if Keyword:True Keyword:else Keyword:None",
            ]
        );
        // shell 的 $# 不是註解。
        assert_eq!(
            show("run.sh", &["if [ $# -gt 1 ]; then echo 'hi' # 註解"]),
            ["Keyword:if Num:1 Keyword:then Str:'hi' Comment:# 註解"]
        );
        assert!(lang_for("README.md").is_none());
        assert!(lang_for("Makefile").is_some());
    }
}
