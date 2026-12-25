//! Markdown 预览纯解析层：文本 -> 块/行内模型，不含任何渲染代码。
//!
//! 移植自 egui 版 `crates/txtlens-app/src/markdown.rs` 的手写解析器
//! （零依赖、常用子集），模型按 GPUI 渲染需要拍平：
//! - 标题只留纯文本（行内标记剥掉、链接留文字）；
//! - 表格单元格是纯文本字符串；
//! - 引用拍平为一段行内（引用内的标题/列表等块结构不保留）；
//! - 列表项为 `(depth, ordered, inlines)`，有序序号不保留
//!   （渲染层按出现顺序编号）；
//! - `Bold`/`Italic`/`Strike`/`Link` 的内容拍平为纯文本，
//!   嵌套样式（如 `**粗 *斜***`）只保留最外层样式与全部文字；
//! - 图片降级为文本 `[图片：alt]`（与 egui 版渲染占位一致）。
//!
//! 不支持的语法如实降级为普通文本、不吞字：脚注（`[^1]` 与
//! `[^1]: 定义`）、任务框（`- [ ]` 里的 `[ ]` 留在列表项文本里）、
//! HTML 标签/块、引用式链接（`[文字][1]`）、自动链接（`<https://…>`）。
//! 未闭合的行内标记同样按普通文本保留。

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Bold(String),
    Italic(String),
    Strike(String),
    Code(String),
    Link { text: String, url: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading {
        level: u8,
        /// 纯文本（已剥行内标记）。
        text: String,
    },
    Paragraph(Vec<Inline>),
    /// 围栏代码块原文（不含围栏行，行间以 `\n` 连接）。
    CodeBlock(String),
    Quote(Vec<Inline>),
    List {
        /// `(嵌套深度 0 起, 是否有序, 行内内容)`。
        items: Vec<(usize, bool, Vec<Inline>)>,
    },
    Table {
        /// 表头单元格纯文本。
        headers: Vec<String>,
        /// 每行单元格纯文本，列数与表头对齐（缺补空、多截断）。
        rows: Vec<Vec<String>>,
    },
    Rule,
}

/// 解析 Markdown 文本为块模型（纯函数）。
pub fn parse(src: &str) -> Vec<Block> {
    let lines: Vec<&str> = src.lines().collect();
    parse_lines(&lines)
}

fn parse_lines(lines: &[&str]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        let trimmed = line.trim_start();
        // 代码围栏 ``` / ~~~（闭合围栏同字符、长度不短于开围栏）
        if let Some((fence_char, fence_len)) = fence_marker(trimmed) {
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !is_fence_close(lines[i].trim_start(), fence_char, fence_len) {
                code.push(lines[i]);
                i += 1;
            }
            i = (i + 1).min(lines.len()); // 跳过闭合围栏（未闭合则到尾）
            blocks.push(Block::CodeBlock(code.join("\n")));
            continue;
        }
        if let Some((level, content)) = atx_heading(trimmed) {
            blocks.push(Block::Heading {
                level,
                text: plain_text(&parse_inlines(content)),
            });
            i += 1;
            continue;
        }
        if is_rule(trimmed) {
            blocks.push(Block::Rule);
            i += 1;
            continue;
        }
        if trimmed.starts_with('>') {
            let mut inner: Vec<&str> = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim_start();
                if let Some(rest) = t.strip_prefix('>') {
                    inner.push(rest.strip_prefix(' ').unwrap_or(rest).trim());
                    i += 1;
                } else {
                    break;
                }
            }
            let inner: Vec<&str> = inner.into_iter().filter(|l| !l.is_empty()).collect();
            blocks.push(Block::Quote(parse_inlines(&join_lines(&inner))));
            continue;
        }
        if is_table_start(lines, i) {
            let headers = split_row(line);
            let width = headers.len();
            i += 2; // 表头 + 分隔行
            let mut rows = Vec::new();
            while i < lines.len() && !lines[i].trim().is_empty() && lines[i].contains('|') {
                let mut cells = split_row(lines[i]);
                cells.resize(width, String::new());
                cells.truncate(width);
                rows.push(cells);
                i += 1;
            }
            blocks.push(Block::Table { headers, rows });
            continue;
        }
        if list_item(line).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                if let Some(item) = list_item(lines[i]) {
                    items.push(item);
                    i += 1;
                } else if !lines[i].trim().is_empty()
                    && lines[i].starts_with([' ', '\t'])
                    && !items.is_empty()
                {
                    // 缩进续行并入上一项。
                    let extra = parse_inlines(lines[i].trim());
                    let last = items.last_mut().expect("items 非空");
                    last.2.push(Inline::Text(" ".into()));
                    last.2.extend(extra);
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(Block::List { items });
            continue;
        }
        // 段落：收集到空行或下一块起始；单行 + ===/--- 为 Setext 标题。
        // 脚注定义、HTML 块等不支持语法都落到这里按文本保留。
        let mut para = vec![line.trim()];
        i += 1;
        if i < lines.len() {
            let under = lines[i].trim();
            let level = if !under.is_empty() && under.chars().all(|c| c == '=') {
                Some(1)
            } else if under.len() >= 2 && under.chars().all(|c| c == '-') {
                Some(2)
            } else {
                None
            };
            if let Some(level) = level {
                blocks.push(Block::Heading {
                    level,
                    text: plain_text(&parse_inlines(para[0])),
                });
                i += 1;
                continue;
            }
        }
        while i < lines.len() && !lines[i].trim().is_empty() && !is_block_start(lines, i) {
            para.push(lines[i].trim());
            i += 1;
        }
        blocks.push(Block::Paragraph(parse_inlines(&join_lines(&para))));
    }
    blocks
}

fn fence_marker(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let len = trimmed.chars().take_while(|c| *c == first).count();
    // 反引号围栏的信息串里不能再有反引号（那是行内代码段落）。
    if len >= 3 && !(first == '`' && trimmed[len..].contains('`')) {
        Some((first, len))
    } else {
        None
    }
}

fn is_fence_close(trimmed: &str, fence_char: char, fence_len: usize) -> bool {
    let len = trimmed.chars().take_while(|c| *c == fence_char).count();
    len >= fence_len && trimmed[len..].trim().is_empty()
}

fn atx_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut content = rest.trim();
    // 闭合序列 `## 标题 ##`：只剥前面有空白的尾随 #，不吃 `C#`。
    let trailing = content.chars().rev().take_while(|c| *c == '#').count();
    if trailing > 0 && trailing < content.len() {
        let before = &content[..content.len() - trailing];
        if before.ends_with([' ', '\t']) {
            content = before.trim_end();
        }
    }
    Some((hashes as u8, content))
}

fn is_rule(trimmed: &str) -> bool {
    let mut chars = trimmed.chars().filter(|c| !c.is_whitespace());
    let Some(first) = chars.next() else {
        return false;
    };
    matches!(first, '-' | '*' | '_')
        && trimmed.chars().filter(|c| *c == first).count() >= 3
        && chars.all(|c| c == first)
}

/// 表格一行 -> 单元格纯文本。`\|` 是转义竖线、行内代码里的 `|`
/// 不切列；单元格行内标记剥为纯文本。
fn split_row(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut chars = t.chars().peekable();
    let mut in_code = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cell.push('|');
            }
            '`' => {
                in_code = !in_code;
                cell.push(c);
            }
            '|' if !in_code => cells.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    cells.push(cell);
    cells
        .iter()
        .map(|c| plain_text(&parse_inlines(c.trim())))
        .collect()
}

fn is_table_start(lines: &[&str], i: usize) -> bool {
    if !lines[i].contains('|') || i + 1 >= lines.len() {
        return false;
    }
    let sep = lines[i + 1].trim();
    if !sep.contains('-') {
        return false;
    }
    let cells: Vec<&str> = sep.trim_matches('|').split('|').map(|c| c.trim()).collect();
    !cells.is_empty()
        && cells.iter().all(|c| {
            let c = c.strip_prefix(':').unwrap_or(c);
            let c = c.strip_suffix(':').unwrap_or(c);
            !c.is_empty() && c.chars().all(|ch| ch == '-')
        })
        && cells.len() == split_row(lines[i]).len()
}

fn list_item(line: &str) -> Option<(usize, bool, Vec<Inline>)> {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let expanded = line[..indent].replace('\t', "    ").len();
    let rest = line[indent..].trim_start();
    let depth = expanded / 2;
    // 无序：- / * / + 后跟空格（--- 分割线已先处理）。
    // 任务框 `- [ ] x` 不支持：`[ ] x` 原样留在行内文本里。
    if let Some(content) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        return Some((depth, false, parse_inlines(content.trim())));
    }
    // 有序：数字 + . 或 ) + 空格（序号不保留，渲染层重排）。
    let digits: usize = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 {
        let after = &rest[digits..];
        if let Some(content) = after
            .strip_prefix(". ")
            .or_else(|| after.strip_prefix(") "))
        {
            return Some((depth, true, parse_inlines(content.trim())));
        }
    }
    None
}

fn is_block_start(lines: &[&str], i: usize) -> bool {
    let trimmed = lines[i].trim_start();
    fence_marker(trimmed).is_some()
        || atx_heading(trimmed).is_some()
        || is_rule(trimmed)
        || trimmed.starts_with('>')
        || list_item(lines[i]).is_some()
        || is_table_start(lines, i)
}

/// 段落多行合并：英文词间补空格，中文相邻不补，避免渲染出多余空隙。
fn join_lines(lines: &[&str]) -> String {
    let mut out = String::new();
    for line in lines {
        if !out.is_empty() {
            let prev = out.chars().last().unwrap_or(' ');
            let next = line.chars().next().unwrap_or(' ');
            if prev.is_ascii_alphanumeric() && next.is_ascii_alphanumeric() {
                out.push(' ');
            }
        }
        out.push_str(line);
    }
    out
}

/// 行内模型拍平为纯文本（标题/表格单元格用）。
fn plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(t)
            | Inline::Bold(t)
            | Inline::Italic(t)
            | Inline::Strike(t)
            | Inline::Code(t) => out.push_str(t),
            Inline::Link { text, .. } => out.push_str(text),
        }
    }
    out
}

/// 解析行内标记（纯函数）：加粗/斜体/删除线/行内代码/链接。
/// 图片降级为文本占位；脚注、HTML、引用式链接按普通文本保留；
/// 未闭合标记按普通文本保留，不吞字。
pub fn parse_inlines(text: &str) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let mut buf = String::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    let flush = |buf: &mut String, out: &mut Vec<Inline>| {
        if !buf.is_empty() {
            out.push(Inline::Text(std::mem::take(buf)));
        }
    };
    while i < text.len() {
        let rest = &text[i..];
        // 转义：\* 等按字面字符。
        if rest.starts_with('\\') && rest.len() > 1 {
            let ch = rest[1..].chars().next().unwrap_or('\\');
            if ch.is_ascii_punctuation() {
                buf.push(ch);
                i += 1 + ch.len_utf8();
                continue;
            }
        }
        // 行内代码：开/闭反引号串等长（支持 ``含 ` 的代码``）。
        if rest.starts_with('`') {
            let ticks = rest.chars().take_while(|c| *c == '`').count();
            let marker = &rest[..ticks];
            if let Some(end) = rest[ticks..].find(marker) {
                let mut code = &rest[ticks..ticks + end];
                if code.len() > 1
                    && code.starts_with(' ')
                    && code.ends_with(' ')
                    && !code.trim().is_empty()
                {
                    code = &code[1..code.len() - 1];
                }
                flush(&mut buf, &mut out);
                out.push(Inline::Code(code.to_owned()));
                i += ticks + end + ticks;
                continue;
            }
        }
        if rest.starts_with("![") || rest.starts_with('[') {
            let image = rest.starts_with("![");
            let open = if image { 2 } else { 1 };
            if let Some(close) = rest[open..].find("](") {
                let label = &rest[open..open + close];
                // 脚注引用 [^1] 不当链接（也不支持脚注，降级文本）。
                if !label.starts_with('^') {
                    let url_start = open + close + 2;
                    if let Some(end) = rest[url_start..].find(')') {
                        let url = rest[url_start..url_start + end]
                            .split_whitespace()
                            .next()
                            .unwrap_or("")
                            .trim_matches(['<', '>'])
                            .to_owned();
                        flush(&mut buf, &mut out);
                        if image {
                            let label = if label.is_empty() {
                                "[图片]".to_owned()
                            } else {
                                format!("[图片：{label}]")
                            };
                            out.push(Inline::Text(label));
                        } else {
                            out.push(Inline::Link {
                                text: plain_text(&parse_inlines(label)),
                                url,
                            });
                        }
                        i += url_start + end + 1;
                        continue;
                    }
                }
            }
        }
        let mut matched = false;
        // ***粗斜*** 拍平为 Bold（模型无组合样式）；其余同 egui 版顺序。
        for (marker, wrap) in [
            ("***", 0u8),
            ("___", 0),
            ("**", 0),
            ("__", 0),
            ("~~", 2),
            ("*", 1),
            ("_", 1),
        ] {
            if !rest.starts_with(marker) {
                continue;
            }
            // 下划线强调不处理词内下划线（snake_case 不误伤）。
            if marker.starts_with('_') && i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
                continue;
            }
            let inner_start = marker.len();
            // 找合法闭合：内容非空、不以空白开头/结尾；删除线内容里
            // 不许再有单个 ~（范围符号 Q-19~23 之类绝不能拼成删除线）。
            let mut search_from = inner_start;
            let mut found = None;
            while let Some(rel) = rest[search_from..].find(marker) {
                let end = search_from + rel - inner_start;
                let inner = &rest[inner_start..inner_start + end];
                let valid = !inner.is_empty()
                    && !inner.starts_with(char::is_whitespace)
                    && !inner.ends_with(char::is_whitespace)
                    && !(marker == "~~" && inner.contains('~'));
                if valid {
                    found = Some(end);
                    break;
                }
                search_from += rel + marker.len();
                if search_from >= rest.len() {
                    break;
                }
            }
            if let Some(end) = found {
                let inner = &rest[inner_start..inner_start + end];
                flush(&mut buf, &mut out);
                // 嵌套样式拍平：只留文字，样式取最外层。
                let plain = plain_text(&parse_inlines(inner));
                out.push(match wrap {
                    0 => Inline::Bold(plain),
                    2 => Inline::Strike(plain),
                    _ => Inline::Italic(plain),
                });
                i += inner_start + end + marker.len();
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        let ch = rest.chars().next().unwrap_or(' ');
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut buf, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(inlines: &[Inline]) -> String {
        plain_text(inlines)
    }

    #[test]
    fn headings_levels_and_plain_text() {
        let blocks = parse("# 一级\n\n### 三级 **标题**\n\n正文段落\n");
        assert_eq!(blocks.len(), 3);
        assert_eq!(
            blocks[0],
            Block::Heading {
                level: 1,
                text: "一级".into()
            }
        );
        assert_eq!(
            blocks[1],
            Block::Heading {
                level: 3,
                text: "三级 标题".into()
            }
        );
        assert!(matches!(blocks[2], Block::Paragraph(_)));
        // # 后无空格不是标题；7 个 # 也不是。
        assert!(matches!(parse("#无空格\n")[0], Block::Paragraph(_)));
        assert!(matches!(parse("####### 七\n")[0], Block::Paragraph(_)));
        // 闭合序列剥掉，但 C# 的 # 保留。
        assert_eq!(
            parse("## 标题 ##\n")[0],
            Block::Heading {
                level: 2,
                text: "标题".into()
            }
        );
        assert_eq!(
            parse("# C# 入门\n")[0],
            Block::Heading {
                level: 1,
                text: "C# 入门".into()
            }
        );
        // Setext 标题。
        assert_eq!(
            parse("大标题\n===\n\n小标题\n---\n"),
            vec![
                Block::Heading {
                    level: 1,
                    text: "大标题".into()
                },
                Block::Heading {
                    level: 2,
                    text: "小标题".into()
                },
            ]
        );
    }

    #[test]
    fn inline_styles_code_link_image() {
        let inlines = parse_inlines(
            "普通 **加粗** *斜体* ~~删除~~ `code` [链接](https://example.com) ![图注](a.png) 尾",
        );
        assert!(inlines.contains(&Inline::Bold("加粗".into())));
        assert!(inlines.contains(&Inline::Italic("斜体".into())));
        assert!(inlines.contains(&Inline::Strike("删除".into())));
        assert!(inlines.contains(&Inline::Code("code".into())));
        assert!(inlines.contains(&Inline::Link {
            text: "链接".into(),
            url: "https://example.com".into(),
        }));
        // 图片降级为文本占位。
        assert!(inlines.contains(&Inline::Text("[图片：图注]".into())));
        assert_eq!(
            text_of(&inlines),
            "普通 加粗 斜体 删除 code 链接 [图片：图注] 尾"
        );
        // 未闭合标记按普通文本，不吞字。
        assert_eq!(text_of(&parse_inlines("a **未闭合")), "a **未闭合");
        // 代码内标记不解析；双反引号可含单反引号。
        assert_eq!(
            parse_inlines("`**不是加粗**`"),
            vec![Inline::Code("**不是加粗**".into())]
        );
        assert_eq!(
            parse_inlines("``a ` b``"),
            vec![Inline::Code("a ` b".into())]
        );
        // 嵌套样式拍平为最外层 + 全部文字；*** 归 Bold。
        assert_eq!(
            parse_inlines("**粗 *斜* 尾**"),
            vec![Inline::Bold("粗 斜 尾".into())]
        );
        assert_eq!(
            parse_inlines("***粗斜***"),
            vec![Inline::Bold("粗斜".into())]
        );
        // snake_case 不误伤；链接带标题只取 URL。
        assert_eq!(
            text_of(&parse_inlines("snake_case_name")),
            "snake_case_name"
        );
        assert!(
            parse_inlines("[x](https://a.b \"标题\")").contains(&Inline::Link {
                text: "x".into(),
                url: "https://a.b".into(),
            })
        );
    }

    #[test]
    fn lists_nested_ordered_and_continuation() {
        let blocks = parse("- 甲\n- 乙\n  - 乙一\n    - 深层\n\n1. 第一\n2. 第二\n");
        assert_eq!(blocks.len(), 2);
        match &blocks[0] {
            Block::List { items } => {
                assert_eq!(items.len(), 4);
                assert_eq!(items[0].0, 0);
                assert_eq!(items[2].0, 1);
                assert_eq!(items[3].0, 2);
                assert!(items.iter().all(|i| !i.1));
                assert_eq!(text_of(&items[2].2), "乙一");
            }
            other => panic!("应为列表，实际 {other:?}"),
        }
        match &blocks[1] {
            Block::List { items } => {
                assert_eq!(items.len(), 2);
                assert!(items.iter().all(|i| i.1));
                assert_eq!(text_of(&items[0].2), "第一");
            }
            other => panic!("应为有序列表，实际 {other:?}"),
        }
        // 缩进续行并入上一项。
        match &parse("- 甲\n  续行\n")[0] {
            Block::List { items } => assert_eq!(text_of(&items[0].2), "甲 续行"),
            other => panic!("应为列表，实际 {other:?}"),
        }
    }

    #[test]
    fn code_block_preserves_lines_and_markers() {
        let blocks = parse("```rust\nfn main() {\n    // **不是加粗**\n}\n```\n\n后文\n");
        assert_eq!(
            blocks[0],
            Block::CodeBlock("fn main() {\n    // **不是加粗**\n}".into())
        );
        assert!(matches!(blocks[1], Block::Paragraph(_)));
        // 未闭合围栏：剩余内容都算代码，不丢。
        assert_eq!(parse("```\nabc")[0], Block::CodeBlock("abc".into()));
        // ~~~ 围栏；四反引号围栏内可含三反引号行。
        assert_eq!(parse("~~~\nx\n~~~\n")[0], Block::CodeBlock("x".into()));
        assert_eq!(
            parse("````\n```\n````\n")[0],
            Block::CodeBlock("```".into())
        );
    }

    #[test]
    fn quote_rule_and_table() {
        let blocks = parse(
            "> 引用一行\n> 第二行 **粗**\n\n---\n\n| 名称 | 值 |\n| --- | ---: |\n| 甲 | **1** |\n| 乙 | 2 |\n",
        );
        match &blocks[0] {
            Block::Quote(inlines) => {
                assert!(text_of(inlines).contains("引用一行"));
                assert!(inlines.contains(&Inline::Bold("粗".into())));
            }
            other => panic!("应为引用，实际 {other:?}"),
        }
        assert_eq!(blocks[1], Block::Rule);
        assert_eq!(
            blocks[2],
            Block::Table {
                headers: vec!["名称".into(), "值".into()],
                rows: vec![vec!["甲".into(), "1".into()], vec!["乙".into(), "2".into()],],
            }
        );
        // 无首尾竖线、缺列补空、多列截断、\| 与代码内竖线不切列。
        let blocks = parse("a | b\n--- | ---\n只有一列 |\nx | y | z\np \\| q | `m|n`\n");
        assert_eq!(
            blocks[0],
            Block::Table {
                headers: vec!["a".into(), "b".into()],
                rows: vec![
                    vec!["只有一列".into(), "".into()],
                    vec!["x".into(), "y".into()],
                    vec!["p | q".into(), "m|n".into()],
                ],
            }
        );
        // 分隔行列数对不上不是表格。
        assert!(matches!(
            parse("| a | b |\n| --- |\n")[0],
            Block::Paragraph(_)
        ));
    }

    #[test]
    fn single_tilde_range_never_strikes() {
        // 真机截图回归（同 egui 版）：Q-19~23、12-07~12-10 这类范围
        // 符号不能触发删除线。
        let blocks = parse(
            "> 状态：**第八轮对齐完成**，第一轮（12-07，问题 Q-19~23）；第二轮（12-10）推翻/放宽，新增对象（Q-24~29）；范围 12-07~12-10。\n",
        );
        match &blocks[0] {
            Block::Quote(inlines) => {
                assert!(
                    !inlines.iter().any(|i| matches!(i, Inline::Strike(_))),
                    "单 ~ 范围不应产生删除线：{inlines:?}"
                );
                assert!(text_of(inlines).contains("Q-19~23"));
                assert!(text_of(inlines).contains("Q-24~29"));
                let bolds: Vec<&str> = inlines
                    .iter()
                    .filter_map(|i| match i {
                        Inline::Bold(t) => Some(t.as_str()),
                        _ => None,
                    })
                    .collect();
                assert_eq!(bolds, vec!["第八轮对齐完成"]);
            }
            other => panic!("应为引用，实际 {other:?}"),
        }
        // 双波浪仍是删除线；单波浪配对出现也只是普通文本；
        // 内容含单个 ~ 的 ~~…~~ 也不拼。
        assert!(parse_inlines("~~删~~").contains(&Inline::Strike("删".into())));
        assert_eq!(text_of(&parse_inlines("a~b~c")), "a~b~c");
        assert!(!parse_inlines("a~b~c")
            .iter()
            .any(|i| matches!(i, Inline::Strike(_))));
        assert!(!parse_inlines("~~a~b~~")
            .iter()
            .any(|i| matches!(i, Inline::Strike(_))));
    }

    #[test]
    fn unsupported_syntax_degrades_to_text() {
        // 脚注引用与定义：原样文本，不当链接、不吞字。
        let blocks = parse("正文[^1]继续\n\n[^1]: 脚注定义\n");
        match &blocks[0] {
            Block::Paragraph(inlines) => {
                assert_eq!(text_of(inlines), "正文[^1]继续");
                assert!(!inlines.iter().any(|i| matches!(i, Inline::Link { .. })));
            }
            other => panic!("应为段落，实际 {other:?}"),
        }
        match &blocks[1] {
            Block::Paragraph(inlines) => assert_eq!(text_of(inlines), "[^1]: 脚注定义"),
            other => panic!("应为段落，实际 {other:?}"),
        }
        // 任务框：仍是列表项，[ ] / [x] 留在文本里。
        match &parse("- [ ] 待办\n- [x] 已办\n")[0] {
            Block::List { items } => {
                assert_eq!(text_of(&items[0].2), "[ ] 待办");
                assert_eq!(text_of(&items[1].2), "[x] 已办");
            }
            other => panic!("应为列表，实际 {other:?}"),
        }
        // HTML 块与行内标签、引用式链接、自动链接：原样文本。
        let blocks = parse("<div>\n<b>粗</b> 与 [文字][1] 与 <https://example.com>\n</div>\n");
        match &blocks[0] {
            Block::Paragraph(inlines) => {
                let text = text_of(inlines);
                assert!(text.contains("<b>粗</b>"), "实际：{text}");
                assert!(text.contains("[文字][1]"), "实际：{text}");
                assert!(text.contains("<https://example.com>"), "实际：{text}");
                assert!(!inlines.iter().any(|i| matches!(i, Inline::Link { .. })));
            }
            other => panic!("应为段落，实际 {other:?}"),
        }
    }

    #[test]
    fn paragraphs_join_and_block_boundaries() {
        // 中文相邻不补空格，英文词间补空格；标题打断段落。
        let blocks = parse("第一行\n第二行\n\nhello\nworld\n\n段落\n# 标题\n");
        assert_eq!(blocks.len(), 4);
        match &blocks[0] {
            Block::Paragraph(inlines) => assert_eq!(text_of(inlines), "第一行第二行"),
            other => panic!("应为段落，实际 {other:?}"),
        }
        match &blocks[1] {
            Block::Paragraph(inlines) => assert_eq!(text_of(inlines), "hello world"),
            other => panic!("应为段落，实际 {other:?}"),
        }
        assert!(matches!(blocks[2], Block::Paragraph(_)));
        assert_eq!(
            blocks[3],
            Block::Heading {
                level: 1,
                text: "标题".into()
            }
        );
        assert!(parse("").is_empty());
        assert!(parse("\n\n  \n").is_empty());
    }
}
