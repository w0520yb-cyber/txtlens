//! Markdown 预览：轻量手写解析（块 + 行内模型）+ egui 自绘。
//!
//! 选型理由：不引入 pulldown-cmark / egui_commonmark，避免与 eframe 0.29
//! 的版本耦合与额外依赖体积；预览只需常用子集（标题/段落/列表/引用/
//! 代码/表格/链接/图片占位），手写解析可测、零依赖、三平台一致。
//! 解析是纯函数（文本 -> Block 模型），渲染只读模型，不碰文档。

use std::path::Path;

use eframe::egui::{self, Color32, RichText};

/// 预览大文件保护：超过此字节数禁用预览（避免整文件读入内存）。
pub const MAX_PREVIEW_BYTES: u64 = 5 * 1024 * 1024;
/// 预览大文件保护：超过此行数禁用预览。
pub const MAX_PREVIEW_LINES: usize = 200_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Bold(Vec<Inline>),
    Italic(Vec<Inline>),
    Strike(Vec<Inline>),
    Code(String),
    Link { text: Vec<Inline>, url: String },
    Image { alt: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    /// 嵌套深度（0 起）。
    pub depth: usize,
    /// 有序列表序号；无序为 None。
    pub number: Option<u64>,
    pub inlines: Vec<Inline>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading {
        level: u8,
        inlines: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    Code(String),
    List(Vec<ListItem>),
    Quote(Vec<Block>),
    Rule,
    Table {
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
}

/// 文件名是否为 Markdown（.md / .markdown，大小写不敏感）。
pub fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
        .unwrap_or(false)
}

/// 大文件保护判定：字节或行数任一超限即禁用预览。
pub fn preview_allowed(byte_len: u64, line_count: usize) -> bool {
    byte_len <= MAX_PREVIEW_BYTES && line_count <= MAX_PREVIEW_LINES
}

/// 阅读区宽度：窗口宽时上限 1100px，窄时左右各留 48px 边距。
/// （旧版写死 720px，1920 屏上两侧巨大空白、表格被挤塌。）
pub fn reading_width(available: f32) -> f32 {
    (available - 96.0).clamp(200.0, 1100.0)
}

/// 文本显示宽度单位：CJK/全角记 2，其余记 1（列宽加权用）。
fn display_width(text: &str) -> f32 {
    text.chars()
        .map(|c| {
            if ('\u{1100}'..='\u{115f}').contains(&c)
                || ('\u{2e80}'..='\u{a4cf}').contains(&c)
                || ('\u{ac00}'..='\u{d7a3}').contains(&c)
                || ('\u{f900}'..='\u{faff}').contains(&c)
                || ('\u{fe30}'..='\u{fe6f}').contains(&c)
                || ('\u{ff00}'..='\u{ff60}').contains(&c)
                || ('\u{20000}'..='\u{3fffd}').contains(&c)
            {
                2.0
            } else {
                1.0
            }
        })
        .sum()
}

fn inlines_display_width(inlines: &[Inline]) -> f32 {
    inlines
        .iter()
        .map(|i| match i {
            Inline::Text(t) | Inline::Code(t) => display_width(t),
            Inline::Bold(v) | Inline::Italic(v) | Inline::Strike(v) => inlines_display_width(v),
            Inline::Link { text, .. } => inlines_display_width(text),
            Inline::Image { alt } => display_width(alt),
        })
        .sum()
}

/// 表格列宽：按每列内容显示宽度加权分配，总宽占满阅读区。
/// 权重取最长单元格显示宽度的 0.65 次方 抑制极端长列独占；每列保底宽度，
/// 避免 egui Grid 按最小内容收缩导致长文本列塌陷竖排。
pub fn table_column_widths(
    header: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    total: f32,
) -> Vec<f32> {
    let cols = header.len().max(1);
    let mut weights: Vec<f32> = (0..cols)
        .map(|c| {
            let mut longest = header.get(c).map_or(0.0, |h| inlines_display_width(h));
            for row in rows {
                if let Some(cell) = row.get(c) {
                    longest = longest.max(inlines_display_width(cell));
                }
            }
            // 表头通常短但不应被压没：权重下限相当于约 6 个汉字。
            longest.clamp(12.0, 72.0).powf(0.65)
        })
        .collect();
    if weights.iter().sum::<f32>() <= 0.0 {
        weights = vec![1.0; cols];
    }
    // 保底列宽：总宽够时 90px（约 6 汉字横排），不够时均分下限。
    let min_w = (total / cols as f32).min(90.0);
    let mut widths = vec![min_w; cols];
    let remaining = (total - min_w * cols as f32).max(0.0);
    let weight_sum: f32 = weights.iter().sum();
    for (w, weight) in widths.iter_mut().zip(&weights) {
        *w += remaining * weight / weight_sum;
    }
    widths
}

/// 解析 Markdown 文本为块模型（纯函数）。
pub fn parse(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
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
        // 代码围栏 ``` / ~~~
        if let Some(fence) = fence_marker(trimmed) {
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                code.push(lines[i]);
                i += 1;
            }
            i = (i + 1).min(lines.len()); // 跳过闭合围栏（未闭合则到尾）
            blocks.push(Block::Code(code.join("\n")));
            continue;
        }
        if let Some((level, content)) = atx_heading(trimmed) {
            blocks.push(Block::Heading {
                level,
                inlines: parse_inlines(content),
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
            let mut inner = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim_start();
                if let Some(rest) = t.strip_prefix('>') {
                    inner.push(rest.strip_prefix(' ').unwrap_or(rest));
                    i += 1;
                } else {
                    break;
                }
            }
            let inner_refs: Vec<&str> = inner;
            blocks.push(Block::Quote(parse_lines(&inner_refs)));
            continue;
        }
        if is_table_start(lines, i) {
            let header = split_row(line);
            let width = header.len();
            i += 2; // 表头 + 分隔行
            let mut rows = Vec::new();
            while i < lines.len() && !lines[i].trim().is_empty() && lines[i].contains('|') {
                let mut cells = split_row(lines[i]);
                cells.resize(width, Vec::new());
                cells.truncate(width);
                rows.push(cells);
                i += 1;
            }
            blocks.push(Block::Table { header, rows });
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
                    last.inlines.push(Inline::Text(" ".into()));
                    last.inlines.extend(extra);
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(Block::List(items));
            continue;
        }
        // 段落：收集到空行或下一块起始；单行 + ===/--- 为 Setext 标题。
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
                    inlines: parse_inlines(para[0]),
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

fn fence_marker(trimmed: &str) -> Option<&'static str> {
    if trimmed.starts_with("```") {
        Some("```")
    } else if trimmed.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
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
    Some((hashes as u8, rest.trim().trim_end_matches('#').trim_end()))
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

fn split_row(line: &str) -> Vec<Vec<Inline>> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').map(|c| parse_inlines(c.trim())).collect()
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

fn list_item(line: &str) -> Option<ListItem> {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let expanded = line[..indent].replace('\t', "    ").len();
    let rest = line[indent..].trim_start();
    let depth = expanded / 2;
    // 无序：- / * / + 后跟空格（--- 分割线已先处理）。
    if let Some(content) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        return Some(ListItem {
            depth,
            number: None,
            inlines: parse_inlines(content.trim()),
        });
    }
    // 有序：数字 + . 或 ) + 空格。
    let digits: usize = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 {
        let after = &rest[digits..];
        if let Some(content) = after
            .strip_prefix(". ")
            .or_else(|| after.strip_prefix(") "))
        {
            return Some(ListItem {
                depth,
                number: rest[..digits].parse().ok(),
                inlines: parse_inlines(content.trim()),
            });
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

/// 解析行内标记（纯函数）：加粗/斜体/删除线/行内代码/链接/图片占位。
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
        if let Some(after_tick) = rest.strip_prefix('`') {
            if let Some(end) = after_tick.find('`') {
                flush(&mut buf, &mut out);
                out.push(Inline::Code(rest[1..1 + end].to_owned()));
                i += end + 2;
                continue;
            }
        }
        if rest.starts_with("![") || rest.starts_with('[') {
            let image = rest.starts_with("![");
            let open = if image { 2 } else { 1 };
            if let Some(close) = rest[open..].find("](") {
                let label = &rest[open..open + close];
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
                        out.push(Inline::Image {
                            alt: label.to_owned(),
                        });
                    } else {
                        out.push(Inline::Link {
                            text: parse_inlines(label),
                            url,
                        });
                    }
                    i += url_start + end + 1;
                    continue;
                }
            }
        }
        let mut matched = false;
        for (marker, wrap) in [("**", 0u8), ("__", 0), ("~~", 2), ("*", 1), ("_", 1)] {
            if !rest.starts_with(marker) {
                continue;
            }
            // 下划线斜体不处理词内下划线（snake_case 不误伤）。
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
                {
                    let inner = &rest[inner_start..inner_start + end];
                    flush(&mut buf, &mut out);
                    let parsed = parse_inlines(inner);
                    out.push(match wrap {
                        0 => Inline::Bold(parsed),
                        2 => Inline::Strike(parsed),
                        _ => Inline::Italic(parsed),
                    });
                    i += inner_start + end + marker.len();
                    matched = true;
                    break;
                }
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

/// 预览配色（由 app 的明/暗主题映射传入，避免与编辑区色板耦合）。
#[derive(Clone, Copy)]
pub struct MdColors {
    pub text: Color32,
    /// 粗体/标题强色（egui 无粗体字形，靠颜色拉开层级）。
    pub strong: Color32,
    pub weak: Color32,
    pub code_bg: Color32,
    pub link: Color32,
    pub divider: Color32,
    pub quote_bar: Color32,
}

#[derive(Clone, Copy, Default)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
}

/// 渲染块模型；`base_size` 为正文字号，标题按比例放大。
/// 链接点击回调收到 URL（调用方负责仅 http/https 打开）。
pub fn render(
    ui: &mut egui::Ui,
    blocks: &[Block],
    base_size: f32,
    colors: &MdColors,
    on_link: &mut dyn FnMut(&str),
) {
    for (idx, block) in blocks.iter().enumerate() {
        if idx > 0 {
            if let Block::Heading { level, .. } = block {
                ui.add_space(match level {
                    1 => 18.0,
                    2 => 14.0,
                    _ => 10.0,
                });
            }
        }
        ui.push_id(idx, |ui| {
            render_block(ui, block, base_size, colors, on_link);
        });
        ui.add_space(10.0); // 段间距
    }
}

fn render_block(
    ui: &mut egui::Ui,
    block: &Block,
    base: f32,
    colors: &MdColors,
    on_link: &mut dyn FnMut(&str),
) {
    match block {
        Block::Heading { level, inlines } => {
            // H1 28 / H2 22 / H3 18（base=15 时），层级拉开、无下划线。
            let size =
                [28.0, 22.0, 18.0, 16.0, 15.0, 15.0][(*level as usize - 1).min(5)] * base / 15.0;
            render_inlines(
                ui,
                inlines,
                size,
                colors,
                Style {
                    bold: true,
                    ..Default::default()
                },
                on_link,
            );
        }
        Block::Paragraph(inlines) => {
            render_inlines(ui, inlines, base, colors, Style::default(), on_link);
        }
        Block::Code(code) => {
            egui::Frame::none()
                .fill(colors.code_bg)
                .rounding(8.0)
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    egui::ScrollArea::horizontal()
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(code)
                                        .monospace()
                                        .size(13.5)
                                        .color(colors.text),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                });
        }
        Block::List(items) => {
            for item in items {
                ui.horizontal(|ui| {
                    ui.add_space(item.depth as f32 * 24.0);
                    let marker = match item.number {
                        Some(n) => format!("{n}."),
                        None => "•".to_owned(),
                    };
                    ui.label(RichText::new(marker).size(base).color(colors.weak));
                    ui.vertical(|ui| {
                        render_inlines(ui, &item.inlines, base, colors, Style::default(), on_link);
                    });
                });
                ui.add_space(4.0);
            }
        }
        Block::Quote(inner) => {
            let rect_before = ui.available_rect_before_wrap();
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    // 引用正文用次级灰、不默认加粗（真机截图整段发粗的修复）。
                    let quote_colors = MdColors {
                        text: colors.weak,
                        strong: colors.text,
                        ..*colors
                    };
                    for (idx, block) in inner.iter().enumerate() {
                        ui.push_id(idx, |ui| {
                            render_block(ui, block, base, &quote_colors, on_link);
                        });
                        ui.add_space(6.0);
                    }
                });
            });
            // 内容画完后补左侧竖线（高度以实际占用为准）。
            let bottom = ui.min_rect().bottom();
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(rect_before.left() + 2.0, rect_before.top()),
                    egui::pos2(rect_before.left() + 5.0, bottom),
                ),
                1.0,
                colors.quote_bar,
            );
        }
        Block::Rule => {
            let rect = ui.available_rect_before_wrap();
            let y = rect.top() + 4.0;
            ui.painter().line_segment(
                [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                egui::Stroke::new(1.0_f32, colors.divider),
            );
            ui.add_space(24.0);
        }
        Block::Table { header, rows } => {
            // 自绘表格：列宽按内容加权占满阅读区（egui Grid 会把长文本列
            // 压塌成竖排，真机截图实证）。单元格内边距 8/12，表头浅灰底，
            // 行间发丝线，文字横排正常换行。
            let total_w = ui.available_width();
            let widths = table_column_widths(header, rows, total_w);
            let all_rows: Vec<(&Vec<Vec<Inline>>, bool)> = std::iter::once((header, true))
                .chain(rows.iter().map(|r| (r, false)))
                .collect();
            for (row, is_header) in all_rows {
                let style = Style {
                    bold: is_header,
                    ..Default::default()
                };
                let galleys: Vec<_> = widths
                    .iter()
                    .enumerate()
                    .map(|(c, w)| {
                        let empty: Vec<Inline> = Vec::new();
                        let cell = row.get(c).unwrap_or(&empty);
                        let job = inline_job(cell, base, colors, style, (w - 24.0).max(24.0));
                        ui.fonts(|f| f.layout_job(job))
                    })
                    .collect();
                let row_h = galleys.iter().map(|g| g.size().y).fold(0.0_f32, f32::max) + 16.0;
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(total_w, row_h), egui::Sense::hover());
                let painter = ui.painter_at(rect);
                if is_header {
                    painter.rect_filled(rect, 0.0, colors.code_bg);
                }
                painter.line_segment(
                    [
                        egui::pos2(rect.left(), rect.bottom() - 0.5),
                        egui::pos2(rect.right(), rect.bottom() - 0.5),
                    ],
                    egui::Stroke::new(1.0_f32, colors.divider),
                );
                let mut x = rect.left();
                for (galley, w) in galleys.into_iter().zip(&widths) {
                    painter.galley(egui::pos2(x + 12.0, rect.top() + 8.0), galley, colors.text);
                    x += w;
                }
            }
        }
    }
}

fn contains_link(inlines: &[Inline]) -> bool {
    inlines.iter().any(|i| match i {
        Inline::Link { url, .. } => url.starts_with("http://") || url.starts_with("https://"),
        Inline::Bold(v) | Inline::Italic(v) | Inline::Strike(v) => contains_link(v),
        _ => false,
    })
}

/// 行内模型 -> LayoutJob：统一行高（正文 1.65 倍）、整段换行，
/// 避免多 Label 拼排造成的行距不均与段尾空隙。
fn inline_job(
    inlines: &[Inline],
    size: f32,
    colors: &MdColors,
    style: Style,
    max_width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = max_width;
    append_inlines(&mut job, inlines, size, colors, style);
    job
}

fn append_inlines(
    job: &mut egui::text::LayoutJob,
    inlines: &[Inline],
    size: f32,
    colors: &MdColors,
    style: Style,
) {
    use egui::text::TextFormat;
    let format = |style: Style, mono: bool, bg: Color32, color: Color32| TextFormat {
        font_id: if mono {
            egui::FontId::monospace((size * 0.875).max(12.0))
        } else {
            egui::FontId::proportional(size)
        },
        line_height: Some(size * 1.65),
        color,
        background: bg,
        italics: style.italic,
        strikethrough: if style.strike {
            egui::Stroke::new(1.0_f32, color)
        } else {
            egui::Stroke::NONE
        },
        ..Default::default()
    };
    for inline in inlines {
        match inline {
            Inline::Text(text) => {
                let color = if style.bold {
                    colors.strong
                } else {
                    colors.text
                };
                job.append(text, 0.0, format(style, false, Color32::TRANSPARENT, color));
            }
            Inline::Bold(inner) => append_inlines(
                job,
                inner,
                size,
                colors,
                Style {
                    bold: true,
                    ..style
                },
            ),
            Inline::Italic(inner) => append_inlines(
                job,
                inner,
                size,
                colors,
                Style {
                    italic: true,
                    ..style
                },
            ),
            Inline::Strike(inner) => append_inlines(
                job,
                inner,
                size,
                colors,
                Style {
                    strike: true,
                    ..style
                },
            ),
            Inline::Code(code) => {
                // 行内代码浅灰底（LayoutJob 背景色），等宽小一号。
                job.append(
                    &format!(" {code} "),
                    0.0,
                    format(style, true, colors.code_bg, colors.text),
                );
            }
            Inline::Link { text, .. } => {
                let mut link_style = style;
                link_style.italic = style.italic;
                let before = job.text.len();
                append_inlines(job, text, size, colors, link_style);
                for section in job
                    .sections
                    .iter_mut()
                    .skip_while(|s| s.byte_range.start < before)
                {
                    section.format.color = colors.link;
                }
            }
            Inline::Image { alt } => {
                let label = if alt.is_empty() {
                    "[图片]".to_owned()
                } else {
                    format!("[图片：{alt}]")
                };
                job.append(
                    &label,
                    0.0,
                    format(
                        Style {
                            italic: true,
                            ..style
                        },
                        false,
                        colors.code_bg,
                        colors.weak,
                    ),
                );
            }
        }
    }
}

fn render_inlines(
    ui: &mut egui::Ui,
    inlines: &[Inline],
    size: f32,
    colors: &MdColors,
    style: Style,
    on_link: &mut dyn FnMut(&str),
) {
    if contains_link(inlines) {
        // 含可点击链接时走 Label 流（链接可点优先于行高统一）。
        ui.horizontal_wrapped(|ui| {
            render_inlines_flow(ui, inlines, size, colors, style, on_link);
        });
        return;
    }
    let job = inline_job(inlines, size, colors, style, ui.available_width());
    ui.add(egui::Label::new(job).wrap());
}

fn render_inlines_flow(
    ui: &mut egui::Ui,
    inlines: &[Inline],
    size: f32,
    colors: &MdColors,
    style: Style,
    on_link: &mut dyn FnMut(&str),
) {
    for inline in inlines {
        match inline {
            Inline::Text(text) => {
                let mut rt = RichText::new(text).size(size).color(if style.bold {
                    colors.strong
                } else {
                    colors.text
                });
                if style.italic {
                    rt = rt.italics();
                }
                if style.strike {
                    rt = rt.strikethrough();
                }
                ui.add(egui::Label::new(rt).wrap());
            }
            Inline::Bold(inner) => render_inlines_flow(
                ui,
                inner,
                size,
                colors,
                Style {
                    bold: true,
                    ..style
                },
                on_link,
            ),
            Inline::Italic(inner) => render_inlines_flow(
                ui,
                inner,
                size,
                colors,
                Style {
                    italic: true,
                    ..style
                },
                on_link,
            ),
            Inline::Strike(inner) => render_inlines_flow(
                ui,
                inner,
                size,
                colors,
                Style {
                    strike: true,
                    ..style
                },
                on_link,
            ),
            Inline::Code(code) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(code)
                            .monospace()
                            .size((size * 0.875).max(12.0))
                            .color(colors.text)
                            .background_color(colors.code_bg),
                    )
                    .wrap(),
                );
            }
            Inline::Link { text, url } => {
                if url.starts_with("http://") || url.starts_with("https://") {
                    let label: String = text
                        .iter()
                        .map(|t| match t {
                            Inline::Text(s) | Inline::Code(s) => s.clone(),
                            _ => String::new(),
                        })
                        .collect();
                    let resp = ui.link(
                        RichText::new(if label.is_empty() { url.clone() } else { label })
                            .size(size)
                            .color(colors.link),
                    );
                    if resp.clicked() {
                        on_link(url);
                    }
                } else {
                    render_inlines_flow(ui, text, size, colors, style, on_link);
                }
            }
            Inline::Image { alt } => {
                let label = if alt.is_empty() {
                    "[图片]".to_owned()
                } else {
                    format!("[图片：{alt}]")
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(label)
                            .size(size)
                            .color(colors.weak)
                            .italics()
                            .background_color(colors.code_bg),
                    )
                    .wrap(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(inlines: &[Inline]) -> String {
        let mut out = String::new();
        for inline in inlines {
            match inline {
                Inline::Text(t) | Inline::Code(t) => out.push_str(t),
                Inline::Bold(v) | Inline::Italic(v) | Inline::Strike(v) => {
                    out.push_str(&text_of(v))
                }
                Inline::Link { text, .. } => out.push_str(&text_of(text)),
                Inline::Image { alt } => out.push_str(alt),
            }
        }
        out
    }

    #[test]
    fn headings_levels_and_text() {
        let blocks = parse("# 一级\n\n### 三级标题\n\n正文段落\n");
        assert_eq!(blocks.len(), 3);
        match &blocks[0] {
            Block::Heading { level, inlines } => {
                assert_eq!(*level, 1);
                assert_eq!(text_of(inlines), "一级");
            }
            other => panic!("应为 H1，实际 {other:?}"),
        }
        match &blocks[1] {
            Block::Heading { level, .. } => assert_eq!(*level, 3),
            other => panic!("应为 H3，实际 {other:?}"),
        }
        assert!(matches!(blocks[2], Block::Paragraph(_)));
        // # 后无空格不是标题；7 个 # 也不是。
        assert!(matches!(parse("#无空格\n")[0], Block::Paragraph(_)));
        assert!(matches!(parse("####### 七\n")[0], Block::Paragraph(_)));
    }

    #[test]
    fn inline_styles_code_link_image() {
        let inlines = parse_inlines(
            "普通 **加粗** *斜体* ~~删除~~ `code` [链接](https://example.com) ![图注](a.png) 尾",
        );
        assert!(inlines.contains(&Inline::Bold(vec![Inline::Text("加粗".into())])));
        assert!(inlines.contains(&Inline::Italic(vec![Inline::Text("斜体".into())])));
        assert!(inlines.contains(&Inline::Strike(vec![Inline::Text("删除".into())])));
        assert!(inlines.contains(&Inline::Code("code".into())));
        assert!(inlines.contains(&Inline::Link {
            text: vec![Inline::Text("链接".into())],
            url: "https://example.com".into(),
        }));
        assert!(inlines.contains(&Inline::Image {
            alt: "图注".into()
        }));
        assert_eq!(text_of(&inlines), "普通 加粗 斜体 删除 code 链接 图注 尾");
        // 未闭合标记按普通文本，不吞字。
        assert_eq!(text_of(&parse_inlines("a **未闭合")), "a **未闭合");
        // 代码内标记不解析。
        assert_eq!(
            parse_inlines("`**不是加粗**`"),
            vec![Inline::Code("**不是加粗**".into())]
        );
    }

    #[test]
    fn lists_nested_and_ordered() {
        let blocks = parse("- 甲\n- 乙\n  - 乙一\n    - 深层\n\n1. 第一\n2. 第二\n");
        assert_eq!(blocks.len(), 2);
        match &blocks[0] {
            Block::List(items) => {
                assert_eq!(items.len(), 4);
                assert_eq!(items[0].depth, 0);
                assert_eq!(items[2].depth, 1);
                assert_eq!(items[3].depth, 2);
                assert!(items.iter().all(|i| i.number.is_none()));
                assert_eq!(text_of(&items[2].inlines), "乙一");
            }
            other => panic!("应为列表，实际 {other:?}"),
        }
        match &blocks[1] {
            Block::List(items) => {
                assert_eq!(items[0].number, Some(1));
                assert_eq!(items[1].number, Some(2));
            }
            other => panic!("应为有序列表，实际 {other:?}"),
        }
    }

    #[test]
    fn code_block_preserves_lines_and_markers() {
        let blocks = parse("```rust\nfn main() {\n    // **不是加粗**\n}\n```\n\n后文\n");
        match &blocks[0] {
            Block::Code(code) => {
                assert_eq!(code, "fn main() {\n    // **不是加粗**\n}");
            }
            other => panic!("应为代码块，实际 {other:?}"),
        }
        assert!(matches!(blocks[1], Block::Paragraph(_)));
        // 未闭合围栏：剩余内容都算代码，不丢。
        match &parse("```\nabc")[0] {
            Block::Code(code) => assert_eq!(code, "abc"),
            other => panic!("应为代码块，实际 {other:?}"),
        }
    }

    #[test]
    fn quote_rule_and_table() {
        let blocks = parse(
            "> 引用一行\n> 第二行\n\n---\n\n| 名称 | 值 |\n| --- | ---: |\n| 甲 | **1** |\n| 乙 | 2 |\n",
        );
        match &blocks[0] {
            Block::Quote(inner) => {
                assert_eq!(inner.len(), 1);
                match &inner[0] {
                    Block::Paragraph(inlines) => {
                        assert!(text_of(inlines).contains("引用一行"))
                    }
                    other => panic!("引用内应为段落，实际 {other:?}"),
                }
            }
            other => panic!("应为引用，实际 {other:?}"),
        }
        assert!(matches!(blocks[1], Block::Rule));
        match &blocks[2] {
            Block::Table { header, rows } => {
                assert_eq!(header.len(), 2);
                assert_eq!(text_of(&header[0]), "名称");
                assert_eq!(rows.len(), 2);
                assert_eq!(text_of(&rows[0][0]), "甲");
                assert!(rows[0][1].contains(&Inline::Bold(vec![Inline::Text("1".into())])));
            }
            other => panic!("应为表格，实际 {other:?}"),
        }
    }

    #[test]
    fn single_tilde_range_never_strikes() {
        // 真机截图回归：Q-19~23、12-07~12-10 这类范围符号不能触发删除线，
        // 引用块也不能整段变粗体。
        let blocks = parse(
            "> 状态：**第八轮对齐完成**，第一轮（12-07，问题 Q-19~23）；第二轮（12-10）推翻/放宽，新增对象（Q-24~29）；范围 12-07~12-10。\n",
        );
        match &blocks[0] {
            Block::Quote(inner) => match &inner[0] {
                Block::Paragraph(inlines) => {
                    fn has_strike(inlines: &[Inline]) -> bool {
                        inlines.iter().any(|i| match i {
                            Inline::Strike(_) => true,
                            Inline::Bold(v) | Inline::Italic(v) => has_strike(v),
                            Inline::Link { text, .. } => has_strike(text),
                            _ => false,
                        })
                    }
                    assert!(!has_strike(inlines), "单 ~ 范围不应产生删除线：{inlines:?}");
                    assert!(text_of(inlines).contains("Q-19~23"));
                    assert!(text_of(inlines).contains("Q-24~29"));
                    // 只有显式 **...** 是粗体，其余正文不是。
                    let bolds: Vec<String> = inlines
                        .iter()
                        .filter_map(|i| match i {
                            Inline::Bold(v) => Some(text_of(v)),
                            _ => None,
                        })
                        .collect();
                    assert_eq!(bolds, vec!["第八轮对齐完成".to_owned()]);
                }
                other => panic!("引用内应为段落，实际 {other:?}"),
            },
            other => panic!("应为引用，实际 {other:?}"),
        }
        // 双波浪仍是删除线；单波浪配对出现也只是普通文本。
        assert!(parse_inlines("~~删~~").contains(&Inline::Strike(vec![Inline::Text("删".into())])));
        assert_eq!(text_of(&parse_inlines("a~b~c")), "a~b~c");
        assert!(!parse_inlines("a~b~c")
            .iter()
            .any(|i| matches!(i, Inline::Strike(_))));
    }

    #[test]
    fn table_column_widths_weighted_by_content() {
        // 真机截图同类结构：3 列、后两列长文本，列宽不能塌陷成竖排。
        let blocks = parse(
            "| 维度 | 物料采购 | 工序外发 |\n| --- | --- | --- |\n| 我买的是什么 | 有编码有规格的物料（镜片、铰链、脚套） | 一道加工工序（车片、镀膜、电镀、抛光） |\n| 对方收什么钱 | 物料单价 × 数量 | 加工费（按片 / 按道 / 按工） |\n| 货怎么流转 | 供应商 → 我仓库，纯收 | 我先发料给对方 → 加工 → 完工收回（料还是我那批料） |\n",
        );
        let (header, rows) = match &blocks[0] {
            Block::Table { header, rows } => (header, rows),
            other => panic!("应为表格，实际 {other:?}"),
        };
        let widths = table_column_widths(header, rows, 1100.0);
        assert_eq!(widths.len(), 3);
        assert!((widths.iter().sum::<f32>() - 1100.0).abs() < 1.0);
        // 每列至少能横排十个汉字左右，长文本列明显宽于维度列。
        assert!(widths.iter().all(|w| *w >= 120.0), "列宽塌陷：{widths:?}");
        assert!(widths[1] > widths[0] * 1.5, "长文本列应更宽：{widths:?}");
        assert!(widths[2] > widths[0] * 1.5, "长文本列应更宽：{widths:?}");
        // 窄窗口也占满可用宽且不塌陷到个位数。
        let narrow = table_column_widths(header, rows, 600.0);
        assert!((narrow.iter().sum::<f32>() - 600.0).abs() < 1.0);
        assert!(narrow.iter().all(|w| *w >= 80.0), "窄宽列塌陷：{narrow:?}");
    }

    #[test]
    fn reading_width_adaptive() {
        assert_eq!(reading_width(1920.0), 1100.0);
        assert_eq!(reading_width(1196.0), 1100.0);
        assert_eq!(reading_width(1000.0), 904.0);
        assert_eq!(reading_width(400.0), 304.0);
    }

    #[test]
    fn preview_guards() {
        assert!(is_markdown_path(Path::new("a.md")));
        assert!(is_markdown_path(Path::new("A.MARKDOWN")));
        assert!(!is_markdown_path(Path::new("a.txt")));
        assert!(!is_markdown_path(Path::new("md")));
        assert!(preview_allowed(MAX_PREVIEW_BYTES, MAX_PREVIEW_LINES));
        assert!(!preview_allowed(MAX_PREVIEW_BYTES + 1, 10));
        assert!(!preview_allowed(10, MAX_PREVIEW_LINES + 1));
    }
}
