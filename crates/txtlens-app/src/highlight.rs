//! 轻量语法高亮：按扩展名选语言，只对可见行做词法扫描，
//! 不建全文索引、不影响大文件打开/滚动性能。先实现 SQL，
//! 后续语言在此加 Language 变体与扫描函数即可。

use std::ops::Range;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    Sql,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenKind {
    Keyword,
    Str,
    Number,
    Comment,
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

    /// 一行的着色区间（字节范围，与 line_text 的 UTF-8 字节对齐）。
    /// 块注释跨行状态不追踪（只扫可见行）：/* 未闭合时本行余下按注释着色。
    pub fn spans(&self, line: &str) -> Vec<(Range<usize>, TokenKind)> {
        match self {
            Language::Sql => sql_spans(line),
        }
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
        // 字符串 '...'（'' 转义）与引用标识符 `...` / "..."
        if b == b'\'' || b == b'`' || b == b'"' {
            let quote = b;
            let mut j = i + 1;
            while j < bytes.len() {
                if bytes[j] == quote {
                    if quote == b'\'' && bytes.get(j + 1) == Some(&b'\'') {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            spans.push((i..j.min(bytes.len()), TokenKind::Str));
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
        // 单词（关键字判定，大小写不敏感；中文标识符按字节跳过不着色）
        if b.is_ascii_alphabetic() || b == b'_' {
            let mut j = i;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            let word = &line[i..j];
            if SQL_KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(word)) {
                spans.push((i..j, TokenKind::Keyword));
            }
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
        assert!(!got.iter().any(|(t, _)| *t == "users"));
    }

    #[test]
    fn sql_string_number_comment() {
        let got = kinds("INSERT INTO t VALUES ('it''s', 3.14); -- 注释");
        assert!(got.contains(&("INSERT", TokenKind::Keyword)));
        assert!(got.contains(&("'it''s'", TokenKind::Str)));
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
    fn language_from_extension() {
        assert_eq!(
            Language::from_path(Path::new("a/b.sql")),
            Some(Language::Sql)
        );
        assert_eq!(Language::from_path(Path::new("a.SQL")), Some(Language::Sql));
        assert_eq!(Language::from_path(Path::new("a.ddl")), Some(Language::Sql));
        assert_eq!(Language::from_path(Path::new("a.txt")), None);
    }
}
