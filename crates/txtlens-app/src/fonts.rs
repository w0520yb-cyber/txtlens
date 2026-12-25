//! 系统字体加载：Apple 审美方向的字体换代（docs/DESIGN.md §1.1）。
//!
//! - UI（菜单/状态栏/弹窗，比例字体）：Segoe UI Variable → Segoe UI
//!   （Windows 上气质最接近 SF）+ 微软雅黑 UI 中文回退。
//! - 编辑器正文（等宽）：Cascadia Mono → Consolas（笔画更轻，灰度
//!   抗锯齿下不发粗）+ 微软雅黑 UI 中文回退。
//! - macOS：系统字体近似（SF 不可分发，用 Helvetica Neue/PingFang，
//!   等宽 SF Mono 位置的 Menlo）。
//!
//! egui 内置字体不含中文，必须注入系统字体，否则中文显示为方框。
//! 找不到时降级为内置字体；字体说明只进「关于」对话框，不再占状态栏。

use std::path::Path;

use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};

/// UI 西文字体候选（比例）。
const UI_CANDIDATES: &[&str] = &[
    // Windows：Segoe UI Variable（Win11）→ Segoe UI
    r"C:\Windows\Fonts\SegoeUIVar.ttf",
    r"C:\Windows\Fonts\segoeui.ttf",
    // macOS
    "/System/Library/Fonts/HelveticaNeue.ttc",
    "/System/Library/Fonts/SFNS.ttf",
    // Linux
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
];

/// 编辑器等宽字体候选。
const MONO_CANDIDATES: &[&str] = &[
    // Windows：Cascadia Mono（Win11 自带；Win10 通常没有，会回退 Consolas）
    // → Cascadia Code → Consolas。实际命中字体在「关于」里显示。
    r"C:\Windows\Fonts\CascadiaMono.ttf",
    r"C:\Windows\Fonts\CascadiaCode.ttf",
    r"C:\Windows\Fonts\consola.ttf",
    r"C:\Windows\Fonts\cour.ttf",
    // macOS
    "/System/Library/Fonts/Menlo.ttc",
    "/System/Library/Fonts/Monaco.ttf",
    // Linux
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
];

/// 中文字体候选（微软雅黑 UI 在 msyh.ttc 集合内，egui 取首个字面；
/// 雅黑 UI/雅黑同源，笔画轻重接近，优先集合文件）。
const CJK_CANDIDATES: &[&str] = &[
    // Windows
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\msyh.ttf",
    r"C:\Windows\Fonts\deng.ttf",
    r"C:\Windows\Fonts\simsun.ttc",
    r"C:\Windows\Fonts\simhei.ttf",
    // macOS
    "/System/Library/Fonts/PingFang.ttc",
    "/Library/Fonts/Arial Unicode.ttf",
    // Linux
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
];

fn load_first(candidates: &'static [&'static str]) -> Option<(&'static str, Vec<u8>)> {
    candidates.iter().find_map(|p| {
        let path = Path::new(p);
        if path.is_file() {
            std::fs::read(path).ok().map(|bytes| (*p, bytes))
        } else {
            None
        }
    })
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

/// 加载 UI + 等宽 + CJK 字体并注册：
/// - Proportional 家族：[UI 西文, CJK, 内置…]（菜单/状态栏/预览阅读）
/// - Monospace 家族：[系统等宽, CJK, 内置…]（编辑器正文）
///
/// 返回字体说明（实际字体名，供「关于」对话框展示）。
pub fn install_fonts(ctx: &Context) -> String {
    let ui_font = load_first(UI_CANDIDATES);
    let mono = load_first(MONO_CANDIDATES);
    let cjk = load_first(CJK_CANDIDATES);
    if ui_font.is_none() && mono.is_none() && cjk.is_none() {
        return "未找到系统字体，中文可能显示为方框".to_owned();
    }

    let mut fonts = FontDefinitions::default();
    let mut status_parts: Vec<String> = Vec::new();
    // 0.1.8 内存：字体字节 move 进 FontData，不 clone（雅黑 TTC 约
    // 19MB，clone 会让峰值翻倍且分配器可能长期保留）。
    let has_ui = ui_font.is_some();
    let has_mono = mono.is_some();
    if let Some((path, bytes)) = ui_font {
        fonts
            .font_data
            .insert("ui".to_owned(), FontData::from_owned(bytes));
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "ui".to_owned());
        }
        status_parts.push(file_name(path));
    }
    if let Some((path, bytes)) = mono {
        fonts
            .font_data
            .insert("mono".to_owned(), FontData::from_owned(bytes));
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            family.insert(0, "mono".to_owned());
        }
        status_parts.push(file_name(path));
    }
    let has_cjk = cjk.is_some();
    if let Some((path, bytes)) = cjk {
        fonts
            .font_data
            .insert("cjk".to_owned(), FontData::from_owned(bytes));
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            // 排在 UI 西文之后：ASCII 用 Segoe，中文回退雅黑。
            let pos = usize::from(has_ui);
            family.insert(pos.min(family.len()), "cjk".to_owned());
        }
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            let pos = usize::from(has_mono);
            family.insert(pos.min(family.len()), "cjk".to_owned());
        }
        status_parts.push(file_name(path));
    }
    ctx.set_fonts(fonts);

    if !has_cjk {
        format!(
            "字体 {}（无 CJK，中文可能为方框）",
            status_parts.join(" + ")
        )
    } else {
        format!("字体 {}", status_parts.join(" + "))
    }
}
