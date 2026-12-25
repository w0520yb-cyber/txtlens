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
            _ => None,
        }
    }

    /// 一行的着色区间（字节范围，与行文本的 UTF-8 字节对齐，
    /// 按出现顺序、互不重叠）。块注释跨行状态不追踪（只扫可见行）：
    /// `/*` 未闭合时本行余下按注释着色。
    pub fn spans(&self, line: &str) -> Vec<(Range<usize>, TokenKind)> {
        match self {
            Language::Sql => sql_spans(line),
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
