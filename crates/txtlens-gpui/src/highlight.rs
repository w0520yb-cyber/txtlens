//! 轻量语法高亮（纯逻辑层）：按扩展名选语言，只对可见行做词法扫描，
//! 不建全文索引、不影响大文件打开/滚动性能。移植自 egui 版
//! `crates/txtlens-app/src/highlight.rs`，差异：
//! - `TokenKind::Str` 改名为 `String`，新增 `Identifier`
//!   （非关键字单词、反引号/双引号引用标识符）；
//! - 配色抽为 [`color`] 纯函数，返回 `0xRRGGBB`，供 GPUI 层转 `rgb()`。
//!
//! 后续语言在此加 `Language` 变体与扫描函数即可。

use std::ops::Range;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    Sql,
    Json,
    Xml,
    Yaml,
    Rust,
    Python,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenKind {
    Keyword,
    String,
    Number,
    Comment,
    Identifier,
}

impl Language {
    pub fn from_path(path: &Path) -> Option<Self> {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref()
        {
            Some("sql" | "ddl" | "dml") => Some(Language::Sql),
            Some("json" | "jsonc" | "jsonl") => Some(Language::Json),
            Some("xml" | "xhtml" | "svg" | "plist") => Some(Language::Xml),
            Some("yaml" | "yml") => Some(Language::Yaml),
            Some("rs") => Some(Language::Rust),
            Some("py" | "pyi") => Some(Language::Python),
            _ => None,
        }
    }

    /// 一行的着色区间（字节范围，与行文本的 UTF-8 字节对齐，
    /// 按出现顺序、互不重叠）。块注释跨行状态不追踪（只扫可见行）：
    /// `/*` 未闭合时本行余下按注释着色。
    pub fn spans(&self, line: &str) -> Vec<(Range<usize>, TokenKind)> {
        match self {
            Language::Sql => sql_spans(line),
            Language::Json => json_spans(line),
            Language::Xml => xml_spans(line),
            Language::Yaml => yaml_spans(line),
            Language::Rust => rust_spans(line),
            Language::Python => python_spans(line),
        }
    }
}

/// Xcode 配色（照 egui 版 `app.rs` 调色板），返回 `0xRRGGBB`。
/// `Identifier` 用正文色（深色 `0xE8E8ED` / 浅色 `0x2C2C2E`），
/// 渲染层也可选择对它不着色、直接用正文色。
pub fn color(kind: TokenKind, dark: bool) -> u32 {
    match (kind, dark) {
        // 深色：关键字粉紫、字符串橙红、数字淡紫、注释灰。
        (TokenKind::Keyword, true) => 0xFC5FA3,
        (TokenKind::String, true) => 0xFC6A5D,
        (TokenKind::Number, true) => 0xD0B8F5,
        (TokenKind::Comment, true) => 0x6C7986,
        (TokenKind::Identifier, true) => 0xE8E8ED,
        // 浅色：关键字蓝紫、字符串红棕、数字蓝、注释灰。
        (TokenKind::Keyword, false) => 0x9B2393,
        (TokenKind::String, false) => 0xC41A16,
        (TokenKind::Number, false) => 0x1C00CF,
        (TokenKind::Comment, false) => 0x5D6C79,
        (TokenKind::Identifier, false) => 0x2C2C2E,
    }
}

const SQL_KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "JOIN",
    "LEFT",
    "RIGHT",
    "INNER",
    "OUTER",
    "FULL",
    "CROSS",
    "INSERT",
    "UPDATE",
    "DELETE",
    "CREATE",
    "TABLE",
    "INDEX",
    "VIEW",
    "ALTER",
    "DROP",
    "TRUNCATE",
    "AND",
    "OR",
    "NOT",
    "NULL",
    "GROUP",
    "ORDER",
    "BY",
    "LIMIT",
    "OFFSET",
    "VALUES",
    "INTO",
    "SET",
    "AS",
    "ON",
    "IN",
    "IS",
    "LIKE",
    "BETWEEN",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "UNION",
    "ALL",
    "DISTINCT",
    "HAVING",
    "PRIMARY",
    "KEY",
    "FOREIGN",
    "REFERENCES",
    "DEFAULT",
    "UNIQUE",
    "CHECK",
    "CONSTRAINT",
    "EXISTS",
    "INT",
    "INTEGER",
    "BIGINT",
    "SMALLINT",
    "TINYINT",
    "VARCHAR",
    "CHAR",
    "TEXT",
    "DATETIME",
    "DATE",
    "TIME",
    "TIMESTAMP",
    "DECIMAL",
    "FLOAT",
    "DOUBLE",
    "BOOLEAN",
    "BLOB",
    "AUTO_INCREMENT",
    "COUNT",
    "SUM",
    "AVG",
    "MAX",
    "MIN",
    "IF",
    "ELSIF",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "TRANSACTION",
    "GRANT",
    "REVOKE",
    "WITH",
    "RECURSIVE",
    "RETURNING",
    "CONFLICT",
    "DO",
    "NOTHING",
    "EXCLUDED",
    "USING",
    "NATURAL",
    "ASC",
    "DESC",
];

fn sql_spans(line: &str) -> Vec<(Range<usize>, TokenKind)> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        // 行注释 --
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            spans.push((i..bytes.len(), TokenKind::Comment));
            break;
        }
        // 块注释 /* */
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = line[i + 2..]
                .find("*/")
                .map(|p| i + 2 + p + 2)
                .unwrap_or(bytes.len());
            spans.push((i..end, TokenKind::Comment));
            i = end;
            continue;
        }
        // 字符串 '...'（'' 转义）
        if b == b'\'' {
            let mut j = i + 1;
            while j < bytes.len() {
                if bytes[j] == b'\'' {
                    if bytes.get(j + 1) == Some(&b'\'') {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            spans.push((i..j.min(bytes.len()), TokenKind::String));
            i = j;
            continue;
        }
        // 引用标识符 `...` / "..."（egui 版按字符串着色，这里归 Identifier）
        if b == b'`' || b == b'"' {
            let quote = b;
            let mut j = i + 1;
            while j < bytes.len() {
                if bytes[j] == quote {
                    j += 1;
                    break;
                }
                j += 1;
            }
            spans.push((i..j.min(bytes.len()), TokenKind::Identifier));
            i = j;
            continue;
        }
        // 数字
        if b.is_ascii_digit() {
            let mut j = i;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.') {
                j += 1;
            }
            spans.push((i..j, TokenKind::Number));
            i = j;
            continue;
        }
        // 单词：关键字判定大小写不敏感，其余为标识符
        // （中文标识符按字节跳过、不着色，与 egui 版一致）。
        if b.is_ascii_alphabetic() || b == b'_' {
            let mut j = i;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            let word = &line[i..j];
            let kind = if SQL_KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(word)) {
                TokenKind::Keyword
            } else {
                TokenKind::Identifier
            };
            spans.push((i..j, kind));
            i = j;
            continue;
        }
        i += 1;
    }
    spans
}

/// 从 `i`（引号处）扫一个带 `\` 转义的字符串，返回结束位置（越过闭合引号）。
fn scan_quoted(bytes: &[u8], i: usize, quote: u8) -> usize {
    let mut j = i + 1;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b if b == quote => return (j + 1).min(bytes.len()),
            _ => j += 1,
        }
    }
    bytes.len()
}

/// 扫数字（含小数、指数、进制前缀与类型后缀字母），返回结束位置。
fn scan_number(bytes: &[u8], i: usize) -> usize {
    let mut j = i;
    if bytes[j] == b'-' || bytes[j] == b'+' {
        j += 1;
    }
    while j < bytes.len()
        && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'.' || bytes[j] == b'_')
    {
        // 指数符号 1e-3 / 1e+3
        if (bytes[j] == b'e' || bytes[j] == b'E') && matches!(bytes.get(j + 1), Some(b'-' | b'+')) {
            j += 1;
        }
        j += 1;
    }
    j
}

/// 扫 ASCII 单词（字母/下划线开头），返回结束位置。
fn scan_word(bytes: &[u8], i: usize) -> usize {
    let mut j = i;
    while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        j += 1;
    }
    j
}

fn json_spans(line: &str) -> Vec<(Range<usize>, TokenKind)> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            let end = scan_quoted(bytes, i, b'"');
            // 后面（跳过空白）是 ':' 的是键，按关键字色与值区分。
            let mut k = end;
            while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                k += 1;
            }
            let kind = if bytes.get(k) == Some(&b':') {
                TokenKind::Keyword
            } else {
                TokenKind::String
            };
            spans.push((i..end, kind));
            i = end;
        } else if b.is_ascii_digit()
            || (b == b'-' && bytes.get(i + 1).is_some_and(|c| c.is_ascii_digit()))
        {
            let end = scan_number(bytes, i);
            spans.push((i..end, TokenKind::Number));
            i = end;
        } else if b.is_ascii_alphabetic() {
            let end = scan_word(bytes, i);
            if matches!(&line[i..end], "true" | "false" | "null") {
                spans.push((i..end, TokenKind::Keyword));
            }
            i = end;
        } else {
            i += 1;
        }
    }
    spans
}

fn xml_spans(line: &str) -> Vec<(Range<usize>, TokenKind)> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if line[i..].starts_with("<!--") {
            let end = line[i + 4..]
                .find("-->")
                .map(|p| i + 4 + p + 3)
                .unwrap_or(bytes.len());
            spans.push((i..end, TokenKind::Comment));
            i = end;
        } else if bytes[i] == b'<' {
            // 标签：<name / </name / <?name / <!DOCTYPE，名字按关键字色，
            // 属性名 Identifier、属性值 String，直到 '>' 或行尾。
            i += 1;
            if i < bytes.len() && matches!(bytes[i], b'/' | b'?' | b'!') {
                i += 1;
            }
            if i < bytes.len() && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
                let end = {
                    let mut j = i;
                    while j < bytes.len()
                        && (bytes[j].is_ascii_alphanumeric()
                            || matches!(bytes[j], b'_' | b'-' | b':' | b'.'))
                    {
                        j += 1;
                    }
                    j
                };
                spans.push((i..end, TokenKind::Keyword));
                i = end;
            }
            while i < bytes.len() && bytes[i] != b'>' {
                let b = bytes[i];
                if b == b'"' || b == b'\'' {
                    let end = scan_quoted(bytes, i, b);
                    spans.push((i..end, TokenKind::String));
                    i = end;
                } else if b.is_ascii_alphabetic() || b == b'_' {
                    let mut j = i;
                    while j < bytes.len()
                        && (bytes[j].is_ascii_alphanumeric()
                            || matches!(bytes[j], b'_' | b'-' | b':' | b'.'))
                    {
                        j += 1;
                    }
                    spans.push((i..j, TokenKind::Identifier));
                    i = j;
                } else {
                    i += 1;
                }
            }
            i = (i + 1).min(bytes.len());
        } else {
            // 标签外文本按字符前进，避免在多字节字符中间切片。
            i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
        }
    }
    spans
}

fn yaml_spans(line: &str) -> Vec<(Range<usize>, TokenKind)> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    // 行首键：跳过缩进与 "- " 列表标记后，`key:` 的 key 按关键字色。
    let mut k = 0;
    while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
        k += 1;
    }
    if line[k..].starts_with("- ") {
        k += 2;
    }
    if k < bytes.len() && (bytes[k].is_ascii_alphabetic() || bytes[k] == b'_') {
        let end = scan_word(bytes, k);
        if bytes.get(end) == Some(&b':') {
            spans.push((k..end, TokenKind::Keyword));
            i = end + 1;
        }
    }
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'#' && (i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
            spans.push((i..bytes.len(), TokenKind::Comment));
            break;
        } else if b == b'"' || b == b'\'' {
            let end = scan_quoted(bytes, i, b);
            spans.push((i..end, TokenKind::String));
            i = end;
        } else if b.is_ascii_digit()
            || (b == b'-' && bytes.get(i + 1).is_some_and(|c| c.is_ascii_digit()))
        {
            let end = scan_number(bytes, i);
            spans.push((i..end, TokenKind::Number));
            i = end;
        } else if b.is_ascii_alphabetic() {
            let end = scan_word(bytes, i);
            if matches!(
                &line[i..end],
                "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~"
            ) {
                spans.push((i..end, TokenKind::Keyword));
            }
            i = end;
        } else {
            i += 1;
        }
    }
    spans
}

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

fn rust_spans(line: &str) -> Vec<(Range<usize>, TokenKind)> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            spans.push((i..bytes.len(), TokenKind::Comment));
            break;
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = line[i + 2..]
                .find("*/")
                .map(|p| i + 2 + p + 2)
                .unwrap_or(bytes.len());
            spans.push((i..end, TokenKind::Comment));
            i = end;
        } else if b == b'"' {
            let end = scan_quoted(bytes, i, b'"');
            spans.push((i..end, TokenKind::String));
            i = end;
        } else if b == b'\'' {
            // char 字面量 'x' / '\n'；生命周期 'a 不是字符串，跳过。
            let is_char = match bytes.get(i + 1) {
                Some(b'\\') => bytes.get(i + 3) == Some(&b'\''),
                Some(_) => bytes.get(i + 2) == Some(&b'\''),
                None => false,
            };
            if is_char {
                let end = scan_quoted(bytes, i, b'\'');
                spans.push((i..end, TokenKind::String));
                i = end;
            } else {
                i += 1;
            }
        } else if b.is_ascii_digit() {
            let end = scan_number(bytes, i);
            spans.push((i..end, TokenKind::Number));
            i = end;
        } else if b.is_ascii_alphabetic() || b == b'_' {
            let end = scan_word(bytes, i);
            // 原始字符串 r"..." / r#"..."#、字节串 b"..."：前缀并入字符串。
            if matches!(&line[i..end], "r" | "b" | "br") && bytes.get(end) == Some(&b'"') {
                let str_end = scan_quoted(bytes, end, b'"');
                spans.push((i..str_end, TokenKind::String));
                i = str_end;
                continue;
            }
            let kind = if RUST_KEYWORDS.contains(&&line[i..end]) {
                TokenKind::Keyword
            } else {
                TokenKind::Identifier
            };
            spans.push((i..end, kind));
            i = end;
        } else {
            i += 1;
        }
    }
    spans
}

const PYTHON_KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

fn python_spans(line: &str) -> Vec<(Range<usize>, TokenKind)> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'#' {
            spans.push((i..bytes.len(), TokenKind::Comment));
            break;
        } else if b == b'@' && bytes.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
            let end = scan_word(bytes, i + 1);
            spans.push((i..end, TokenKind::Keyword));
            i = end;
        } else if b == b'"' || b == b'\'' {
            // 三引号跨行不追踪：本行内找闭合，找不到到行尾。
            let end = if line[i..].starts_with("\"\"\"") || line[i..].starts_with("'''") {
                let quote = &line[i..i + 3];
                line[i + 3..]
                    .find(quote)
                    .map(|p| i + 3 + p + 3)
                    .unwrap_or(bytes.len())
            } else {
                scan_quoted(bytes, i, b)
            };
            spans.push((i..end, TokenKind::String));
            i = end;
        } else if b.is_ascii_digit() {
            let end = scan_number(bytes, i);
            spans.push((i..end, TokenKind::Number));
            i = end;
        } else if b.is_ascii_alphabetic() || b == b'_' {
            let end = scan_word(bytes, i);
            let word = &line[i..end];
            // 字符串前缀 f/r/b/u 组合后紧跟引号：整体按字符串。
            if word.len() <= 2
                && word
                    .chars()
                    .all(|c| matches!(c, 'f' | 'r' | 'b' | 'u' | 'F' | 'R' | 'B' | 'U'))
                && matches!(bytes.get(end), Some(b'"' | b'\''))
            {
                let quote = bytes[end];
                let str_end = scan_quoted(bytes, end, quote);
                spans.push((i..str_end, TokenKind::String));
                i = str_end;
                continue;
            }
            let kind = if PYTHON_KEYWORDS.contains(&word) {
                TokenKind::Keyword
            } else {
                TokenKind::Identifier
            };
            spans.push((i..end, kind));
            i = end;
        } else {
            i += 1;
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(line: &str) -> Vec<(&str, TokenKind)> {
        Language::Sql
            .spans(line)
            .into_iter()
            .map(|(r, k)| (&line[r], k))
            .collect()
    }

    #[test]
    fn sql_keywords_case_insensitive() {
        let got = kinds("select id, NAME from users Where age > 18 order by id limit 10");
        assert!(got.contains(&("select", TokenKind::Keyword)));
        assert!(got.contains(&("from", TokenKind::Keyword)));
        assert!(got.contains(&("Where", TokenKind::Keyword)));
        assert!(got.contains(&("order", TokenKind::Keyword)));
        assert!(got.contains(&("by", TokenKind::Keyword)));
        assert!(got.contains(&("limit", TokenKind::Keyword)));
        // 非关键字单词是标识符，不再像 egui 版那样无区间。
        assert!(got.contains(&("users", TokenKind::Identifier)));
        assert!(got.contains(&("id", TokenKind::Identifier)));
        assert!(got.contains(&("18", TokenKind::Number)));
    }

    #[test]
    fn sql_string_number_comment() {
        let got = kinds("INSERT INTO t VALUES ('it''s', 3.14); -- 注释");
        assert!(got.contains(&("INSERT", TokenKind::Keyword)));
        assert!(got.contains(&("'it''s'", TokenKind::String)));
        assert!(got.contains(&("3.14", TokenKind::Number)));
        assert!(got
            .iter()
            .any(|(t, k)| t.starts_with("--") && *k == TokenKind::Comment));
    }

    #[test]
    fn sql_block_comment_and_ddl() {
        let got = kinds("CREATE TABLE t (id INT PRIMARY KEY, name VARCHAR(50)) /* 主键 */");
        assert!(got.contains(&("CREATE", TokenKind::Keyword)));
        assert!(got.contains(&("INT", TokenKind::Keyword)));
        assert!(got.contains(&("PRIMARY", TokenKind::Keyword)));
        assert!(got.contains(&("50", TokenKind::Number)));
        assert!(got.contains(&("/* 主键 */", TokenKind::Comment)));
    }

    #[test]
    fn sql_quoted_identifiers_and_unclosed() {
        let got = kinds("SELECT `user name`, \"col\" FROM t WHERE x = '未闭合");
        assert!(got.contains(&("`user name`", TokenKind::Identifier)));
        assert!(got.contains(&("\"col\"", TokenKind::Identifier)));
        assert!(got.contains(&("'未闭合", TokenKind::String)));
        // 未闭合块注释：本行余下全是注释。
        let got = kinds("SELECT /* 未闭合 id");
        assert!(got.contains(&("/* 未闭合 id", TokenKind::Comment)));
        assert!(!got.iter().any(|(t, _)| *t == "id"));
    }

    #[test]
    fn spans_ordered_non_overlapping_utf8() {
        let line = "SELECT 名字, '值' FROM 表 WHERE n=1";
        let spans = Language::Sql.spans(line);
        let mut prev_end = 0;
        for (range, _) in &spans {
            assert!(range.start >= prev_end, "区间重叠或乱序：{spans:?}");
            assert!(line.is_char_boundary(range.start));
            assert!(line.is_char_boundary(range.end));
            prev_end = range.end;
        }
    }

    #[test]
    fn language_from_extension() {
        assert_eq!(
            Language::from_path(Path::new("a/b.sql")),
            Some(Language::Sql)
        );
        assert_eq!(Language::from_path(Path::new("a.SQL")), Some(Language::Sql));
        assert_eq!(Language::from_path(Path::new("a.ddl")), Some(Language::Sql));
        assert_eq!(Language::from_path(Path::new("a.dml")), Some(Language::Sql));
        assert_eq!(Language::from_path(Path::new("a.txt")), None);
        assert_eq!(Language::from_path(Path::new("sql")), None);
    }

    fn kinds_of(lang: Language, line: &str) -> Vec<(&str, TokenKind)> {
        lang.spans(line)
            .into_iter()
            .map(|(r, k)| (&line[r], k))
            .collect()
    }

    #[test]
    fn json_keys_values_literals() {
        let got = kinds_of(
            Language::Json,
            r#"{"name": "值", "n": -1.5e3, "ok": true, "x": null}"#,
        );
        assert!(got.contains(&("\"name\"", TokenKind::Keyword)));
        assert!(got.contains(&("\"值\"", TokenKind::String)));
        assert!(got.contains(&("-1.5e3", TokenKind::Number)));
        assert!(got.contains(&("true", TokenKind::Keyword)));
        assert!(got.contains(&("null", TokenKind::Keyword)));
    }

    #[test]
    fn xml_tags_attrs_comment() {
        let got = kinds_of(Language::Xml, r#"<item id="42">文本</item> <!-- 注释 -->"#);
        assert!(got.contains(&("item", TokenKind::Keyword)));
        assert!(got.contains(&("id", TokenKind::Identifier)));
        assert!(got.contains(&("\"42\"", TokenKind::String)));
        assert!(got
            .iter()
            .any(|(t, k)| t.starts_with("<!--") && *k == TokenKind::Comment));
    }

    #[test]
    fn yaml_keys_values_comment() {
        let got = kinds_of(Language::Yaml, "port: 8080 # 端口");
        assert!(got.contains(&("port", TokenKind::Keyword)));
        assert!(got.contains(&("8080", TokenKind::Number)));
        assert!(got
            .iter()
            .any(|(t, k)| t.starts_with('#') && *k == TokenKind::Comment));
        let got = kinds_of(Language::Yaml, "name: \"值\"");
        assert!(got.contains(&("\"值\"", TokenKind::String)));
        let got = kinds_of(Language::Yaml, "enabled: true");
        assert!(got.contains(&("true", TokenKind::Keyword)));
    }

    #[test]
    fn rust_keywords_string_comment_lifetime() {
        let got = kinds_of(
            Language::Rust,
            "fn main() { let s = \"hi\"; let n = 42u32; } // 注释",
        );
        assert!(got.contains(&("fn", TokenKind::Keyword)));
        assert!(got.contains(&("let", TokenKind::Keyword)));
        assert!(got.contains(&("\"hi\"", TokenKind::String)));
        assert!(got.contains(&("42u32", TokenKind::Number)));
        assert!(got
            .iter()
            .any(|(t, k)| t.starts_with("//") && *k == TokenKind::Comment));
        // 生命周期不误判为 char 字符串。
        let got = kinds_of(Language::Rust, "fn f<'a>(x: &'a str) -> &'a str { x }");
        assert!(!got.iter().any(|(_, k)| *k == TokenKind::String));
        let got = kinds_of(Language::Rust, "let c = 'x';");
        assert!(got.contains(&("'x'", TokenKind::String)));
    }

    #[test]
    fn python_keywords_string_comment_decorator() {
        let got = kinds_of(Language::Python, "def f(x): return f\"值{x}\"  # 注释");
        assert!(got.contains(&("def", TokenKind::Keyword)));
        assert!(got.contains(&("return", TokenKind::Keyword)));
        assert!(got.contains(&("f\"值{x}\"", TokenKind::String)));
        assert!(got
            .iter()
            .any(|(t, k)| t.starts_with('#') && *k == TokenKind::Comment));
        let got = kinds_of(Language::Python, "@dataclass");
        assert!(got.contains(&("@dataclass", TokenKind::Keyword)));
        let got = kinds_of(Language::Python, "x = None; y = 3.14");
        assert!(got.contains(&("None", TokenKind::Keyword)));
        assert!(got.contains(&("3.14", TokenKind::Number)));
    }

    #[test]
    fn new_language_extensions() {
        for (file, lang) in [
            ("a.json", Language::Json),
            ("a.JSON", Language::Json),
            ("a.xml", Language::Xml),
            ("a.yaml", Language::Yaml),
            ("a.yml", Language::Yaml),
            ("a.rs", Language::Rust),
            ("a.py", Language::Python),
        ] {
            assert_eq!(Language::from_path(Path::new(file)), Some(lang), "{file}");
        }
    }

    #[test]
    fn all_languages_spans_ordered_utf8() {
        for lang in [
            Language::Json,
            Language::Xml,
            Language::Yaml,
            Language::Rust,
            Language::Python,
        ] {
            let line = "键: \"值\" <tag a='1'> fn 名() # 注 // 注 123";
            let spans = lang.spans(line);
            let mut prev_end = 0;
            for (range, _) in &spans {
                assert!(range.start >= prev_end, "{lang:?} 区间重叠：{spans:?}");
                assert!(line.is_char_boundary(range.start));
                assert!(line.is_char_boundary(range.end));
                prev_end = range.end;
            }
        }
    }

    #[test]
    fn xcode_colors_match_egui_palette() {
        // 深色
        assert_eq!(color(TokenKind::Keyword, true), 0xFC5FA3);
        assert_eq!(color(TokenKind::String, true), 0xFC6A5D);
        assert_eq!(color(TokenKind::Number, true), 0xD0B8F5);
        assert_eq!(color(TokenKind::Comment, true), 0x6C7986);
        assert_eq!(color(TokenKind::Identifier, true), 0xE8E8ED);
        // 浅色
        assert_eq!(color(TokenKind::Keyword, false), 0x9B2393);
        assert_eq!(color(TokenKind::String, false), 0xC41A16);
        assert_eq!(color(TokenKind::Number, false), 0x1C00CF);
        assert_eq!(color(TokenKind::Comment, false), 0x5D6C79);
        assert_eq!(color(TokenKind::Identifier, false), 0x2C2C2E);
    }
}
