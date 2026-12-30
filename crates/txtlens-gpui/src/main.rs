#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! TxtLens GPUI app — migration phase 2 (feature parity with egui app).
//!
//! Self-drawn virtual scrolling with an f64 scroll offset (avoids the
//! uniform_list f32 precision issue past ~16.7M px), real files via
//! txtlens-core, caret/selection/editing, Chinese IME via
//! EntityInputHandler, Ctrl+S save, basic Ctrl+F find popup.
//! Fonts are system fonts only (DirectWrite/CoreText), nothing bundled.

use std::cell::Cell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    actions, canvas, deferred, div, fill, img, point, prelude::*, px, rgb, size, App, Bounds,
    ClipboardItem, Context, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, ExternalPaths, FocusHandle, Focusable, GlobalElementId, Image,
    ImageFormat, KeyBinding, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ScrollDelta, ScrollEvent, ScrollHandle, SharedString,
    Style, TextRun, TitlebarOptions, UTF16Selection, Window, WindowAppearance, WindowBounds,
    WindowOptions,
};

#[allow(dead_code)]
mod highlight;
#[allow(dead_code)]
mod keybind;
#[allow(dead_code, clippy::enum_variant_names)]
mod markdown;
#[allow(dead_code)]
mod prefs;
#[allow(dead_code)]
mod update;

#[cfg(target_os = "macos")]
use gpui::PathPromptOptions;
use gpui_platform::application;
use keybind::Action as KbAction;
use txtlens_core::{Document, SaveEncoding, SearchHit};

/// Menu open/close state machine: clicking the open menu closes it,
/// clicking another menu switches to it.
fn toggle_menu(current: Option<usize>, clicked: usize) -> Option<usize> {
    if current == Some(clicked) {
        None
    } else {
        Some(clicked)
    }
}

/// Clicking anywhere outside the open menu closes it. Wired via
/// `on_mouse_down_out` on the open menu's wrapper (title + dropdown):
/// GPUI fires it in the capture phase and, without `stop_propagation`,
/// the same click still reaches its target — editor clicks place the
/// caret, another menu title then toggles open (switch), and the open
/// menu's own title is inside the wrapper so it only toggles closed.
fn close_menu_on_outside_click(_current: Option<usize>) -> Option<usize> {
    None
}

/// Stable id for any element using `.hover(...)`.
///
/// GPUI persists hover state in element state keyed by element id, and its
/// mouse-move handler only calls `cx.notify` when that state exists. A
/// plain `div()` without `.id(...)` therefore never triggers a redraw on
/// hover: the highlight only appears at the next unrelated redraw (e.g.
/// the 530ms cursor-blink tick), which feels like the background lagging
/// behind the mouse. Every hoverable element must carry a stable, unique
/// id via this helper (kind distinguishes element groups, index the slot).
fn hover_element_id(kind: &'static str, index: usize) -> ElementId {
    ElementId::named_usize(kind, index)
}

/// Platform UI font. macOS: `.SystemUIFont` resolves to SF Pro (CoreText
/// falls back to PingFang SC for CJK); Windows: Segoe UI (DirectWrite
/// falls back to Microsoft YaHei); Linux: DejaVu Sans.
fn ui_font() -> &'static str {
    if cfg!(target_os = "macos") {
        ".SystemUIFont"
    } else if cfg!(target_os = "windows") {
        "Segoe UI"
    } else {
        "DejaVu Sans"
    }
}

/// Platform monospace font (editor/gutter). macOS: SF Mono (Menlo/PingFang
/// SC via CoreText fallback); Windows: Cascadia Mono; Linux: DejaVu Sans Mono.
fn mono_font() -> &'static str {
    if cfg!(target_os = "macos") {
        "SF Mono"
    } else if cfg!(target_os = "windows") {
        "Cascadia Mono"
    } else {
        "DejaVu Sans Mono"
    }
}

/// Primary modifier name for shortcut hints: Cmd on macOS, Ctrl elsewhere.
fn mod_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    }
}

/// Shortcut hint like `Ctrl+X` / `Cmd+X` for the current platform.
fn shortcut_hint(keys: &str) -> String {
    format!("{}+{keys}", mod_key())
}

/// What a single Esc press should do, highest priority first.
/// Esc is a GPUI KeyBinding (action), and GPUI dispatches bound actions
/// before `on_key_down` listeners, stopping propagation — so the action
/// handler must own every layer; `handle_key_down` never sees Esc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EscapeOutcome {
    CancelRecording,
    CloseKeybindDialog,
    CloseModal,
    CloseMenu,
    ExitPreview,
    CloseFind,
    None,
}

fn escape_outcome(
    recording: bool,
    keybind_open: bool,
    modal_open: bool,
    menu_open: bool,
    md_preview: bool,
    find_open: bool,
) -> EscapeOutcome {
    if recording {
        EscapeOutcome::CancelRecording
    } else if keybind_open {
        EscapeOutcome::CloseKeybindDialog
    } else if modal_open {
        EscapeOutcome::CloseModal
    } else if menu_open {
        EscapeOutcome::CloseMenu
    } else if md_preview {
        EscapeOutcome::ExitPreview
    } else if find_open {
        EscapeOutcome::CloseFind
    } else {
        EscapeOutcome::None
    }
}

/// Markdown view mode per tab (IDEA-style 编辑/分屏/预览 switch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum MdMode {
    #[default]
    Edit,
    Split,
    Preview,
}

impl MdMode {
    fn shows_editor(self) -> bool {
        matches!(self, MdMode::Edit | MdMode::Split)
    }
    fn shows_preview(self) -> bool {
        matches!(self, MdMode::Split | MdMode::Preview)
    }
    /// Ctrl+Shift+V cycles 编辑 → 分屏 → 预览 → 编辑.
    fn cycle(self) -> Self {
        match self {
            MdMode::Edit => MdMode::Split,
            MdMode::Split => MdMode::Preview,
            MdMode::Preview => MdMode::Edit,
        }
    }
    fn label(self) -> &'static str {
        match self {
            MdMode::Edit => "编辑",
            MdMode::Split => "分屏",
            MdMode::Preview => "预览",
        }
    }
    /// .md files open in preview (existing behavior), others in edit.
    fn from_is_markdown(is_md: bool) -> Self {
        if is_md {
            MdMode::Preview
        } else {
            MdMode::Edit
        }
    }
    /// Mode buttons show only for Markdown files.
    fn buttons_visible(path: Option<&std::path::Path>) -> bool {
        path.is_some_and(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
        })
    }
    /// Large-file guard (egui parity): preview/split only for
    /// <=5MB / <=200k lines; otherwise fall back to Edit.
    /// Returns (effective mode, was_blocked).
    fn resolve(requested: MdMode, byte_len: usize, line_count: usize) -> (MdMode, bool) {
        if requested.shows_preview() && (byte_len > 5_000_000 || line_count > 200_000) {
            (MdMode::Edit, true)
        } else {
            (requested, false)
        }
    }
}

/// GPUI's default line height factor (`phi`) when none is set.
const MD_DEFAULT_LINE_HEIGHT: f64 = 1.618;

/// Estimated rendered text width: CJK/fullwidth glyphs take a full em,
/// proportional Latin averages about half an em.
fn md_text_width(text: &str, font_size: f64) -> f64 {
    text.chars()
        .map(|c| {
            let wide = matches!(c,
                '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{9fff}'
                | '\u{a000}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}'
                | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe6f}'
                | '\u{ff00}'..='\u{ff60}' | '\u{20000}'..='\u{3fffd}');
            if wide {
                font_size
            } else if c == ' ' {
                font_size * 0.28
            } else if c.is_ascii() {
                font_size * 0.5
            } else {
                font_size * 0.6
            }
        })
        .sum()
}

fn md_wrapped_lines(text_width: f64, avail_width: f64) -> f64 {
    (text_width / avail_width.max(40.0)).ceil().max(1.0)
}

fn md_inline_lines(inlines: &[markdown::Inline], font_size: f64, avail_width: f64) -> f64 {
    let width: f64 = inlines
        .iter()
        .map(|i| match i {
            markdown::Inline::Text(t)
            | markdown::Inline::Bold(t)
            | markdown::Inline::Italic(t)
            | markdown::Inline::Strike(t) => md_text_width(t, font_size),
            // Inline code adds px(4) padding on both sides.
            markdown::Inline::Code(t) => md_text_width(t, font_size) + 8.0,
            markdown::Inline::Link { text, .. } => md_text_width(text, font_size),
        })
        .sum();
    md_wrapped_lines(width, avail_width)
}

/// Estimated rendered Markdown preview height (px), mirroring the
/// constants in `render_markdown` (paddings, margins, font sizes,
/// line heights) and counting wrapped lines for the given column
/// width. Used as the scroll limit in both Preview and Split modes
/// and for proportional split scroll sync.
fn md_content_height(blocks: &[markdown::Block], width: f64) -> f64 {
    // Container py(24) top + bottom.
    let mut h = 48.0;
    for b in blocks {
        h += match b {
            markdown::Block::Heading { level, text } => {
                let size = match level {
                    1 => 28.0,
                    2 => 22.0,
                    3 => 18.0,
                    _ => 16.0,
                };
                // pt(18) + pb(6), default line height, bold text.
                24.0 + md_wrapped_lines(md_text_width(text, size) * 1.04, width)
                    * size
                    * MD_DEFAULT_LINE_HEIGHT
            }
            // py(5)*2 + 15px text at 1.65 line height.
            markdown::Block::Paragraph(inlines) => {
                10.0 + md_inline_lines(inlines, 15.0, width) * 15.0 * 1.65
            }
            markdown::Block::CodeBlock(code) => {
                // my(8)*2 + p(16)*2, 13.5px mono at 1.5 line height;
                // long lines wrap inside the padded box.
                let lines: f64 = code
                    .lines()
                    .map(|l| md_wrapped_lines(md_text_width(l, 13.5) * 1.2, width - 32.0))
                    .sum::<f64>()
                    .max(1.0);
                48.0 + lines * 13.5 * 1.5
            }
            // my(8)*2 + pl(14)/border, same text metrics as paragraph.
            markdown::Block::Quote(inlines) => {
                16.0 + md_inline_lines(inlines, 15.0, width - 16.0) * 15.0 * 1.65
            }
            markdown::Block::List { items } => items
                .iter()
                .map(|(depth, _, inlines)| {
                    // py(2)*2, indent pl(24*(depth+1)) plus marker.
                    let avail = width - 24.0 * (*depth as f64 + 1.0) - 18.0;
                    4.0 + md_inline_lines(inlines, 15.0, avail) * 15.0 * 1.65
                })
                .sum(),
            markdown::Block::Table { headers, rows } => {
                // my(10)*2 + border; cells px(12)/py(8), 14px text at
                // default line height; row height follows tallest cell.
                let cols = headers.len().max(1) as f64;
                let cell_avail = width / cols - 24.0;
                let row_h = |cells: &[String]| {
                    let lines = cells
                        .iter()
                        .map(|c| md_wrapped_lines(md_text_width(c, 14.0), cell_avail))
                        .fold(1.0f64, f64::max);
                    16.0 + lines * 14.0 * MD_DEFAULT_LINE_HEIGHT
                };
                22.0 + row_h(headers) + rows.iter().map(|r| row_h(r)).sum::<f64>()
            }
            // my(16)*2 + 1px rule.
            markdown::Block::Rule => 33.0,
        };
    }
    h
}

/// Scroll limit for the Markdown preview: content bottom aligned with
/// the viewport bottom; zero when the content fits on one screen.
fn md_max_scroll(blocks: &[markdown::Block], width: f64, viewport_h: f64) -> f64 {
    (md_content_height(blocks, width) - viewport_h).max(0.0)
}

/// Proportional split-scroll mapping: where the other pane should sit
/// given this pane's scroll offset. Pure and one-directional — callers
/// assign the result directly without emitting a scroll event, so sync
/// can never echo back and oscillate.
fn proportional_scroll(source: f64, source_max: f64, target_max: f64) -> f64 {
    if source_max <= 0.0 || target_max <= 0.0 {
        return 0.0;
    }
    (source / source_max).clamp(0.0, 1.0) * target_max
}

actions!(
    txtlens,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        PageUp,
        PageDown,
        LineHome,
        LineEnd,
        DocHome,
        DocEnd,
        Enter,
        Save,
        Open,
        Find,
        FindNext,
        FindPrev,
        Escape,
        Undo,
        Redo,
        SelectAll,
        Quit,
        Copy,
        Cut,
        Paste,
        NewTab,
        CloseTab,
        NextTab,
        PrevTab,
        Replace,
        ToggleMarkdown,
        ToggleTail,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectHome,
        SelectEnd,
        SelectPageUp,
        SelectPageDown
    ]
);

const DEFAULT_FONT_SIZE: f32 = 14.5;
const MAX_FIND_HITS: usize = 100_000;
/// Shaped/segment cache is per-frame visible rows only; find hits capped
/// above; markdown blocks capped by source size guard. No unbounded caches.
const TEXT_LEFT_PAD: f32 = 12.0;

type Pos = (usize, usize); // (line, char_col), 0-based

/// Editor top edge in window coordinates: menu bar (30) + tab bar (32).
const EDITOR_TOP: f32 = 62.0;
/// Scrollbar hit area width from the right edge (thumb is 8px at right:2).
const SCROLLBAR_HIT_W: f32 = 14.0;

/// Drag state machine: the mode is decided once at mouse-down and only
/// ends at mouse-up, so scrollbar dragging and text selection can never
/// be active at the same time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DragMode {
    None,
    Scrollbar,
    Select,
}

/// Pure transition: a press starts a mode only from None; release ends it.
fn next_drag_mode(
    cur: DragMode,
    pressed_in_scrollbar: bool,
    pressed_in_text: bool,
    released: bool,
) -> DragMode {
    if released {
        return DragMode::None;
    }
    match cur {
        DragMode::None if pressed_in_scrollbar => DragMode::Scrollbar,
        DragMode::None if pressed_in_text => DragMode::Select,
        other => other,
    }
}

/// Apple-style palette (docs/DESIGN.md), light + dark.
#[derive(Clone, Copy)]
struct Palette {
    bg: u32,
    chrome: u32,
    border: u32,
    text: u32,
    secondary: u32,
    tertiary: u32,
    accent: u32,
    selection: u32,
    current_line: u32,
    input_bg: u32,
    tab_active: u32,
    card: u32,
    hit: u32,
    hit_current: u32,
    code_bg: u32,
    error: u32,
}
fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: 0x1E1E1E,
            chrome: 0x2C2C2E,
            border: 0x3A3A3C,
            text: 0xE8E8ED,
            secondary: 0x98989F,
            tertiary: 0x636366,
            accent: 0x0A84FF,
            selection: 0x264F78,
            current_line: 0x2A2A2C,
            input_bg: 0x3A3A3C,
            tab_active: 0x3A3A3C,
            card: 0x2C2C2E,
            hit: 0x5C4D00,
            hit_current: 0xB58900,
            code_bg: 0x2C2C2E,
            error: 0xFF453A,
        }
    } else {
        Palette {
            bg: 0xFFFFFF,
            chrome: 0xF6F6F6,
            border: 0xE5E5E5,
            text: 0x2C2C2E,
            secondary: 0x6E6E73,
            tertiary: 0xAEAEB2,
            accent: 0x007AFF,
            selection: 0xB4D7FF,
            current_line: 0xF5F5F7,
            input_bg: 0xF0F0F2,
            tab_active: 0xFFFFFF,
            card: 0xFFFFFF,
            hit: 0xFFF3B0,
            hit_current: 0xFFD60A,
            code_bg: 0xF5F5F7,
            error: 0xFF3B30,
        }
    }
}

/// Inactive tab snapshot; the active tab lives in Editor fields (swap model).
struct TabState {
    doc: Option<Document>,
    path: Option<PathBuf>,
    untitled: Option<usize>,
    scroll_y: f64,
    scroll_x: f32,
    anchor: Pos,
    head: Pos,
    goal_col: usize,
    find_query: String,
    find_hits: Vec<SearchHit>,
    find_current: usize,
    md_mode: MdMode,
    tail: bool,
    tail_paused: bool,
    tail_stamp: Option<(u64, Option<std::time::SystemTime>)>,
}
impl TabState {
    fn empty() -> Self {
        Self {
            doc: None,
            path: None,
            untitled: None,
            scroll_y: 0.0,
            scroll_x: 0.0,
            anchor: (0, 0),
            head: (0, 0),
            goal_col: 0,
            find_query: String::new(),
            find_hits: Vec::new(),
            find_current: 0,
            md_mode: MdMode::Edit,
            tail: false,
            tail_paused: false,
            tail_stamp: None,
        }
    }
    fn label(&self) -> String {
        if let Some(p) = &self.path {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "未命名".into())
        } else if let Some(n) = self.untitled {
            if n <= 1 {
                "未命名".into()
            } else {
                format!("未命名 {n}")
            }
        } else {
            "未打开文件".into()
        }
    }
    fn dirty(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.is_dirty())
    }
}

enum UpdateUi {
    Idle,
    Checking,
    Available(update::Manifest),
    Latest,
    Downloading { downloaded: u64, total: Option<u64> },
    Downloaded(PathBuf),
    Failed(String),
}

struct Editor {
    focus_handle: FocusHandle,
    doc: Option<Document>,
    path: Option<PathBuf>,
    status_msg: String,
    /// Vertical scroll offset in pixels, f64 so million-line files keep
    /// sub-line precision at the bottom (uniform_list f32 issue).
    scroll_y: f64,
    viewport_h: f32,
    viewport_w: f32,
    anchor: Pos,
    head: Pos,
    goal_col: usize,
    drag_mode: DragMode,
    /// Offset from thumb top to the grab point while scrollbar-dragging.
    scrollbar_grab: f32,
    /// IME composition text, not yet committed to the document.
    marked: Option<String>,
    caret_visible: bool,
    char_w: f32,
    find_open: bool,
    find_query: String,
    find_hits: Vec<SearchHit>,
    find_current: usize,
    caret_bounds: Rc<Cell<Bounds<Pixels>>>,
    dialog_open: bool,
    // Phase 2 state.
    tabs: Vec<TabState>,
    active: usize,
    untitled: Option<usize>,
    untitled_counter: usize,
    settings: prefs::Settings,
    dark: bool,
    recent: Vec<prefs::RecentEntry>,
    menu_open: Option<usize>,
    confirm_close: Option<usize>,
    /// Quit requested while dirty tabs remain; quit once they are resolved.
    quit_pending: bool,
    replace_open: bool,
    replace_query: String,
    find_focus_replace: bool,
    md_mode: MdMode,
    md_blocks: Vec<markdown::Block>,
    md_scroll: f64,
    /// Measured Markdown pane size (canvas), for the preview column
    /// width and scroll limit; separate from the editor viewport so
    /// split mode and window resizes in Preview stay accurate.
    md_viewport_w: f32,
    md_viewport_h: f32,
    tail: bool,
    tail_paused: bool,
    tail_stamp: Option<(u64, Option<std::time::SystemTime>)>,
    scroll_x: f32,
    update_ui: UpdateUi,
    /// Last known update manifest, kept across Downloading/Failed so
    /// the failure dialog can offer retry / browser download / copy URL.
    update_manifest: Option<update::Manifest>,
    update_open: bool,
    about_open: bool,
    keybind_open: bool,
    keybind_search: String,
    recording: Option<KbAction>,
    keybind_msg: String,
    keybind_scroll: ScrollHandle,
    update_scroll: ScrollHandle,
}

/// Append a line to the crash/diagnostic log in the temp directory.
fn log_line(msg: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join("txtlens-gpui.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "[{:?}] {msg}", std::time::SystemTime::now());
    }
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".into());
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "non-string panic".into());
        log_line(&format!("PANIC at {location}: {payload}"));
        default_hook(info);
    }));
}

impl Editor {
    fn line_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| d.line_count())
    }

    fn font_size(&self) -> f32 {
        self.settings.font_size.clamp(12.0, 24.0)
    }
    fn line_height(&self) -> f32 {
        self.font_size() * 1.45
    }
    fn pal(&self) -> Palette {
        palette(self.dark)
    }
    fn persist_settings(&self) {
        prefs::save_settings(&self.settings);
    }
    fn is_markdown_path(path: &std::path::Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
    }
    fn record_recent(&mut self, path: PathBuf) {
        prefs::push_recent(&mut self.recent, path, update::now_unix());
        prefs::save_recent(&self.recent);
    }
    /// Move active-tab fields into a snapshot (leaves Editor empty).
    fn take_active(&mut self) -> TabState {
        TabState {
            doc: self.doc.take(),
            path: self.path.take(),
            untitled: self.untitled.take(),
            scroll_y: self.scroll_y,
            scroll_x: self.scroll_x,
            anchor: self.anchor,
            head: self.head,
            goal_col: self.goal_col,
            find_query: std::mem::take(&mut self.find_query),
            find_hits: std::mem::take(&mut self.find_hits),
            find_current: self.find_current,
            md_mode: self.md_mode,
            tail: self.tail,
            tail_paused: self.tail_paused,
            tail_stamp: self.tail_stamp.take(),
        }
    }
    fn load_tab(&mut self, t: TabState) {
        self.doc = t.doc;
        self.path = t.path;
        self.untitled = t.untitled;
        self.scroll_y = t.scroll_y;
        self.scroll_x = t.scroll_x;
        self.anchor = t.anchor;
        self.head = t.head;
        self.goal_col = t.goal_col;
        self.find_query = t.find_query;
        self.find_hits = t.find_hits;
        self.find_current = t.find_current;
        self.md_mode = t.md_mode;
        self.tail = t.tail;
        self.tail_paused = t.tail_paused;
        self.tail_stamp = t.tail_stamp;
        self.marked = None;
        if self.md_mode.shows_preview() {
            self.rebuild_md();
            self.sync_md_scroll_from_editor();
        }
    }
    fn switch_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx == self.active || idx >= self.tabs.len() {
            return;
        }
        let cur = self.take_active();
        let next = std::mem::replace(&mut self.tabs[idx], cur);
        self.active = idx;
        self.load_tab(next);
        cx.notify();
    }
    fn active_label(&self) -> String {
        if let Some(p) = &self.path {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "未命名".into())
        } else if let Some(n) = self.untitled {
            if n <= 1 {
                "未命名".into()
            } else {
                format!("未命名 {n}")
            }
        } else {
            "未打开文件".into()
        }
    }
    fn tab_label(&self, idx: usize) -> (String, bool) {
        if idx == self.active {
            (
                self.active_label(),
                self.doc.as_ref().is_some_and(|d| d.is_dirty()),
            )
        } else {
            (self.tabs[idx].label(), self.tabs[idx].dirty())
        }
    }
    /// Open path in a new tab (dedup by canonical path; empty tab reused).
    fn open_in_tab(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let canon = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if self
            .path
            .as_ref()
            .is_some_and(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == canon)
        {
            self.status_msg = String::new();
            cx.notify();
            return;
        }
        for i in 0..self.tabs.len() {
            if i != self.active
                && self.tabs[i].path.as_ref().is_some_and(|p| {
                    std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == canon
                })
            {
                self.switch_tab(i, cx);
                return;
            }
        }
        match Document::open(&path) {
            Ok(doc) => {
                let md = Self::is_markdown_path(&path);
                self.record_recent(path.clone());
                if self.doc.is_none() && self.untitled.is_none() {
                    // Reuse the empty-state tab.
                    self.doc = Some(doc);
                    self.path = Some(path);
                    self.scroll_y = 0.0;
                    self.scroll_x = 0.0;
                    self.anchor = (0, 0);
                    self.head = (0, 0);
                    self.find_hits.clear();
                    self.md_mode = MdMode::from_is_markdown(md);
                    if md {
                        self.rebuild_md();
                    }
                } else {
                    let cur = self.take_active();
                    self.tabs[self.active] = cur;
                    let mut t = TabState::empty();
                    t.doc = Some(doc);
                    t.path = Some(path);
                    t.md_mode = MdMode::from_is_markdown(md);
                    self.tabs.push(t);
                    self.active = self.tabs.len() - 1;
                    let t = std::mem::replace(&mut self.tabs[self.active], TabState::empty());
                    self.load_tab(t);
                }
                self.status_msg = String::new();
            }
            Err(e) => self.status_msg = format!("打开失败：{e}"),
        }
        cx.notify();
    }
    fn new_tab(&mut self, cx: &mut Context<Self>) {
        self.untitled_counter += 1;
        let n = self.untitled_counter;
        // Backing temp file so core Document (mmap/piece table) is reused;
        // Save routes to save-as dialog while path is None.
        let tmp =
            std::env::temp_dir().join(format!("txtlens-untitled-{}-{n}.txt", std::process::id()));
        let _ = std::fs::write(&tmp, b"");
        let doc = Document::open(&tmp).ok();
        if self.doc.is_none() && self.untitled.is_none() {
            self.doc = doc;
            self.untitled = Some(n);
            self.anchor = (0, 0);
            self.head = (0, 0);
            self.scroll_y = 0.0;
        } else {
            let cur = self.take_active();
            self.tabs[self.active] = cur;
            let mut t = TabState::empty();
            t.doc = doc;
            t.untitled = Some(n);
            self.tabs.push(t);
            self.active = self.tabs.len() - 1;
            let t = std::mem::replace(&mut self.tabs[self.active], TabState::empty());
            self.load_tab(t);
        }
        self.md_mode = MdMode::Edit;
        cx.notify();
    }
    /// Index of the first tab with unsaved changes, if any. The active
    /// tab's live document is in `self.doc`; other tabs keep theirs.
    fn first_dirty_tab(&self) -> Option<usize> {
        (0..self.tabs.len()).find(|&i| {
            if i == self.active {
                self.doc.as_ref().is_some_and(|d| d.is_dirty())
            } else {
                self.tabs[i].dirty()
            }
        })
    }

    /// Ctrl+Q / Cmd+Q: quit, but route dirty tabs through the same
    /// unsaved-changes confirmation as closing a tab.
    fn quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        match self.first_dirty_tab() {
            None => cx.quit(),
            Some(idx) => {
                self.quit_pending = true;
                self.request_close_tab(idx, cx);
            }
        }
    }

    fn request_close_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        let dirty = if idx == self.active {
            self.doc.as_ref().is_some_and(|d| d.is_dirty())
        } else {
            self.tabs[idx].dirty()
        };
        if dirty {
            if idx != self.active {
                self.switch_tab(idx, cx);
            }
            self.confirm_close = Some(self.active);
            cx.notify();
        } else {
            self.close_tab_now(idx, cx);
        }
    }
    fn close_tab_now(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.confirm_close = None;
        if self.tabs.len() <= 1 {
            // Last tab: back to empty state.
            self.doc = None;
            self.path = None;
            self.untitled = None;
            self.scroll_y = 0.0;
            self.anchor = (0, 0);
            self.head = (0, 0);
            self.find_hits.clear();
            self.md_mode = MdMode::Edit;
            self.tail = false;
            self.tabs[0] = TabState::empty();
            self.active = 0;
        } else if idx == self.active {
            self.tabs.remove(idx);
            let next = idx.min(self.tabs.len() - 1);
            self.active = next;
            let t = std::mem::replace(&mut self.tabs[next], TabState::empty());
            // Discard current fields (already confirmed).
            let _ = self.take_active();
            self.load_tab(t);
        } else {
            self.tabs.remove(idx);
            if idx < self.active {
                self.active -= 1;
            }
        }
        if self.quit_pending {
            match self.first_dirty_tab() {
                Some(next) => self.request_close_tab(next, cx),
                None => cx.quit(),
            }
        }
        cx.notify();
    }
    fn rebuild_md(&mut self) {
        // Guard: preview only for <=5MB / <=200k lines (egui parity).
        let ok = self
            .doc
            .as_ref()
            .is_some_and(|d| d.byte_len() <= 5_000_000 && d.line_count() <= 200_000);
        if !ok {
            self.md_mode = MdMode::Edit;
            self.status_msg = "文件过大，Markdown 预览已关闭".into();
            self.md_blocks.clear();
            return;
        }
        let mut src = String::new();
        if let Some(doc) = &self.doc {
            for i in 0..doc.line_count() {
                if let Some(l) = doc.line_text(i) {
                    src.push_str(&l);
                }
                src.push('\n');
            }
        }
        self.md_blocks = markdown::parse(&src);
    }
    fn file_stamp(&self) -> Option<(u64, Option<std::time::SystemTime>)> {
        let p = self.path.as_ref()?;
        let m = std::fs::metadata(p).ok()?;
        Some((m.len(), m.modified().ok()))
    }

    fn line_text(&self, line: usize) -> String {
        self.doc
            .as_ref()
            .and_then(|d| d.line_text(line))
            .unwrap_or_default()
    }

    fn line_chars(&self, line: usize) -> usize {
        self.line_text(line).chars().count()
    }

    fn gutter_width(&self) -> f32 {
        let digits = format!("{}", self.line_count().max(1)).len();
        (digits as f32 * 7.5 + 24.0).max(48.0)
    }

    fn max_scroll(&self) -> f64 {
        let content = self.line_count() as f64 * self.line_height() as f64;
        (content - self.viewport_h as f64).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll());
    }

    fn ensure_visible(&mut self, line: usize) {
        let prev_scroll_y = self.scroll_y;
        // Horizontal follow for long lines.
        let caret_x = self.head.1 as f32 * self.char_w;
        let view_w = (self.viewport_w - self.gutter_width() - 40.0).max(100.0);
        if caret_x < self.scroll_x {
            self.scroll_x = caret_x;
        } else if caret_x > self.scroll_x + view_w {
            self.scroll_x = caret_x - view_w;
        }
        let top = line as f64 * self.line_height() as f64;
        let bottom = top + self.line_height() as f64;
        if top < self.scroll_y {
            self.scroll_y = top;
        } else if bottom > self.scroll_y + self.viewport_h as f64 {
            self.scroll_y = bottom - self.viewport_h as f64;
        }
        self.clamp_scroll();
        if self.scroll_y != prev_scroll_y {
            // Caret-driven scrolling (keys, PageUp/Down, find jump,
            // selection drag) keeps the split preview in step.
            self.sync_md_scroll_from_editor();
        }
    }

    fn selection(&self) -> (Pos, Pos) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    fn set_caret(&mut self, pos: Pos, extend: bool, window: &Window, cx: &mut Context<Self>) {
        let line = pos.0.min(self.line_count().saturating_sub(1));
        let col = pos.1.min(self.line_chars(line));
        self.head = (line, col);
        if !extend {
            self.anchor = self.head;
        }
        self.goal_col = col;
        self.caret_visible = true;
        self.ensure_visible(line);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn byte_of(&self, pos: Pos) -> usize {
        self.doc
            .as_ref()
            .and_then(|d| d.byte_offset(pos.0, pos.1))
            .unwrap_or(0)
    }

    /// Delete the selection if any; returns true when something was deleted.
    fn delete_selection(&mut self) -> bool {
        let (start, end) = self.selection();
        if start == end {
            return false;
        }
        let (b0, b1) = (self.byte_of(start), self.byte_of(end));
        if let Some(doc) = &mut self.doc {
            let _ = doc.delete(b0..b1);
        }
        self.anchor = start;
        self.head = start;
        true
    }

    fn insert_text(&mut self, text: &str, window: &Window, cx: &mut Context<Self>) {
        if self.doc.is_none() {
            return;
        }
        self.delete_selection();
        let at = self.byte_of(self.head);
        if let Some(doc) = &mut self.doc {
            if doc.insert(at, text).is_err() {
                self.status_msg = "插入失败（编码不兼容）".into();
                cx.notify();
                return;
            }
        }
        let new_offset = at + text.len();
        if let Some(doc) = &self.doc {
            let pos = doc.line_col_of_offset(new_offset);
            self.anchor = pos;
            self.head = pos;
            self.goal_col = pos.1;
            self.ensure_visible(pos.0);
        }
        self.caret_visible = true;
        self.refresh_md_if_split();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_in_tab(path, cx);
    }

    // ---- actions ----

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        // Bound actions bypass handle_key_down, so guard modals here:
        // otherwise Backspace edits the document behind the dialog.
        if self.keybind_open {
            if self.recording.is_none() {
                self.keybind_search.pop();
                cx.notify();
            }
            return;
        }
        if self.about_open || self.update_open || self.confirm_close.is_some() {
            return;
        }
        if self.find_open {
            if self.find_focus_replace {
                self.replace_query.pop();
                cx.notify();
            } else {
                self.find_query.pop();
                self.run_find(cx);
            }
            return;
        }
        if self.md_mode == MdMode::Preview {
            return;
        }
        if self.delete_selection() {
            cx.notify();
            return;
        }
        let (line, col) = self.head;
        if col > 0 {
            self.anchor = (line, col - 1);
            self.delete_selection();
        } else if line > 0 {
            // Join with previous line: delete the terminator between.
            let prev_end = self.line_chars(line - 1);
            self.anchor = (line - 1, prev_end);
            self.delete_selection();
        }
        self.caret_visible = true;
        self.refresh_md_if_split();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.keybind_open
            || self.about_open
            || self.update_open
            || self.confirm_close.is_some()
            || self.md_mode == MdMode::Preview
        {
            return;
        }
        if self.delete_selection() {
            cx.notify();
            return;
        }
        let (line, col) = self.head;
        if col < self.line_chars(line) {
            self.anchor = (line, col + 1);
            self.delete_selection();
        } else if line + 1 < self.line_count() {
            self.anchor = (line + 1, 0);
            self.delete_selection();
        }
        self.refresh_md_if_split();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let (start, _) = self.selection();
        let pos = if start != self.head || self.anchor != self.head {
            start
        } else if self.head.1 > 0 {
            (self.head.0, self.head.1 - 1)
        } else if self.head.0 > 0 {
            (self.head.0 - 1, self.line_chars(self.head.0 - 1))
        } else {
            self.head
        };
        self.set_caret(pos, false, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let (_, end) = self.selection();
        let pos = if self.anchor != self.head {
            end
        } else if self.head.1 < self.line_chars(self.head.0) {
            (self.head.0, self.head.1 + 1)
        } else if self.head.0 + 1 < self.line_count() {
            (self.head.0 + 1, 0)
        } else {
            self.head
        };
        self.set_caret(pos, false, window, cx);
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.head.0.saturating_sub(1);
        let goal = self.goal_col;
        self.set_caret((line, goal), false, window, cx);
        self.goal_col = goal;
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        let line = (self.head.0 + 1).min(self.line_count().saturating_sub(1));
        let goal = self.goal_col;
        self.set_caret((line, goal), false, window, cx);
        self.goal_col = goal;
    }

    fn page_lines(&self) -> usize {
        ((self.viewport_h / self.line_height()) as usize).max(1)
    }

    fn page_up(&mut self, _: &PageUp, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.head.0.saturating_sub(self.page_lines());
        self.set_caret((line, self.goal_col), false, window, cx);
    }

    fn page_down(&mut self, _: &PageDown, window: &mut Window, cx: &mut Context<Self>) {
        let line = (self.head.0 + self.page_lines()).min(self.line_count().saturating_sub(1));
        self.set_caret((line, self.goal_col), false, window, cx);
    }

    fn line_home(&mut self, _: &LineHome, window: &mut Window, cx: &mut Context<Self>) {
        self.set_caret((self.head.0, 0), false, window, cx);
    }

    fn line_end(&mut self, _: &LineEnd, window: &mut Window, cx: &mut Context<Self>) {
        let col = self.line_chars(self.head.0);
        self.set_caret((self.head.0, col), false, window, cx);
    }

    fn doc_home(&mut self, _: &DocHome, window: &mut Window, cx: &mut Context<Self>) {
        self.set_caret((0, 0), false, window, cx);
    }

    fn doc_end(&mut self, _: &DocEnd, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.line_count().saturating_sub(1);
        let col = self.line_chars(line);
        self.set_caret((line, col), false, window, cx);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.keybind_open
            || self.about_open
            || self.update_open
            || self.confirm_close.is_some()
            || self.md_mode == MdMode::Preview
        {
            return;
        }
        if self.find_open {
            self.find_step(1, window, cx);
            return;
        }
        self.insert_text("\n", window, cx);
    }

    fn save(&mut self, _: &Save, _window: &mut Window, cx: &mut Context<Self>) {
        if self.path.is_none() && self.doc.is_some() {
            self.save_as_dialog(None, cx);
            return;
        }
        if let Some(doc) = &mut self.doc {
            match doc.save() {
                Ok(()) => self.status_msg = "已保存".into(),
                Err(e) => self.status_msg = format!("保存失败：{e}"),
            }
        }
        cx.notify();
    }

    fn on_open_dialog_result(
        &mut self,
        result: Result<Option<PathBuf>, String>,
        cx: &mut Context<Self>,
    ) {
        self.dialog_open = false;
        match result {
            Ok(Some(path)) => self.open_path(path, cx),
            Ok(None) => {
                self.status_msg = String::new();
                cx.notify();
            }
            Err(e) => {
                log_line(&format!("open dialog failed: {e}"));
                self.status_msg = format!("打开失败：{e}");
                cx.notify();
            }
        }
    }

    fn open(&mut self, _: &Open, _window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        self.status_msg = "正在打开文件选择…".into();
        cx.notify();
        // macOS: AppKit panels must run on the main thread; rfd on a spawned
        // thread can hang/crash there. GPUI's prompt runs the native panel
        // on the main thread and relays the result asynchronously.
        #[cfg(target_os = "macos")]
        {
            let rx = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("打开文件".into()),
            });
            cx.spawn(async move |this, cx| {
                let result = match rx.await {
                    Ok(Ok(paths)) => Ok(paths.and_then(|mut v| v.drain(..).next())),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => Err("文件对话框异常退出".to_string()),
                };
                let _ = this.update(cx, |this: &mut Editor, cx| {
                    this.on_open_dialog_result(result, cx)
                });
            })
            .detach();
        }
        // Windows/Linux: the native dialog must NOT run synchronously inside
        // a GPUI action callback: on Windows rfd's modal IFileDialog pumps
        // messages, which re-enters GPUI while this entity is mutably
        // borrowed (panic/abort), and its CoInitializeEx/CoUninitialize pair
        // unbalances the COM state GPUI set up on the UI thread. Run it on a
        // dedicated thread (fresh STA) and hand the path back over a channel.
        #[cfg(not(target_os = "macos"))]
        {
            let (tx, rx) = std::sync::mpsc::channel::<Result<Option<PathBuf>, String>>();
            std::thread::spawn(move || {
                let result = std::panic::catch_unwind(|| rfd::FileDialog::new().pick_file())
                    .map_err(|_| "文件对话框内部错误".to_string());
                let _ = tx.send(result);
            });
            cx.spawn(async move |this, cx| {
                let result = loop {
                    match rx.try_recv() {
                        Ok(result) => break result,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(50))
                                .await;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            break Err("文件对话框线程异常退出".to_string());
                        }
                    }
                };
                let _ = this.update(cx, |this: &mut Editor, cx| {
                    this.on_open_dialog_result(result, cx)
                });
            })
            .detach();
        }
    }

    fn undo(&mut self, _: &Undo, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = &mut self.doc {
            doc.undo();
        }
        self.clamp_caret();
        self.refresh_md_if_split();
        cx.notify();
    }

    fn redo(&mut self, _: &Redo, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = &mut self.doc {
            doc.redo();
        }
        self.clamp_caret();
        self.refresh_md_if_split();
        cx.notify();
    }

    fn clamp_caret(&mut self) {
        let line = self.head.0.min(self.line_count().saturating_sub(1));
        let col = self.head.1.min(self.line_chars(line));
        self.head = (line, col);
        self.anchor = self.head;
    }

    fn select_all(&mut self, _: &SelectAll, _window: &mut Window, cx: &mut Context<Self>) {
        let line = self.line_count().saturating_sub(1);
        self.anchor = (0, 0);
        self.head = (line, self.line_chars(line));
        cx.notify();
    }

    fn find(&mut self, _: &Find, _window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = true;
        cx.notify();
    }

    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        // Esc arrives here (KeyBinding action), never in handle_key_down:
        // GPUI dispatches bound actions first and stops propagation.
        match escape_outcome(
            self.recording.is_some(),
            self.keybind_open,
            self.about_open || self.update_open || self.confirm_close.is_some(),
            self.menu_open.is_some(),
            self.md_mode == MdMode::Preview,
            self.find_open,
        ) {
            EscapeOutcome::CancelRecording => {
                // First Esc only cancels recording; dialog stays open.
                self.recording = None;
                self.keybind_msg = String::new();
                cx.notify();
            }
            EscapeOutcome::CloseKeybindDialog => {
                self.keybind_open = false;
                self.recording = None;
                cx.notify();
            }
            EscapeOutcome::CloseModal => {
                self.about_open = false;
                self.update_open = false;
                self.confirm_close = None;
                self.quit_pending = false;
                cx.notify();
            }
            EscapeOutcome::CloseMenu => {
                self.menu_open = None;
                cx.notify();
            }
            EscapeOutcome::ExitPreview => {
                self.md_mode = MdMode::Edit;
                cx.notify();
            }
            EscapeOutcome::CloseFind => {
                self.find_open = false;
                window.focus(&self.focus_handle, cx);
                cx.notify();
            }
            EscapeOutcome::None => {}
        }
    }

    fn run_find(&mut self, cx: &mut Context<Self>) {
        self.find_hits = match &self.doc {
            Some(doc) if !self.find_query.is_empty() => doc.search(&self.find_query, MAX_FIND_HITS),
            _ => Vec::new(),
        };
        self.find_current = 0;
        cx.notify();
    }

    fn find_step(&mut self, dir: i32, window: &Window, cx: &mut Context<Self>) {
        if self.find_hits.is_empty() {
            return;
        }
        let n = self.find_hits.len() as i32;
        self.find_current = ((self.find_current as i32 + dir).rem_euclid(n)) as usize;
        let hit = self.find_hits[self.find_current];
        if let Some(doc) = &self.doc {
            let pos = doc.line_col_of_offset(hit.byte_offset);
            let end = (pos.0, pos.1 + self.find_query.chars().count());
            self.anchor = pos;
            self.head = end;
            self.ensure_visible(pos.0);
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find_open {
            self.find_open = true;
            cx.notify();
            return;
        }
        self.find_step(1, window, cx);
    }

    fn find_prev(&mut self, _: &FindPrev, window: &mut Window, cx: &mut Context<Self>) {
        self.find_step(-1, window, cx);
    }

    /// 另存为；`encoding` 为 Some 时按目标编码转码保存（编码转换）。
    fn on_save_as_result(
        &mut self,
        result: Result<Option<PathBuf>, String>,
        encoding: Option<SaveEncoding>,
        cx: &mut Context<Self>,
    ) {
        self.dialog_open = false;
        match result {
            Ok(Some(path)) => {
                let saved = self.doc.as_ref().map(|d| match encoding {
                    Some(enc) => d.save_as_with_encoding(&path, enc),
                    None => d.save_as(&path),
                });
                match saved {
                    Some(Ok(())) => {
                        // Reopen so mmap/path point at the real file.
                        match Document::open(&path) {
                            Ok(doc) => {
                                self.doc = Some(doc);
                            }
                            Err(e) => self.status_msg = format!("保存后重开失败：{e}"),
                        }
                        self.path = Some(path.clone());
                        self.untitled = None;
                        self.record_recent(path.clone());
                        if Self::is_markdown_path(&path) && self.md_mode.shows_preview() {
                            self.rebuild_md();
                        }
                        self.status_msg = match encoding {
                            Some(enc) => format!("已保存（{}）", enc.name()),
                            None => "已保存".into(),
                        };
                        if self.confirm_close.is_some() {
                            let idx = self.active;
                            self.close_tab_now(idx, cx);
                        }
                    }
                    Some(Err(e)) => self.status_msg = format!("保存失败：{e}"),
                    None => {}
                }
            }
            Ok(None) => {}
            Err(e) => self.status_msg = format!("保存失败：{e}"),
        }
        cx.notify();
    }

    fn save_as_dialog(&mut self, encoding: Option<SaveEncoding>, cx: &mut Context<Self>) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        // macOS: main-thread native panel via GPUI (see `open`).
        #[cfg(target_os = "macos")]
        {
            let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
            let rx = cx.prompt_for_new_path(&dir, Some("未命名.txt"));
            cx.spawn(async move |this, cx| {
                let result = match rx.await {
                    Ok(Ok(path)) => Ok(path),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => Err("文件对话框异常退出".to_string()),
                };
                let _ = this.update(cx, |this: &mut Editor, cx| {
                    this.on_save_as_result(result, encoding, cx)
                });
            })
            .detach();
        }
        #[cfg(not(target_os = "macos"))]
        {
            let (tx, rx) = std::sync::mpsc::channel::<Result<Option<PathBuf>, String>>();
            std::thread::spawn(move || {
                let result = std::panic::catch_unwind(|| {
                    rfd::FileDialog::new()
                        .set_file_name("未命名.txt")
                        .save_file()
                })
                .map_err(|_| "文件对话框内部错误".to_string());
                let _ = tx.send(result);
            });
            cx.spawn(async move |this, cx| {
                let result = loop {
                    match rx.try_recv() {
                        Ok(r) => break r,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(50))
                                .await;
                        }
                        Err(_) => break Err("文件对话框线程异常退出".to_string()),
                    }
                };
                let _ = this.update(cx, |this: &mut Editor, cx| {
                    this.on_save_as_result(result, encoding, cx)
                });
            })
            .detach();
        }
    }

    fn selected_text(&self) -> String {
        let (start, end) = self.selection();
        if start == end {
            return String::new();
        }
        // Cap copy at 200k lines (egui parity); build line by line, no
        // whole-file String for huge selections beyond the cap.
        let mut out = String::new();
        let last = end.0.min(start.0 + 200_000);
        for line in start.0..=last {
            let text = self.line_text(line);
            let chars: Vec<char> = text.chars().collect();
            let s = if line == start.0 {
                start.1.min(chars.len())
            } else {
                0
            };
            let e = if line == end.0 {
                end.1.min(chars.len())
            } else {
                chars.len()
            };
            out.extend(&chars[s..e.max(s)]);
            if line < last {
                out.push('\n');
            }
        }
        out
    }
    fn copy(&mut self, _: &Copy, _w: &mut Window, cx: &mut Context<Self>) {
        let text = self.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.delete_selection();
            self.refresh_md_if_split();
            window.notify_text_input_changed(&self.focus_handle);
            cx.notify();
        }
    }
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            if let Some(text) = item.text() {
                let text = text.replace("\r\n", "\n").replace('\r', "\n");
                if self.find_open {
                    if self.find_focus_replace {
                        self.replace_query.push_str(&text);
                    } else {
                        self.find_query.push_str(&text);
                        self.run_find(cx);
                    }
                    cx.notify();
                } else if self.md_mode.shows_editor() {
                    self.insert_text(&text, window, cx);
                }
            }
        }
    }
    fn new_tab_action(&mut self, _: &NewTab, _w: &mut Window, cx: &mut Context<Self>) {
        self.new_tab(cx);
    }
    fn close_tab_action(&mut self, _: &CloseTab, _w: &mut Window, cx: &mut Context<Self>) {
        let idx = self.active;
        self.request_close_tab(idx, cx);
    }
    fn next_tab(&mut self, _: &NextTab, _w: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.is_empty() {
            let n = (self.active + 1) % self.tabs.len();
            self.switch_tab(n, cx);
        }
    }
    fn prev_tab(&mut self, _: &PrevTab, _w: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.is_empty() {
            let n = (self.active + self.tabs.len() - 1) % self.tabs.len();
            self.switch_tab(n, cx);
        }
    }
    fn replace_action(&mut self, _: &Replace, _w: &mut Window, cx: &mut Context<Self>) {
        self.find_open = true;
        self.replace_open = true;
        self.find_focus_replace = false;
        cx.notify();
    }
    fn toggle_markdown(&mut self, _: &ToggleMarkdown, _w: &mut Window, cx: &mut Context<Self>) {
        self.set_md_mode(self.md_mode.cycle(), cx);
    }
    /// Switch Markdown view mode (buttons / Ctrl+Shift+V cycle).
    /// Large files fall back to Edit with a status hint.
    fn set_md_mode(&mut self, mode: MdMode, cx: &mut Context<Self>) {
        let is_md = self
            .path
            .as_ref()
            .is_some_and(|p| Self::is_markdown_path(p));
        if !is_md && mode.shows_preview() {
            self.status_msg = "仅 Markdown 文件可预览".into();
            cx.notify();
            return;
        }
        let (byte_len, lines) = self
            .doc
            .as_ref()
            .map_or((0, 0), |d| (d.byte_len(), d.line_count()));
        let (effective, blocked) = MdMode::resolve(mode, byte_len, lines);
        self.md_mode = effective;
        if blocked {
            self.md_blocks.clear();
            self.status_msg = "文件过大，Markdown 预览已关闭".into();
        } else if effective.shows_preview() {
            self.rebuild_md();
            self.sync_md_scroll_from_editor();
        }
        cx.notify();
    }
    /// In split mode the preview follows edits live.
    fn refresh_md_if_split(&mut self) {
        if self.md_mode == MdMode::Split {
            self.rebuild_md();
        }
    }
    /// Preview text column width for the current pane/mode; the one
    /// formula shared by rendering and height estimation.
    fn md_preview_width(&self) -> f32 {
        if self.md_mode == MdMode::Split {
            (self.md_viewport_w - 48.0).clamp(260.0, 1100.0)
        } else {
            (self.md_viewport_w - 96.0).clamp(320.0, 1100.0)
        }
    }
    /// Preview scroll limit from the calibrated height estimate.
    fn md_max_scroll(&self) -> f64 {
        md_max_scroll(
            &self.md_blocks,
            self.md_preview_width() as f64,
            self.md_viewport_h as f64,
        )
    }
    fn clamp_md_scroll(&mut self) {
        self.md_scroll = self.md_scroll.clamp(0.0, self.md_max_scroll());
    }
    fn sync_md_scroll_from_editor(&mut self) {
        if self.md_mode != MdMode::Split {
            return;
        }
        self.md_scroll =
            proportional_scroll(self.scroll_y, self.max_scroll(), self.md_max_scroll());
    }
    fn sync_editor_scroll_from_md(&mut self) {
        if self.md_mode != MdMode::Split {
            return;
        }
        self.scroll_y =
            proportional_scroll(self.md_scroll, self.md_max_scroll(), self.max_scroll());
    }
    fn toggle_tail(&mut self, _: &ToggleTail, _w: &mut Window, cx: &mut Context<Self>) {
        self.tail = !self.tail;
        self.tail_paused = false;
        self.tail_stamp = self.file_stamp();
        if self.tail {
            self.scroll_to_bottom();
        }
        self.status_msg = if self.tail {
            "日志尾随已开启".into()
        } else {
            "日志尾随已关闭".into()
        };
        cx.notify();
    }
    fn scroll_to_bottom(&mut self) {
        self.scroll_y = self.max_scroll();
        self.sync_md_scroll_from_editor();
    }
    fn zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.settings.font_size = (self.settings.font_size + delta).clamp(12.0, 24.0);
        self.persist_settings();
        cx.notify();
    }
    fn zoom_in(&mut self, _: &ZoomIn, _w: &mut Window, cx: &mut Context<Self>) {
        self.zoom(1.0, cx);
    }
    fn zoom_out(&mut self, _: &ZoomOut, _w: &mut Window, cx: &mut Context<Self>) {
        self.zoom(-1.0, cx);
    }
    fn zoom_reset(&mut self, _: &ZoomReset, _w: &mut Window, cx: &mut Context<Self>) {
        self.settings.font_size = DEFAULT_FONT_SIZE;
        self.persist_settings();
        cx.notify();
    }
    // Shift+navigation extends selection.
    fn select_left(&mut self, _: &SelectLeft, w: &mut Window, cx: &mut Context<Self>) {
        let pos = if self.head.1 > 0 {
            (self.head.0, self.head.1 - 1)
        } else if self.head.0 > 0 {
            (self.head.0 - 1, self.line_chars(self.head.0 - 1))
        } else {
            self.head
        };
        self.set_caret(pos, true, w, cx);
    }
    fn select_right(&mut self, _: &SelectRight, w: &mut Window, cx: &mut Context<Self>) {
        let pos = if self.head.1 < self.line_chars(self.head.0) {
            (self.head.0, self.head.1 + 1)
        } else if self.head.0 + 1 < self.line_count() {
            (self.head.0 + 1, 0)
        } else {
            self.head
        };
        self.set_caret(pos, true, w, cx);
    }
    fn select_up(&mut self, _: &SelectUp, w: &mut Window, cx: &mut Context<Self>) {
        let line = self.head.0.saturating_sub(1);
        let g = self.goal_col;
        self.set_caret((line, g), true, w, cx);
        self.goal_col = g;
    }
    fn select_down(&mut self, _: &SelectDown, w: &mut Window, cx: &mut Context<Self>) {
        let line = (self.head.0 + 1).min(self.line_count().saturating_sub(1));
        let g = self.goal_col;
        self.set_caret((line, g), true, w, cx);
        self.goal_col = g;
    }
    fn select_home(&mut self, _: &SelectHome, w: &mut Window, cx: &mut Context<Self>) {
        self.set_caret((self.head.0, 0), true, w, cx);
    }
    fn select_end(&mut self, _: &SelectEnd, w: &mut Window, cx: &mut Context<Self>) {
        let c = self.line_chars(self.head.0);
        self.set_caret((self.head.0, c), true, w, cx);
    }
    fn select_page_up(&mut self, _: &SelectPageUp, w: &mut Window, cx: &mut Context<Self>) {
        let line = self.head.0.saturating_sub(self.page_lines());
        self.set_caret((line, self.goal_col), true, w, cx);
    }
    fn select_page_down(&mut self, _: &SelectPageDown, w: &mut Window, cx: &mut Context<Self>) {
        let line = (self.head.0 + self.page_lines()).min(self.line_count().saturating_sub(1));
        self.set_caret((line, self.goal_col), true, w, cx);
    }
    /// Replace current hit (or jump to next if selection isn't a hit).
    fn replace_current(&mut self, cx: &mut Context<Self>) {
        if self.find_query.is_empty() {
            return;
        }
        let (start, end) = self.selection();
        let sel = self.selected_text();
        if sel == self.find_query && start != end {
            let (b0, b1) = (self.byte_of(start), self.byte_of(end));
            let replacement = self.replace_query.clone();
            if let Some(doc) = &mut self.doc {
                let _ = doc.replace_range(b0..b1, &replacement);
            }
            self.anchor = start;
            self.head = (start.0, start.1 + replacement.chars().count());
            self.refresh_md_if_split();
            self.run_find(cx);
        }
        cx.notify();
    }
    fn replace_all_action(&mut self, cx: &mut Context<Self>) {
        if self.find_query.is_empty() {
            return;
        }
        let needle = self.find_query.clone();
        let replacement = self.replace_query.clone();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let result = self
            .doc
            .as_mut()
            .map(|d| d.replace_all(&needle, &replacement, 1_000_000, &cancel, &|_| {}));
        match result {
            Some(Ok(Some(n))) => self.status_msg = format!("已替换 {n} 处"),
            Some(Ok(None)) => self.status_msg = "全部替换已取消".into(),
            Some(Err(e)) => self.status_msg = format!("全部替换失败：{e}"),
            None => {}
        }
        self.clamp_caret();
        self.refresh_md_if_split();
        self.run_find(cx);
    }
    /// Tail poll tick (called from a 500ms loop): refresh if file changed.
    fn tail_tick(&mut self, cx: &mut Context<Self>) {
        if !self.tail || self.tail_paused || self.doc.is_none() {
            return;
        }
        let stamp = self.file_stamp();
        if stamp == self.tail_stamp {
            return;
        }
        let force = stamp.as_ref().map(|s| s.0) == self.tail_stamp.as_ref().map(|s| s.0);
        self.tail_stamp = stamp;
        if let Some(doc) = &mut self.doc {
            match doc.refresh_from_disk(force) {
                Ok(txtlens_core::RefreshOutcome::Unchanged) => {}
                Ok(_) => {
                    self.scroll_to_bottom();
                    cx.notify();
                }
                Err(e) => {
                    self.status_msg = format!("尾随刷新失败：{e}");
                    cx.notify();
                }
            }
        }
    }
    fn check_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        self.update_open = true;
        self.update_ui = UpdateUi::Checking;
        cx.notify();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let state = update::load_state();
            let result = update::fetch_manifest(&update::manifest_url()).map(|m| {
                let prompt = update::should_prompt(&m, update::CURRENT_VERSION, &state, manual);
                (m, prompt)
            });
            let mut state = state;
            state.last_check_unix = Some(update::now_unix());
            let _ = update::save_state(&state);
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            let result = loop {
                match rx.try_recv() {
                    Ok(r) => break r,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(80))
                            .await;
                    }
                    Err(_) => break Err("检查线程异常退出".to_string()),
                }
            };
            let _ = this.update(cx, |this: &mut Editor, cx| {
                this.update_ui = match result {
                    Ok((m, true)) => {
                        this.update_manifest = Some(m.clone());
                        UpdateUi::Available(m)
                    }
                    Ok(_) => {
                        this.update_manifest = None;
                        UpdateUi::Latest
                    }
                    Err(e) => {
                        this.update_manifest = None;
                        UpdateUi::Failed(e)
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }
    fn download_update(&mut self, cx: &mut Context<Self>) {
        let manifest = match &self.update_ui {
            UpdateUi::Available(m) => m.clone(),
            // Retry after a failed download reuses the stored manifest.
            UpdateUi::Failed(_) => match &self.update_manifest {
                Some(m) => m.clone(),
                None => return,
            },
            _ => return,
        };
        self.update_manifest = Some(manifest.clone());
        self.update_ui = UpdateUi::Downloading {
            downloaded: 0,
            total: None,
        };
        cx.notify();
        let (tx, rx) = std::sync::mpsc::channel::<Result<PathBuf, String>>();
        let (ptx, prx) = std::sync::mpsc::channel::<(u64, Option<u64>)>();
        std::thread::spawn(move || {
            let result = update::download_manifest(&manifest, &|p| {
                let _ = ptx.send((p.downloaded, p.total));
            });
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| loop {
            while let Ok((d, t)) = prx.try_recv() {
                let _ = this.update(cx, |this: &mut Editor, cx| {
                    this.update_ui = UpdateUi::Downloading {
                        downloaded: d,
                        total: t,
                    };
                    cx.notify();
                });
            }
            match rx.try_recv() {
                Ok(result) => {
                    let _ = this.update(cx, |this: &mut Editor, cx| {
                        this.update_ui = match result {
                            Ok(path) => UpdateUi::Downloaded(path),
                            Err(e) => UpdateUi::Failed(e),
                        };
                        cx.notify();
                    });
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(100))
                        .await;
                }
                Err(_) => break,
            }
        })
        .detach();
    }
    /// Dispatch a customizable keybinding action.
    fn dispatch_kb(&mut self, action: KbAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            KbAction::NewTab => self.new_tab(cx),
            KbAction::Open => self.open(&Open, window, cx),
            KbAction::Save => self.save(&Save, window, cx),
            KbAction::CloseTab => {
                let i = self.active;
                self.request_close_tab(i, cx);
            }
            KbAction::Undo => self.undo(&Undo, window, cx),
            KbAction::Redo => self.redo(&Redo, window, cx),
            KbAction::SelectAll => self.select_all(&SelectAll, window, cx),
            KbAction::Find => {
                self.find_open = true;
                self.find_focus_replace = false;
                cx.notify();
            }
            KbAction::Replace => self.replace_action(&Replace, window, cx),
            KbAction::ToggleMarkdown => self.toggle_markdown(&ToggleMarkdown, window, cx),
            KbAction::ToggleTail => self.toggle_tail(&ToggleTail, window, cx),
            KbAction::ZoomIn => self.zoom(1.0, cx),
            KbAction::ZoomOut => self.zoom(-1.0, cx),
            KbAction::ZoomReset => self.zoom_reset(&ZoomReset, window, cx),
            KbAction::NextTab => self.next_tab(&NextTab, window, cx),
            KbAction::PrevTab => self.prev_tab(&PrevTab, window, cx),
            KbAction::DocStart => {
                // Shift variant extends selection (binding carries shift).
                self.set_caret((0, 0), false, window, cx);
            }
            KbAction::DocEnd => {
                let line = self.line_count().saturating_sub(1);
                let col = self.line_chars(line);
                self.set_caret((line, col), false, window, cx);
            }
        }
    }

    // ---- mouse ----

    fn pos_for_point(&self, position: Point<Pixels>, editor_top: f32) -> Pos {
        let y =
            f32::from(position.y) - editor_top + (self.scroll_y % self.line_height() as f64) as f32;
        let first = (self.scroll_y / self.line_height() as f64) as usize;
        let line = (first + (y.max(0.0) / self.line_height()) as usize)
            .min(self.line_count().saturating_sub(1));
        let x = f32::from(position.x) - self.gutter_width() - TEXT_LEFT_PAD + self.scroll_x;
        let units = (x / self.char_w).round().max(0.0) as usize;
        let text = self.line_text(line);
        let mut acc = 0usize;
        let mut col = text.chars().count();
        for (i, ch) in text.chars().enumerate() {
            let w = char_units(ch);
            if acc + w > units {
                col = if units - acc >= w.div_ceil(2) {
                    i + 1
                } else {
                    i
                };
                break;
            }
            acc += w;
        }
        (line, col)
    }

    /// Scrollbar thumb (top, height) in editor-relative pixels.
    fn scrollbar_geometry(&self) -> (f32, f32) {
        let content_h = self.line_count() as f64 * self.line_height() as f64;
        let thumb_h = if content_h > 0.0 {
            ((self.viewport_h as f64 * self.viewport_h as f64 / content_h) as f32).max(40.0)
        } else {
            self.viewport_h
        };
        let max_scroll = self.max_scroll();
        let fraction = if max_scroll > 0.0 {
            (self.scroll_y / max_scroll) as f32
        } else {
            0.0
        };
        ((self.viewport_h - thumb_h) * fraction, thumb_h)
    }

    fn in_scrollbar(&self, position: Point<Pixels>) -> bool {
        self.max_scroll() > 0.0
            && f32::from(position.x) >= self.viewport_w - SCROLLBAR_HIT_W
            && f32::from(position.y) >= EDITOR_TOP
            && f32::from(position.y) <= EDITOR_TOP + self.viewport_h
    }

    /// Single decision point for mouse-down: scrollbar XOR selection.
    /// (Previously the scrollbar used window-level handlers while the
    /// editor div had its own mouse-down; GPUI runs window handlers in
    /// both capture and bubble phases, and the editor's bubble handler
    /// ran last, re-enabling selection during scrollbar drags.)
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        let in_scrollbar = self.in_scrollbar(event.position);
        self.drag_mode = next_drag_mode(self.drag_mode, in_scrollbar, !in_scrollbar, false);
        match self.drag_mode {
            DragMode::Scrollbar => {
                let (thumb_top, thumb_h) = self.scrollbar_geometry();
                let y = f32::from(event.position.y) - EDITOR_TOP;
                if y < thumb_top || y > thumb_top + thumb_h {
                    // Track press: jump so the thumb centers on the click.
                    self.scrollbar_grab = thumb_h / 2.0;
                    self.scrollbar_drag_to(event.position);
                } else {
                    self.scrollbar_grab = y - thumb_top;
                }
            }
            DragMode::Select => {
                let pos = self.pos_for_point(event.position, EDITOR_TOP);
                self.anchor = pos;
                self.head = pos;
                self.goal_col = pos.1;
                self.caret_visible = true;
            }
            DragMode::None => {}
        }
        cx.notify();
    }

    fn scrollbar_drag_to(&mut self, position: Point<Pixels>) {
        let (_, thumb_h) = self.scrollbar_geometry();
        let track = (self.viewport_h - thumb_h).max(1.0);
        let frac =
            ((f32::from(position.y) - EDITOR_TOP - self.scrollbar_grab) / track).clamp(0.0, 1.0);
        self.scroll_y = self.max_scroll() * frac as f64;
        // Split mode: preview follows scrollbar drags too, not just wheel.
        self.sync_md_scroll_from_editor();
    }

    /// Window-level move: follows the drag even outside the editor/window.
    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.drag_mode == DragMode::None {
            return;
        }
        if !event.dragging() {
            // Button released somewhere we never saw the mouse-up.
            self.drag_mode = DragMode::None;
            return;
        }
        match self.drag_mode {
            DragMode::Scrollbar => self.scrollbar_drag_to(event.position),
            DragMode::Select => {
                let pos = self.pos_for_point(event.position, EDITOR_TOP);
                self.head = pos;
                self.ensure_visible(pos.0);
            }
            DragMode::None => {}
        }
        cx.notify();
    }

    fn mouse_up(&mut self) {
        self.drag_mode = next_drag_mode(self.drag_mode, false, false, true);
    }
}

fn char_units(ch: char) -> usize {
    if ch == '\t' {
        4
    } else if (ch as u32) >= 0x1100 {
        2
    } else {
        1
    }
}

/// Display segments: (text, background, foreground). `window` is the
/// char-column window for super-long lines (only that slice is laid out);
/// sel/hits/highlight ranges are in full-line char columns.
fn line_segments(
    text: &str,
    window: (usize, usize),
    sel: Option<(usize, usize)>,
    hits: &[(usize, usize, bool)],
    syntax: &[(usize, usize, u32)],
    pal: Palette,
) -> Vec<(String, Option<u32>, Option<u32>)> {
    let chars: Vec<char> = text
        .chars()
        .skip(window.0)
        .take(window.1 - window.0)
        .collect();
    let mut bg: Vec<Option<u32>> = vec![None; chars.len()];
    let mut fg: Vec<Option<u32>> = vec![None; chars.len()];
    let paint = |marks: &mut Vec<Option<u32>>, s: usize, e: usize, color: u32| {
        let s = s.saturating_sub(window.0);
        let e = e.saturating_sub(window.0).min(marks.len());
        for m in marks.iter_mut().take(e).skip(s) {
            *m = Some(color);
        }
    };
    for &(s, e, color) in syntax {
        paint(&mut fg, s, e, color);
    }
    if let Some((s, e)) = sel {
        paint(&mut bg, s, e, pal.selection);
    }
    for &(s, e, current) in hits {
        paint(
            &mut bg,
            s,
            e,
            if current { pal.hit_current } else { pal.hit },
        );
    }
    let mut out: Vec<(String, Option<u32>, Option<u32>)> = Vec::new();
    for (ch, (b, f)) in chars.into_iter().zip(bg.into_iter().zip(fg)) {
        match out.last_mut() {
            Some((s, ob, of)) if *ob == b && *of == f => s.push(ch),
            _ => out.push((ch.to_string(), b, f)),
        }
    }
    if out.is_empty() {
        out.push((String::new(), None, None));
    }
    out
}

/// Char-column window for a line: full line when short, else a 1200-char
/// slice aligned to the horizontal scroll bucket (256-col alignment).
fn line_window(total_chars: usize, scroll_x: f32, char_w: f32) -> (usize, usize) {
    if total_chars <= 3000 {
        return (0, total_chars.max(1));
    }
    let start = ((scroll_x / char_w.max(1.0)) as usize / 256) * 256;
    let start = start.min(total_chars.saturating_sub(1));
    (start, (start + 1200).min(total_chars))
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        Some(self.marked.clone().unwrap_or_default())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let len = self
            .marked
            .as_deref()
            .map_or(0, |s| s.encode_utf16().count());
        Some(UTF16Selection {
            range: len..len,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked.as_ref().map(|s| 0..s.encode_utf16().count())
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.marked.take() {
            if !text.is_empty() {
                self.insert_text(&text, window, cx);
            }
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = None;
        if self.find_open {
            if self.find_focus_replace {
                self.replace_query.push_str(new_text);
                cx.notify();
            } else {
                self.find_query.push_str(new_text);
                self.run_find(cx);
            }
            return;
        }
        if self.md_mode == MdMode::Preview
            || self.keybind_open
            || self.about_open
            || self.update_open
        {
            return;
        }
        if !new_text.is_empty() {
            self.insert_text(new_text, window, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = if new_text.is_empty() {
            None
        } else {
            Some(new_text.to_string())
        };
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.caret_bounds.get())
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// Overlay: registers IME handler, paints caret + composition underline.
struct EditorOverlay {
    editor: Entity<Editor>,
}

struct OverlayState {
    caret: Option<PaintQuad>,
    underline: Option<PaintQuad>,
}

impl Element for EditorOverlay {
    type RequestLayoutState = ();
    type PrepaintState = OverlayState;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style {
            position: gpui::Position::Absolute,
            ..Default::default()
        };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size.width = gpui::relative(1.).into();
        style.size.height = gpui::relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let ed = self.editor.read(cx);
        let (line, col) = ed.head;
        let line_top =
            bounds.top() + px((line as f64 * ed.line_height() as f64 - ed.scroll_y) as f32);
        let visible = line_top + px(ed.line_height()) > bounds.top() && line_top < bounds.bottom();

        // Shape the text before the caret (incl. marked text) for exact x.
        let text = ed.line_text(line);
        let prefix: String = text.chars().take(col).collect();
        let marked = ed.marked.clone().unwrap_or_default();
        let full: SharedString = format!("{prefix}{marked}").into();
        let style = window.text_style();
        let run = TextRun {
            len: full.len(),
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(full, px(ed.font_size()), &[run], None);
        let text_x = bounds.left() + px(ed.gutter_width() + TEXT_LEFT_PAD);
        let caret_x = text_x + shaped.width() - px(ed.scroll_x);
        ed.caret_bounds.set(Bounds::new(
            point(caret_x, line_top),
            size(px(2.), px(ed.line_height())),
        ));
        let caret = (visible && ed.caret_visible && ed.anchor == ed.head).then(|| {
            fill(
                Bounds::new(
                    point(caret_x, line_top + px(2.)),
                    size(px(2.), px(ed.line_height() - 4.)),
                ),
                rgb(ed.pal().accent),
            )
        });
        let underline = (visible && !marked.is_empty()).then(|| {
            let start_x = text_x + shaped.x_for_index(prefix.len());
            fill(
                Bounds::from_corners(
                    point(start_x, line_top + px(ed.line_height() - 3.)),
                    point(caret_x, line_top + px(ed.line_height() - 2.)),
                ),
                rgb(ed.pal().text),
            )
        });
        OverlayState { caret, underline }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        if let Some(u) = prepaint.underline.take() {
            window.paint_quad(u);
        }
        if focus_handle.is_focused(window) {
            if let Some(c) = prepaint.caret.take() {
                window.paint_quad(c);
            }
        }
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Editor {
    fn menu_action(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "new_tab" => self.new_tab(cx),
            "open" => self.open(&Open, window, cx),
            "save" => self.save(&Save, window, cx),
            "save_as" => self.save_as_dialog(None, cx),
            "save_as_utf8" => self.save_as_dialog(Some(SaveEncoding::Utf8), cx),
            "save_as_gb18030" => self.save_as_dialog(Some(SaveEncoding::Gb18030), cx),
            "save_as_utf16le" => self.save_as_dialog(Some(SaveEncoding::Utf16Le), cx),
            "close_tab" => {
                let i = self.active;
                self.request_close_tab(i, cx);
            }
            "undo" => self.undo(&Undo, window, cx),
            "redo" => self.redo(&Redo, window, cx),
            "cut" => self.cut(&Cut, window, cx),
            "copy" => self.copy(&Copy, window, cx),
            "paste" => self.paste(&Paste, window, cx),
            "select_all" => self.select_all(&SelectAll, window, cx),
            "find" => {
                self.find_open = true;
                self.find_focus_replace = false;
                cx.notify();
            }
            "replace" => self.replace_action(&Replace, window, cx),
            "toggle_md" => self.toggle_markdown(&ToggleMarkdown, window, cx),
            "toggle_tail" => self.toggle_tail(&ToggleTail, window, cx),
            "toggle_numbers" => {
                self.settings.show_line_numbers = !self.settings.show_line_numbers;
                self.persist_settings();
                cx.notify();
            }
            "toggle_dark" => {
                self.dark = !self.dark;
                self.settings.dark = Some(self.dark);
                self.persist_settings();
                cx.notify();
            }
            "zoom_in" => self.zoom(1.0, cx),
            "zoom_out" => self.zoom(-1.0, cx),
            "zoom_reset" => self.zoom_reset(&ZoomReset, window, cx),
            "keybindings" => {
                self.keybind_open = true;
                cx.notify();
            }
            "check_update" => self.check_update(true, cx),
            "about" => {
                self.about_open = true;
                cx.notify();
            }
            _ => {}
        }
    }

    /// Customizable keybindings + modal/find text input routing.
    /// Fixed navigation keys stay on GPUI KeyBindings (registered in main).
    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let ctrl = if cfg!(target_os = "macos") {
            ks.modifiers.platform
        } else {
            ks.modifiers.control
        };
        // Recording a new binding in the keybindings dialog.
        if let Some(action) = self.recording {
            if ks.key == "escape" {
                self.recording = None;
                self.keybind_msg = String::new();
                cx.notify();
                return;
            }
            if let Some(binding) =
                keybind::binding_from_gpui(&ks.key, ctrl, ks.modifiers.shift, ks.modifiers.alt)
            {
                if !binding.is_bindable() {
                    self.keybind_msg = "需要带 Ctrl/Alt 修饰键，避免劫持打字".into();
                } else if let Some(other) = self.settings.keybindings.conflict(action, &binding) {
                    // Override: unbind the other action, bind this one.
                    let _ = self.settings.keybindings.set_binding(action, binding, true);
                    self.keybind_msg = format!("已覆盖「{}」的绑定", other.label());
                    self.recording = None;
                    self.persist_settings();
                } else {
                    let _ = self
                        .settings
                        .keybindings
                        .set_binding(action, binding, false);
                    self.keybind_msg = String::new();
                    self.recording = None;
                    self.persist_settings();
                }
                cx.notify();
            }
            return;
        }
        if self.keybind_open {
            if ks.key == "escape" {
                self.keybind_open = false;
                cx.notify();
            } else if ks.key == "backspace" {
                self.keybind_search.pop();
                cx.notify();
            } else if !ctrl && !ks.modifiers.alt {
                if let Some(ch) = &ks.key_char {
                    if ch.chars().all(|c| !c.is_control()) {
                        self.keybind_search.push_str(ch);
                        cx.notify();
                    }
                }
            }
            return;
        }
        if self.about_open || self.update_open || self.confirm_close.is_some() {
            if ks.key == "escape" {
                self.about_open = false;
                self.update_open = false;
                self.confirm_close = None;
                cx.notify();
            }
            return;
        }
        if self.menu_open.is_some() && ks.key == "escape" {
            self.menu_open = None;
            cx.notify();
            return;
        }
        if self.find_open && ks.key == "tab" && !ctrl {
            self.replace_open = true;
            self.find_focus_replace = !self.find_focus_replace;
            cx.notify();
            return;
        }
        // Ctrl+1..9 jump to tab (fixed).
        if ctrl && ks.key.len() == 1 {
            if let Some(d) = ks.key.chars().next().and_then(|c| c.to_digit(10)) {
                if (1..=9).contains(&d) {
                    let idx = (d as usize - 1).min(self.tabs.len().saturating_sub(1));
                    self.switch_tab(idx, cx);
                    return;
                }
            }
        }
        if let Some(binding) =
            keybind::binding_from_gpui(&ks.key, ctrl, ks.modifiers.shift, ks.modifiers.alt)
        {
            if let Some(action) = self.settings.keybindings.action_for(&binding) {
                // DocStart/DocEnd shift variants extend selection.
                if action == KbAction::DocStart && ks.modifiers.shift {
                    self.set_caret((0, 0), true, window, cx);
                } else if action == KbAction::DocEnd && ks.modifiers.shift {
                    let line = self.line_count().saturating_sub(1);
                    let col = self.line_chars(line);
                    self.set_caret((line, col), true, window, cx);
                } else {
                    self.dispatch_kb(action, window, cx);
                }
            }
        }
    }

    fn render_empty_state(
        &self,
        pal: Palette,
        recent_items: Vec<(String, String, PathBuf, bool)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let icon = std::sync::Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../txtlens-app/assets/icon-256.png").to_vec(),
        ));
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .bg(rgb(pal.bg))
            .font_family(ui_font())
            .child(img(icon).w(px(72.)).h(px(72.)).rounded(px(16.)))
            .child(
                div()
                    .pt(px(16.))
                    .text_size(px(28.))
                    .text_color(rgb(pal.text))
                    .child("TxtLens"),
            )
            .child(
                div()
                    .pt(px(6.))
                    .text_size(px(14.))
                    .text_color(rgb(pal.secondary))
                    .child("像记事本一样简单，大文件秒开、能搜、能改"),
            )
            .child(
                div()
                    .id(hover_element_id("empty-open", 0))
                    .mt(px(24.))
                    .w(px(220.))
                    .h(px(40.))
                    .rounded(px(10.))
                    .bg(rgb(pal.accent))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(14.))
                    .text_color(rgb(0xFFFFFF))
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.opacity(0.9))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _e: &MouseDownEvent, window, cx| {
                            this.open(&Open, window, cx);
                        }),
                    )
                    .child(format!("打开文件  {}", shortcut_hint("O"))),
            )
            .child(
                div()
                    .id(hover_element_id("empty-new", 0))
                    .mt(px(10.))
                    .w(px(220.))
                    .h(px(40.))
                    .rounded(px(10.))
                    .bg(rgb(pal.input_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(14.))
                    .text_color(rgb(pal.text))
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.opacity(0.85))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                            this.new_tab(cx);
                        }),
                    )
                    .child(format!("新建文件  {}", shortcut_hint("N"))),
            )
            .when(!recent_items.is_empty(), |d| {
                d.child(
                    div()
                        .mt(px(28.))
                        .w(px(460.))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(pal.tertiary))
                                .child("最近文件"),
                        )
                        .children(recent_items.into_iter().enumerate().map(
                            |(ri, (name, path_text, path, exists))| {
                                div()
                                    .id(hover_element_id("recent-file", ri))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.))
                                    .px(px(10.))
                                    .py(px(7.))
                                    .rounded(px(8.))
                                    .hover(|s| s.bg(rgb(pal.input_bg)))
                                    .cursor(CursorStyle::PointingHand)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                                            if exists {
                                                this.open_in_tab(path.clone(), cx);
                                            } else {
                                                this.recent.retain(|r| r.path != path);
                                                prefs::save_recent(&this.recent);
                                                this.status_msg =
                                                    "文件已不存在，已从最近记录移除".into();
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .text_color(rgb(if exists {
                                                pal.text
                                            } else {
                                                pal.tertiary
                                            }))
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(px(12.))
                                            .text_color(rgb(pal.tertiary))
                                            .overflow_hidden()
                                            .child(path_text),
                                    )
                            },
                        )),
                )
            })
            .child(
                div()
                    .pt(px(20.))
                    .text_size(px(12.))
                    .text_color(rgb(pal.tertiary))
                    .child(format!(
                        "{} 查找 · {} Markdown 预览 · 拖放文件到窗口打开",
                        shortcut_hint("F"),
                        shortcut_hint("Shift+V")
                    )),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_editor(
        &mut self,
        pal: Palette,
        rows: Vec<gpui::Div>,
        frac: f32,
        thumb_top: f32,
        thumb_h: f32,
        entity: Entity<Editor>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let fs = self.font_size();
        let lh = self.line_height();
        div()
            .relative()
            .flex_1()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .font_family(mono_font())
            .text_size(px(fs))
            .line_height(px(lh))
            .text_color(rgb(pal.text))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                if event.modifiers.control || event.modifiers.platform {
                    // Ctrl+wheel zoom.
                    let dy = match event.delta {
                        ScrollDelta::Pixels(p) => f32::from(p.y),
                        ScrollDelta::Lines(p) => p.y * 20.0,
                    };
                    if dy > 0.0 {
                        this.zoom(1.0, cx);
                    } else if dy < 0.0 {
                        this.zoom(-1.0, cx);
                    }
                    return;
                }
                if event.modifiers.shift {
                    let dx = match event.delta {
                        ScrollDelta::Pixels(p) => f32::from(p.y),
                        ScrollDelta::Lines(p) => p.y * 60.0,
                    };
                    this.scroll_x = (this.scroll_x - dx).max(0.0);
                    cx.notify();
                    return;
                }
                let dy = match event.delta {
                    ScrollDelta::Pixels(p) => f32::from(p.y) as f64,
                    ScrollDelta::Lines(p) => p.y as f64 * this.line_height() as f64 * 3.0,
                };
                this.scroll_y -= dy;
                this.clamp_scroll();
                this.sync_md_scroll_from_editor();
                if this.tail {
                    this.tail_paused = this.scroll_y < this.max_scroll() - 1.0;
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.menu_open = None;
                    this.mouse_down(event, window, cx);
                }),
            )
            .child(
                canvas(|_, _, _| (), {
                    let entity = entity.clone();
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, _| {
                            this.viewport_h = f32::from(bounds.size.height);
                            this.viewport_w = f32::from(bounds.size.width);
                        });
                        let e = entity.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                e.update(cx, |this, cx| this.mouse_move(ev, cx));
                            }
                        });
                        let e = entity.clone();
                        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left {
                                e.update(cx, |this, _| this.mouse_up());
                            }
                        });
                    }
                })
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(px(-frac))
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .child(EditorOverlay {
                editor: cx.entity(),
            })
            .child(
                div()
                    .id(hover_element_id("scrollbar-thumb", 0))
                    .absolute()
                    .top(px(thumb_top))
                    .right(px(2.))
                    .w(px(8.))
                    .h(px(thumb_h))
                    .rounded_full()
                    .bg(gpui::rgba(0x00000040))
                    .hover(|s| s.bg(gpui::rgba(0x00000066))),
            )
            .when(self.find_open, |d| d.child(self.render_find(pal, cx)))
    }

    fn render_find(&self, pal: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let count = if self.find_query.is_empty() {
            String::new()
        } else if self.find_hits.is_empty() {
            "无结果".into()
        } else {
            format!("{} / {}", self.find_current + 1, self.find_hits.len())
        };
        let field = |text: &str, placeholder: &str, focused: bool, pal: Palette| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .h(px(32.))
                .px(px(10.))
                .rounded(px(8.))
                .bg(rgb(pal.input_bg))
                .when(focused, |d| d.border_1().border_color(rgb(pal.accent)))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(14.))
                        .text_color(rgb(if text.is_empty() {
                            pal.tertiary
                        } else {
                            pal.text
                        }))
                        .child(if text.is_empty() {
                            placeholder.to_string()
                        } else {
                            text.to_string()
                        }),
                )
        };
        div()
            .absolute()
            .top(px(8.))
            .right(px(12.))
            .w(px(380.))
            .p(px(12.))
            .rounded(px(12.))
            .bg(rgb(pal.card))
            .border_1()
            .border_color(rgb(pal.border))
            .shadow_lg()
            .font_family(ui_font())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                                    this.find_focus_replace = false;
                                    cx.notify();
                                }),
                            )
                            .child(field(
                                &self.find_query,
                                "查找",
                                !self.find_focus_replace,
                                pal,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(pal.secondary))
                            .child(count),
                    )
                    .child(self.small_btn("↑", pal, cx, |this, window, cx| {
                        this.find_step(-1, window, cx)
                    }))
                    .child(self.small_btn("↓", pal, cx, |this, window, cx| {
                        this.find_step(1, window, cx)
                    }))
                    .child(self.small_btn("×", pal, cx, |this, _w, cx| {
                        this.find_open = false;
                        this.replace_open = false;
                        cx.notify();
                    })),
            )
            .when(self.replace_open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .pt(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                                        this.find_focus_replace = true;
                                        cx.notify();
                                    }),
                                )
                                .child(field(
                                    &self.replace_query,
                                    "替换为",
                                    self.find_focus_replace,
                                    pal,
                                )),
                        )
                        .child(
                            self.small_btn("替换", pal, cx, |this, _w, cx| {
                                this.replace_current(cx)
                            }),
                        )
                        .child(self.small_btn("全部替换", pal, cx, |this, _w, cx| {
                            this.replace_all_action(cx)
                        })),
                )
            })
            .child(
                div()
                    .pt(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(pal.tertiary))
                    .child("Enter 下一个 · Shift+Enter 上一个 · Tab 切换替换框 · Esc 关闭"),
            )
    }

    fn small_btn(
        &self,
        label: &'static str,
        pal: Palette,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Editor, &mut Window, &mut Context<Editor>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(hover_element_id(label, 1))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(rgb(pal.input_bg))
            .text_size(px(12.))
            .text_color(rgb(pal.text))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.opacity(0.85))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _e: &MouseDownEvent, window, cx| {
                    f(this, window, cx);
                }),
            )
            .child(label)
    }

    /// Dialog footer button: 32px tall, primary = system blue.
    fn dialog_btn(
        &self,
        label: &'static str,
        pal: Palette,
        primary: bool,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Editor, &mut Window, &mut Context<Editor>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(hover_element_id(label, 2))
            .h(px(36.))
            .px(px(20.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .bg(rgb(if primary { pal.accent } else { pal.input_bg }))
            .text_size(px(13.))
            .text_color(rgb(if primary { 0xFFFFFF } else { pal.text }))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.opacity(0.85))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _e: &MouseDownEvent, window, cx| {
                    f(this, window, cx);
                }),
            )
            .child(label)
    }

    fn modal_card(
        &self,
        pal: Palette,
        width: f32,
        title: &str,
        body: gpui::Div,
    ) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000040))
            .font_family(ui_font())
            .child(
                div()
                    .w(px(width))
                    .p(px(28.))
                    .rounded(px(16.))
                    .bg(rgb(pal.card))
                    .border_1()
                    .border_color(rgb(pal.border))
                    .shadow_lg()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(pal.text))
                            .child(title.to_string()),
                    )
                    .child(body),
            )
    }

    fn render_confirm_close(&self, pal: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let label = self.active_label();
        self.modal_card(
            pal,
            400.,
            "未保存的修改",
            div()
                .child(
                    div()
                        .pt(px(12.))
                        .text_size(px(13.))
                        .line_height(px(22.))
                        .text_color(rgb(pal.secondary))
                        .child(format!("「{label}」有未保存的修改，关闭前要保存吗？")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap(px(10.))
                        .mt(px(20.))
                        .pt(px(16.))
                        .border_t_1()
                        .border_color(rgb(pal.border))
                        .child(self.dialog_btn("取消", pal, false, cx, |this, _w, cx| {
                            this.confirm_close = None;
                            this.quit_pending = false;
                            cx.notify();
                        }))
                        .child(self.dialog_btn("放弃修改", pal, false, cx, |this, _w, cx| {
                            let idx = this.active;
                            this.close_tab_now(idx, cx);
                        }))
                        .child(self.dialog_btn(
                            "保存并关闭",
                            pal,
                            true,
                            cx,
                            |this, window, cx| {
                                if this.path.is_none() {
                                    this.save_as_dialog(None, cx);
                                } else {
                                    this.save(&Save, window, cx);
                                    if !this.doc.as_ref().is_some_and(|d| d.is_dirty()) {
                                        let idx = this.active;
                                        this.close_tab_now(idx, cx);
                                    }
                                }
                            },
                        )),
                ),
        )
    }

    fn render_about(&self, pal: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let icon = std::sync::Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../txtlens-app/assets/icon-256.png").to_vec(),
        ));
        self.modal_card(
            pal,
            400.,
            "关于 TxtLens",
            div()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .pt(px(20.))
                        .child(img(icon).w(px(72.)).h(px(72.)).rounded(px(16.)))
                        .child(
                            div()
                                .pt(px(14.))
                                .text_size(px(15.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(pal.text))
                                .child(format!("TxtLens v{}", update::CURRENT_VERSION)),
                        )
                        .child(
                            div()
                                .pt(px(6.))
                                .text_size(px(13.))
                                .text_color(rgb(pal.secondary))
                                .child("像记事本一样简单，大文件秒开、能搜、能改"),
                        )
                        .child(
                            div()
                                .pt(px(4.))
                                .text_size(px(12.))
                                .text_color(rgb(pal.tertiary))
                                .child("github.com/w0520yb-cyber/txtlens"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .mt(px(20.))
                        .pt(px(16.))
                        .border_t_1()
                        .border_color(rgb(pal.border))
                        .child(self.dialog_btn("关闭", pal, false, cx, |this, _w, cx| {
                            this.about_open = false;
                            cx.notify();
                        })),
                ),
        )
    }

    fn render_keybindings(&self, pal: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let search = self.keybind_search.to_lowercase();
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        let mut last_group = "";
        let mut first_group = true;
        for (action_idx, action) in KbAction::ALL.iter().enumerate() {
            if !search.is_empty()
                && !action.label().to_lowercase().contains(&search)
                && !self
                    .settings
                    .keybindings
                    .primary_display(*action)
                    .to_lowercase()
                    .contains(&search)
            {
                continue;
            }
            if action.group() != last_group {
                last_group = action.group();
                rows.push(
                    div()
                        .mt(px(if first_group { 8. } else { 20. }))
                        .pb(px(10.))
                        .px(px(12.))
                        .text_size(px(12.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(pal.secondary))
                        .child(last_group.to_string())
                        .into_any_element(),
                );
                first_group = false;
            }
            let recording = self.recording == Some(*action);
            let action = *action;
            rows.push(
                div()
                    .id(hover_element_id("keybind-row", action_idx))
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(48.))
                    .mb(px(4.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .hover(|s| s.bg(rgb(pal.input_bg)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                            // Clicking another row cancels recording.
                            if this.recording.is_some() && this.recording != Some(action) {
                                this.recording = None;
                                this.keybind_msg = String::new();
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .text_color(rgb(pal.text))
                            .child(action.label().to_string()),
                    )
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .bg(rgb(pal.input_bg))
                            .font_family(mono_font())
                            .text_size(px(12.))
                            .text_color(rgb(if recording { pal.accent } else { pal.secondary }))
                            .child(if recording {
                                "按下新组合键…（Esc 取消）".to_string()
                            } else {
                                self.settings.keybindings.primary_display(action)
                            }),
                    )
                    .child(
                        div()
                            .id(hover_element_id("keybind-edit", action_idx))
                            .ml(px(12.))
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(pal.secondary))
                            .cursor(CursorStyle::PointingHand)
                            .hover(|s| s.bg(rgb(pal.input_bg)).text_color(rgb(pal.text)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                                    // Don't let the row handler cancel what
                                    // this click just started; switching rows
                                    // replaces the previous recording.
                                    cx.stop_propagation();
                                    this.recording = Some(action);
                                    this.keybind_msg = String::new();
                                    cx.notify();
                                }),
                            )
                            .child("修改"),
                    )
                    .into_any_element(),
            );
        }
        self.modal_card(
            pal,
            600.,
            "快捷键",
            div()
                .child(
                    div()
                        .mt(px(16.))
                        .h(px(36.))
                        .px(px(12.))
                        .rounded(px(10.))
                        .bg(rgb(pal.input_bg))
                        .flex()
                        .items_center()
                        .text_size(px(13.))
                        .text_color(rgb(if self.keybind_search.is_empty() {
                            pal.tertiary
                        } else {
                            pal.text
                        }))
                        .child(if self.keybind_search.is_empty() {
                            "搜索快捷键…".to_string()
                        } else {
                            self.keybind_search.clone()
                        }),
                )
                .when(!self.keybind_msg.is_empty(), |d| {
                    d.child(
                        div()
                            .pt(px(10.))
                            .px(px(12.))
                            .text_size(px(12.))
                            .text_color(rgb(pal.error))
                            .child(self.keybind_msg.clone()),
                    )
                })
                .child(
                    div()
                        .id("keybind-list")
                        .mt(px(12.))
                        .max_h(px((self.viewport_h - 300.).clamp(240., 440.)))
                        .pr(px(4.))
                        .overflow_y_scroll()
                        .track_scroll(&self.keybind_scroll)
                        .flex()
                        .flex_col()
                        .when(rows.is_empty(), |d| {
                            d.child(
                                div()
                                    .py(px(24.))
                                    .flex()
                                    .justify_center()
                                    .text_size(px(13.))
                                    .text_color(rgb(pal.tertiary))
                                    .child("无匹配快捷键"),
                            )
                        })
                        .children(rows),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap(px(10.))
                        .mt(px(20.))
                        .pt(px(16.))
                        .border_t_1()
                        .border_color(rgb(pal.border))
                        .child(self.dialog_btn("恢复默认", pal, false, cx, |this, _w, cx| {
                            this.recording = None;
                            this.keybind_msg = String::new();
                            this.settings.keybindings.reset_defaults();
                            this.persist_settings();
                            cx.notify();
                        }))
                        .child(self.dialog_btn("关闭", pal, true, cx, |this, _w, cx| {
                            this.keybind_open = false;
                            this.recording = None;
                            cx.notify();
                        })),
                ),
        )
    }

    fn render_update(&self, pal: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, body_text, show_download, show_install) = match &self.update_ui {
            UpdateUi::Idle => ("检查更新", String::new(), false, false),
            UpdateUi::Checking => ("检查更新", "正在检查…".into(), false, false),
            UpdateUi::Latest => (
                "已是最新版本",
                format!("当前 v{} 已是最新。", update::CURRENT_VERSION),
                false,
                false,
            ),
            UpdateUi::Available(m) => (
                "发现新版本",
                format!(
                    "v{} → v{}\n\n{}",
                    update::CURRENT_VERSION,
                    m.version,
                    m.notes
                ),
                true,
                false,
            ),
            UpdateUi::Downloading { downloaded, total } => (
                "正在下载",
                match total {
                    Some(t) if *t > 0 => format!(
                        "{} / {}（{}%）",
                        update::format_bytes(*downloaded),
                        update::format_bytes(*t),
                        downloaded * 100 / t
                    ),
                    _ => update::format_bytes(*downloaded),
                },
                false,
                false,
            ),
            UpdateUi::Downloaded(_) => (
                "下载完成",
                "安装包已下载，点「立即安装」启动安装。".into(),
                false,
                true,
            ),
            UpdateUi::Failed(e) => ("更新失败", e.clone(), false, false),
        };
        // Failure actions: with a manifest (download/install failed)
        // offer retry + browser download + copy URL; without one
        // (check failed) offer re-check.
        let failed_url = match &self.update_ui {
            UpdateUi::Failed(_) => self
                .update_manifest
                .as_ref()
                .map(|m| m.download_url.clone()),
            _ => None,
        };
        let show_recheck = matches!(self.update_ui, UpdateUi::Failed(_)) && failed_url.is_none();
        self.modal_card(
            pal,
            440.,
            title,
            div()
                .child(
                    div()
                        .id("update-notes")
                        .mt(px(12.))
                        .max_h(px(320.))
                        .overflow_y_scroll()
                        .track_scroll(&self.update_scroll)
                        .text_size(px(13.))
                        .line_height(px(22.))
                        .text_color(rgb(pal.secondary))
                        .child(body_text),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_end()
                        .gap(px(10.))
                        .mt(px(20.))
                        .pt(px(16.))
                        .border_t_1()
                        .border_color(rgb(pal.border))
                        .child(self.dialog_btn("稍后", pal, false, cx, |this, _w, cx| {
                            this.update_open = false;
                            cx.notify();
                        }))
                        .when_some(failed_url.clone(), |d, url| {
                            let copy_url = url.clone();
                            d.child(self.dialog_btn(
                                "复制地址",
                                pal,
                                false,
                                cx,
                                move |this, _w, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_url.clone(),
                                    ));
                                    this.status_msg = "下载地址已复制".into();
                                    cx.notify();
                                },
                            ))
                            .child(self.dialog_btn(
                                "浏览器下载",
                                pal,
                                false,
                                cx,
                                move |this, _w, cx| {
                                    if let Err(e) = update::open_download_url(&url) {
                                        this.update_ui = UpdateUi::Failed(e);
                                    }
                                    cx.notify();
                                },
                            ))
                            .child(self.dialog_btn(
                                "重试下载",
                                pal,
                                true,
                                cx,
                                |this, _w, cx| {
                                    this.download_update(cx);
                                },
                            ))
                        })
                        .when(show_recheck, |d| {
                            d.child(self.dialog_btn(
                                "重新检查",
                                pal,
                                true,
                                cx,
                                |this, _w, cx| {
                                    this.check_update(true, cx);
                                },
                            ))
                        })
                        .when(show_download, |d| {
                            d.child(self.dialog_btn(
                                "下载更新",
                                pal,
                                true,
                                cx,
                                |this, _w, cx| {
                                    this.download_update(cx);
                                },
                            ))
                        })
                        .when(show_install, |d| {
                            d.child(self.dialog_btn(
                                "立即安装",
                                pal,
                                true,
                                cx,
                                |this, _w, cx| {
                                    if let UpdateUi::Downloaded(path) = &this.update_ui {
                                        let path = path.clone();
                                        match update::open_installer(&path) {
                                            Ok(()) => this.update_open = false,
                                            Err(e) => this.update_ui = UpdateUi::Failed(e),
                                        }
                                        cx.notify();
                                    }
                                },
                            ))
                        }),
                ),
        )
    }

    fn render_markdown(&mut self, pal: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        // Content may have shrunk or the pane grown since the last
        // scroll; never render scrolled past the content bottom.
        self.clamp_md_scroll();
        let blocks = self.md_blocks.clone();
        let width = self.md_preview_width();
        let inline_div = |inlines: &[markdown::Inline], size: f32, pal: Palette| {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .children(inlines.iter().map(|i| {
                    let (text, bold, color, bg) = match i {
                        markdown::Inline::Text(t) => (t.clone(), false, pal.text, None),
                        markdown::Inline::Bold(t) => (t.clone(), true, pal.text, None),
                        markdown::Inline::Italic(t) => (t.clone(), false, pal.text, None),
                        markdown::Inline::Strike(t) => (t.clone(), false, pal.secondary, None),
                        markdown::Inline::Code(t) => {
                            (t.clone(), false, pal.text, Some(pal.code_bg))
                        }
                        markdown::Inline::Link { text, .. } => {
                            (text.clone(), false, pal.accent, None)
                        }
                    };
                    div()
                        .text_size(px(size))
                        .line_height(px(size * 1.65))
                        .text_color(rgb(color))
                        .when(bold, |d| d.font_weight(gpui::FontWeight::BOLD))
                        .when_some(bg, |d, c| d.bg(rgb(c)).rounded(px(4.)).px(px(4.)))
                        .child(text)
                }))
        };
        let mut items: Vec<gpui::Div> = Vec::new();
        let mut ordered_counter = 0usize;
        for block in &blocks {
            match block {
                markdown::Block::Heading { level, text } => {
                    ordered_counter = 0;
                    let size = match level {
                        1 => 28.0,
                        2 => 22.0,
                        3 => 18.0,
                        _ => 16.0,
                    };
                    items.push(
                        div()
                            .pt(px(18.))
                            .pb(px(6.))
                            .text_size(px(size))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(pal.text))
                            .child(text.clone()),
                    );
                }
                markdown::Block::Paragraph(inlines) => {
                    ordered_counter = 0;
                    items.push(div().py(px(5.)).child(inline_div(inlines, 15.0, pal)));
                }
                markdown::Block::CodeBlock(code) => {
                    ordered_counter = 0;
                    items.push(
                        div()
                            .my(px(8.))
                            .p(px(16.))
                            .rounded(px(8.))
                            .bg(rgb(pal.code_bg))
                            .font_family(mono_font())
                            .text_size(px(13.5))
                            .line_height(px(13.5 * 1.5))
                            .text_color(rgb(pal.text))
                            .child(code.clone()),
                    );
                }
                markdown::Block::Quote(inlines) => {
                    ordered_counter = 0;
                    items.push(
                        div()
                            .my(px(8.))
                            .pl(px(14.))
                            .border_l_2()
                            .border_color(rgb(pal.border))
                            .child(inline_div(inlines, 15.0, pal)),
                    );
                }
                markdown::Block::List { items: list } => {
                    for (depth, ordered, inlines) in list {
                        let marker = if *ordered {
                            ordered_counter += 1;
                            format!("{ordered_counter}. ")
                        } else {
                            "• ".to_string()
                        };
                        items.push(
                            div()
                                .flex()
                                .flex_row()
                                .py(px(2.))
                                .pl(px(24.0 * (*depth as f32 + 1.0)))
                                .child(
                                    div()
                                        .text_size(px(15.))
                                        .text_color(rgb(pal.secondary))
                                        .child(marker),
                                )
                                .child(inline_div(inlines, 15.0, pal)),
                        );
                    }
                }
                markdown::Block::Table { headers, rows } => {
                    ordered_counter = 0;
                    let cols = headers.len().max(1);
                    let col_w = width / cols as f32;
                    let mut table = div()
                        .my(px(10.))
                        .flex()
                        .flex_col()
                        .border_1()
                        .border_color(rgb(pal.border))
                        .rounded(px(8.));
                    table = table.child(div().flex().flex_row().bg(rgb(pal.chrome)).children(
                        headers.iter().map(|h| {
                            div()
                                .w(px(col_w))
                                .px(px(12.))
                                .py(px(8.))
                                .text_size(px(14.))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(rgb(pal.text))
                                .child(h.clone())
                        }),
                    ));
                    for row in rows {
                        table = table.child(
                            div()
                                .flex()
                                .flex_row()
                                .border_t_1()
                                .border_color(rgb(pal.border))
                                .children(row.iter().map(|c| {
                                    div()
                                        .w(px(col_w))
                                        .px(px(12.))
                                        .py(px(8.))
                                        .text_size(px(14.))
                                        .text_color(rgb(pal.text))
                                        .child(c.clone())
                                })),
                        );
                    }
                    items.push(table);
                }
                markdown::Block::Rule => {
                    ordered_counter = 0;
                    items.push(div().my(px(16.)).h(px(1.)).bg(rgb(pal.border)));
                }
            }
        }
        div()
            .relative()
            .flex_1()
            .overflow_hidden()
            .bg(rgb(pal.bg))
            .font_family(ui_font())
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _w, cx| {
                let dy = match event.delta {
                    ScrollDelta::Pixels(p) => f32::from(p.y) as f64,
                    ScrollDelta::Lines(p) => p.y as f64 * 60.0,
                };
                // Same calibrated limit in Preview and Split: content
                // bottom at the viewport bottom, no blank overscroll.
                this.md_scroll = (this.md_scroll - dy).clamp(0.0, this.md_max_scroll());
                this.sync_editor_scroll_from_md();
                cx.notify();
            }))
            .child(
                canvas(|_, _, _| (), {
                    let entity = cx.entity();
                    move |bounds, _, _, cx| {
                        entity.update(cx, |this, _| {
                            this.md_viewport_w = f32::from(bounds.size.width);
                            this.md_viewport_h = f32::from(bounds.size.height);
                        });
                    }
                })
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(px(-(self.md_scroll as f32)))
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .w(px(width))
                            .py(px(24.))
                            .flex()
                            .flex_col()
                            .children(items),
                    ),
            )
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fs = self.font_size();
        let lh = self.line_height();
        // Measure monospace advance once per frame from the text system.
        let style = window.text_style();
        let probe: SharedString = "MMMMMMMMMM".into();
        let run = TextRun {
            len: probe.len(),
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        self.char_w = f32::from(
            window
                .text_system()
                .shape_line(probe, px(fs), &[run], None)
                .width(),
        ) / 10.0;

        let total = self.line_count();
        let first = (self.scroll_y / lh as f64) as usize;
        let frac = (self.scroll_y % lh as f64) as f32;
        let visible_count = (self.viewport_h / lh) as usize + 2;
        let (sel_start, sel_end) = self.selection();
        let gutter_w = self.gutter_width();
        let query_chars = self.find_query.chars().count();

        let pal = self.pal();
        let lang = self
            .path
            .as_ref()
            .and_then(|p| highlight::Language::from_path(p));
        let show_numbers = self.settings.show_line_numbers;
        let mut rows = Vec::new();
        for line in first..(first + visible_count).min(total) {
            // Super-long lines: decode only a byte window around scroll_x.
            let byte_len = self
                .doc
                .as_ref()
                .and_then(|d| d.line_byte_len(line))
                .unwrap_or(0);
            let mut text = if byte_len > 8192 {
                let start_byte =
                    ((self.scroll_x / self.char_w.max(1.0)) as usize).saturating_mul(1);
                self.doc
                    .as_ref()
                    .and_then(|d| d.line_text_range(line, start_byte.saturating_sub(1024), 6144))
                    .unwrap_or_default()
            } else {
                self.line_text(line)
            };
            let window_offset_chars = if byte_len > 8192 {
                // Approximate: bytes before window / avg bytes per char is
                // unknowable cheaply; ASCII logs (the common case) are exact.
                ((self.scroll_x / self.char_w.max(1.0)) as usize).saturating_sub(1024)
            } else {
                0
            };
            if line == self.head.0 && byte_len <= 8192 {
                if let Some(marked) = &self.marked {
                    let byte = text
                        .char_indices()
                        .nth(self.head.1)
                        .map(|(i, _)| i)
                        .unwrap_or(text.len());
                    text.insert_str(byte, marked);
                }
            }
            let total_chars = text.chars().count() + window_offset_chars;
            let win = line_window(total_chars, self.scroll_x, self.char_w);
            let local_win = (
                win.0.saturating_sub(window_offset_chars),
                win.1
                    .saturating_sub(window_offset_chars)
                    .max(win.0.saturating_sub(window_offset_chars) + 1),
            );
            let sel = if sel_start != sel_end && line >= sel_start.0 && line <= sel_end.0 {
                let s = if line == sel_start.0 { sel_start.1 } else { 0 };
                let e = if line == sel_end.0 {
                    sel_end.1
                } else {
                    total_chars
                };
                Some((
                    s.saturating_sub(window_offset_chars),
                    e.saturating_sub(window_offset_chars),
                ))
            } else {
                None
            };
            let mut hits = Vec::new();
            if query_chars > 0 {
                let lo = self.find_hits.partition_point(|h| h.line < line);
                for (i, hit) in self.find_hits.iter().enumerate().skip(lo) {
                    if hit.line > line {
                        break;
                    }
                    if let Some(doc) = &self.doc {
                        let pos = doc.line_col_of_offset(hit.byte_offset);
                        hits.push((
                            pos.1.saturating_sub(window_offset_chars),
                            pos.1.saturating_sub(window_offset_chars) + query_chars,
                            i == self.find_current,
                        ));
                    }
                }
            }
            let syntax: Vec<(usize, usize, u32)> = match lang {
                Some(l) => {
                    // Byte ranges -> char ranges for the visible text.
                    let byte_to_char: Vec<usize> = {
                        let mut v = vec![0usize; text.len() + 1];
                        let mut ci = 0usize;
                        for (bi, _) in text.char_indices() {
                            v[bi] = ci;
                            ci += 1;
                        }
                        v[text.len()] = ci;
                        // Fill gaps (continuation bytes) with last char index.
                        let mut last = 0;
                        for x in v.iter_mut() {
                            if *x == 0 && last != 0 {
                                *x = last;
                            } else {
                                last = *x;
                            }
                        }
                        v
                    };
                    l.spans(&text)
                        .into_iter()
                        .map(|(r, kind)| {
                            (
                                byte_to_char[r.start.min(text.len())],
                                byte_to_char[r.end.min(text.len())],
                                highlight::color(kind, self.dark),
                            )
                        })
                        .collect()
                }
                None => Vec::new(),
            };
            let segments = line_segments(&text, local_win, sel, &hits, &syntax, pal);
            let is_cursor = line == self.head.0;
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .h(px(lh))
                    .flex_shrink_0()
                    .when(is_cursor, |d| d.bg(rgb(pal.current_line)))
                    .when(show_numbers, |d| {
                        d.child(
                            div()
                                .w(px(gutter_w))
                                .flex_shrink_0()
                                .pr(px(12.))
                                .text_right()
                                .text_size(px(12.))
                                .text_color(rgb(if is_cursor {
                                    pal.secondary
                                } else {
                                    pal.tertiary
                                }))
                                .child(format!("{}", line + 1)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .pl(px(TEXT_LEFT_PAD
                                - (win.0 as f32 * self.char_w - self.scroll_x).max(0.0)))
                            .whitespace_nowrap()
                            .children(segments.into_iter().map(|(s, bg, fg)| {
                                div()
                                    .when_some(bg, |d, c| d.bg(rgb(c)))
                                    .when_some(fg, |d, c| d.text_color(rgb(c)))
                                    .child(s)
                            })),
                    ),
            );
        }

        let dirty = self.doc.as_ref().is_some_and(|d| d.is_dirty());
        let encoding = self
            .doc
            .as_ref()
            .map(|d| d.encoding_name().to_string())
            .unwrap_or_else(|| "UTF-8".into());

        let (thumb_top, thumb_h) = self.scrollbar_geometry();
        let entity = cx.entity();
        let kb = &self.settings.keybindings;
        let hint = |a: KbAction| kb.primary_display(a);
        // Menu definitions: (title, [(label, hint, menu_action_id)])
        type MenuItems = Vec<(String, String, &'static str)>;
        let menus: Vec<(&str, MenuItems)> = vec![
            (
                "文件",
                vec![
                    ("新建标签".into(), hint(KbAction::NewTab), "new_tab"),
                    ("打开文件…".into(), hint(KbAction::Open), "open"),
                    ("保存".into(), hint(KbAction::Save), "save"),
                    ("另存为…".into(), String::new(), "save_as"),
                    ("另存为 UTF-8…".into(), String::new(), "save_as_utf8"),
                    ("另存为 GB18030…".into(), String::new(), "save_as_gb18030"),
                    ("另存为 UTF-16LE…".into(), String::new(), "save_as_utf16le"),
                    ("关闭标签".into(), hint(KbAction::CloseTab), "close_tab"),
                ],
            ),
            (
                "编辑",
                vec![
                    ("撤销".into(), hint(KbAction::Undo), "undo"),
                    ("重做".into(), hint(KbAction::Redo), "redo"),
                    ("剪切".into(), shortcut_hint("X"), "cut"),
                    ("复制".into(), shortcut_hint("C"), "copy"),
                    ("粘贴".into(), shortcut_hint("V"), "paste"),
                    ("全选".into(), hint(KbAction::SelectAll), "select_all"),
                    ("查找".into(), hint(KbAction::Find), "find"),
                    ("查找替换".into(), hint(KbAction::Replace), "replace"),
                ],
            ),
            (
                "视图",
                vec![
                    (
                        format!("Markdown 视图：{}", self.md_mode.label()),
                        hint(KbAction::ToggleMarkdown),
                        "toggle_md",
                    ),
                    (
                        if self.tail {
                            "✓ 日志尾随".into()
                        } else {
                            "日志尾随".into()
                        },
                        hint(KbAction::ToggleTail),
                        "toggle_tail",
                    ),
                    (
                        if self.settings.show_line_numbers {
                            "✓ 行号".into()
                        } else {
                            "行号".into()
                        },
                        String::new(),
                        "toggle_numbers",
                    ),
                    (
                        if self.dark {
                            "✓ 深色模式".into()
                        } else {
                            "深色模式".into()
                        },
                        String::new(),
                        "toggle_dark",
                    ),
                    ("放大字号".into(), hint(KbAction::ZoomIn), "zoom_in"),
                    ("缩小字号".into(), hint(KbAction::ZoomOut), "zoom_out"),
                    ("恢复字号".into(), hint(KbAction::ZoomReset), "zoom_reset"),
                ],
            ),
            (
                "帮助",
                vec![
                    ("快捷键".into(), String::new(), "keybindings"),
                    ("检查更新".into(), String::new(), "check_update"),
                    ("关于 TxtLens".into(), String::new(), "about"),
                ],
            ),
        ];
        let menu_open = self.menu_open;
        let is_empty = self.doc.is_none() && self.untitled.is_none();
        let recent_items: Vec<(String, String, PathBuf, bool)> = self
            .recent
            .iter()
            .take(6)
            .map(|r| {
                let name = r
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| r.path.display().to_string());
                (
                    name,
                    r.path.display().to_string(),
                    r.path.clone(),
                    r.path.exists(),
                )
            })
            .collect();
        let tab_items: Vec<(String, bool)> =
            (0..self.tabs.len()).map(|i| self.tab_label(i)).collect();
        let active = self.active;

        div()
            .flex().flex_col().size_full()
            .bg(rgb(pal.bg))
            .key_context("Editor")
            .track_focus(&self.focus_handle(cx))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::line_home))
            .on_action(cx.listener(Self::line_end))
            .on_action(cx.listener(Self::doc_home))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_prev))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::new_tab_action))
            .on_action(cx.listener(Self::close_tab_action))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(cx.listener(Self::replace_action))
            .on_action(cx.listener(Self::toggle_markdown))
            .on_action(cx.listener(Self::toggle_tail))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::zoom_reset))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key_down(event, window, cx);
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _window, cx| {
                for p in paths.paths() {
                    this.open_in_tab(p.clone(), cx);
                }
            }))
            // Menu bar with dropdowns.
            .child(
                div().relative().flex().flex_row().items_center().h(px(30.)).px(px(6.))
                    .bg(rgb(pal.chrome)).border_b_1().border_color(rgb(pal.border))
                    .font_family(ui_font())
                    .children(menus.into_iter().enumerate().map(|(mi, (title, items))| {
                        div().id(hover_element_id("menu", mi)).relative()
                            // Only the open menu watches for outside clicks;
                            // attaching to every menu would let a sibling
                            // wrapper close-then-reopen on title clicks.
                            // No stop_propagation: the click passes through
                            // to the editor / other title / menu item.
                            .when(menu_open == Some(mi), |d| {
                                d.on_mouse_down_out(cx.listener(
                                    |this, _e: &MouseDownEvent, _w, cx| {
                                        this.menu_open =
                                            close_menu_on_outside_click(this.menu_open);
                                        cx.notify();
                                    },
                                ))
                            })
                            .child(
                                div().id(hover_element_id("menu-title", mi)).px(px(10.)).py(px(4.)).rounded(px(5.))
                                    .text_size(px(13.)).text_color(rgb(pal.secondary))
                                    .when(menu_open == Some(mi), |d| d.bg(rgb(pal.input_bg)).text_color(rgb(pal.text)))
                                    .hover(|s| s.bg(rgb(pal.input_bg)).text_color(rgb(pal.text)))
                                    .cursor(CursorStyle::PointingHand)
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                                        this.menu_open = toggle_menu(this.menu_open, mi);
                                        cx.notify();
                                    }))
                                    .child(title),
                            )
                            .when(menu_open == Some(mi), |d| d.child(deferred(
                                div().absolute().top(px(28.)).left_0().w(px(240.)).p(px(4.))
                                    .rounded(px(8.)).bg(rgb(pal.card)).border_1()
                                    .border_color(rgb(pal.border)).shadow_lg()
                                    .children(items.into_iter().enumerate().map(|(ii, (label, hint_text, action_id))| {
                                        div().id(hover_element_id("menu-item", mi * 16 + ii)).flex().flex_row().items_center().h(px(28.))
                                            .px(px(10.)).rounded(px(5.))
                                            .hover(|s| s.bg(rgb(pal.input_bg)))
                                            .cursor(CursorStyle::PointingHand)
                                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _e: &MouseDownEvent, window, cx| {
                                                this.menu_open = None;
                                                this.menu_action(action_id, window, cx);
                                            }))
                                            .child(div().flex_1().text_size(px(13.)).text_color(rgb(pal.text)).child(label))
                                            .child(div().text_size(px(12.)).text_color(rgb(pal.tertiary)).child(hint_text))
                                    })) ).with_priority(10)))
                    }))
                    .child(div().ml_auto().pr(px(8.)).text_size(px(12.)).text_color(rgb(pal.tertiary))
                        .child(format!("TxtLens v{}", update::CURRENT_VERSION))),
            )
            // Tab bar.
            .child(
                div().flex().flex_row().items_center().h(px(32.)).px(px(8.)).gap(px(4.))
                    .bg(rgb(pal.chrome)).border_b_1().border_color(rgb(pal.border))
                    .font_family(ui_font()).overflow_hidden()
                    .children(tab_items.into_iter().enumerate().map(|(i, (label, tab_dirty))| {
                        div().id(hover_element_id("tab", i)).flex().flex_row().items_center().gap(px(6.))
                            .px(px(12.)).py(px(4.)).rounded(px(8.))
                            .when(i == active, |d| d.bg(rgb(pal.tab_active)))
                            .hover(|s| s.bg(rgb(pal.input_bg)))
                            .cursor(CursorStyle::PointingHand)
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                                this.switch_tab(i, cx);
                            }))
                            .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                                this.request_close_tab(i, cx);
                            }))
                            .child(div().text_size(px(13.))
                                .text_color(rgb(if i == active { pal.text } else { pal.secondary }))
                                .child(if tab_dirty { format!("● {label}") } else { label }))
                            .child(
                                div().id(hover_element_id("tab-close", i)).text_size(px(12.)).text_color(rgb(pal.tertiary))
                                    .hover(|s| s.text_color(rgb(pal.text)))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                                        cx.stop_propagation();
                                        this.request_close_tab(i, cx);
                                    }))
                                    .child("×"),
                            )
                    }))
                    .child(
                        div().id(hover_element_id("new-tab", 0)).px(px(8.)).py(px(4.)).rounded(px(8.))
                            .text_size(px(15.)).text_color(rgb(pal.secondary))
                            .hover(|s| s.bg(rgb(pal.input_bg)))
                            .cursor(CursorStyle::PointingHand)
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                                this.new_tab(cx);
                            }))
                            .child("+"),
                    )
                    .when(MdMode::buttons_visible(self.path.as_deref()), |d| {
                        d.child(
                            div().ml_auto().flex().flex_row().items_center()
                                .p(px(2.)).rounded(px(8.)).bg(rgb(pal.input_bg))
                                .children([MdMode::Edit, MdMode::Split, MdMode::Preview].into_iter().map(|mode| {
                                    let selected = self.md_mode == mode;
                                    div().id(hover_element_id("md-mode", mode as usize)).px(px(10.)).py(px(3.)).rounded(px(6.))
                                        .text_size(px(12.))
                                        .text_color(rgb(if selected { pal.text } else { pal.secondary }))
                                        .when(selected, |d| d.bg(rgb(pal.card)).shadow_sm())
                                        .hover(|s| s.text_color(rgb(pal.text)))
                                        .cursor(CursorStyle::PointingHand)
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                                            this.set_md_mode(mode, cx);
                                        }))
                                        .child(mode.label())
                                })),
                        )
                    }),
            )
            // Body: empty state / markdown preview / editor.
            .child(if is_empty {
                self.render_empty_state(pal, recent_items, cx).into_any_element()
            } else if self.md_mode == MdMode::Preview {
                self.render_markdown(pal, cx).into_any_element()
            } else if self.md_mode == MdMode::Split {
                div().flex().flex_row().flex_1().overflow_hidden()
                    .child(div().flex().flex_1().overflow_hidden().child(
                        self.render_editor(pal, rows, frac, thumb_top, thumb_h, entity.clone(), cx),
                    ))
                    .child(div().w(px(1.)).bg(rgb(pal.border)))
                    .child(div().flex().flex_1().overflow_hidden().child(
                        self.render_markdown(pal, cx),
                    ))
                    .into_any_element()
            } else {
                self.render_editor(pal, rows, frac, thumb_top, thumb_h, entity.clone(), cx)
                    .into_any_element()
            })
            // Status bar.
            .child(
                div().flex().flex_row().items_center().h(px(24.)).px(px(12.))
                    .bg(rgb(pal.chrome)).border_t_1().border_color(rgb(pal.border))
                    .font_family(ui_font()).text_size(px(12.)).text_color(rgb(pal.secondary))
                    .child(if self.marked.is_some() {
                        "输入法组字中…".to_string()
                    } else if self.md_mode == MdMode::Preview {
                        format!("👁 Markdown 预览 · {} 切换视图", shortcut_hint("Shift+V"))
                    } else if self.md_mode == MdMode::Split {
                        format!("◧ Markdown 分屏 · {} 切换视图", shortcut_hint("Shift+V"))
                    } else if dirty {
                        "● 未保存".to_string()
                    } else {
                        self.status_msg.clone()
                    })
                    .when(self.tail, |d| d.child(
                        div().ml(px(12.)).text_color(rgb(pal.accent))
                            .child(if self.tail_paused { "尾随（已暂停）" } else { "尾随中" }),
                    ))
                    .child(div().ml_auto().child(format!(
                        "第 {} 行，第 {} 列 · 共 {} 行    {}",
                        self.head.0 + 1, self.head.1 + 1, total, encoding
                    ))),
            )
            // Modals.
            .when(self.confirm_close.is_some(), |d| d.child(self.render_confirm_close(pal, cx)))
            .when(self.about_open, |d| d.child(self.render_about(pal, cx)))
            .when(self.keybind_open, |d| d.child(self.render_keybindings(pal, cx)))
            .when(self.update_open, |d| d.child(self.render_update(pal, cx)))
    }
}

fn main() {
    install_panic_hook();
    log_line("txtlens-gpui started");
    let initial_paths: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    application().run(move |cx: &mut App| {
        // Fixed keys only; customizable actions go through on_key_down +
        // the keybindings table so user rebinding takes effect.
        cx.bind_keys([
            KeyBinding::new("backspace", Backspace, None),
            KeyBinding::new("delete", Delete, None),
            KeyBinding::new("left", Left, None),
            KeyBinding::new("right", Right, None),
            KeyBinding::new("up", Up, None),
            KeyBinding::new("down", Down, None),
            KeyBinding::new("pageup", PageUp, None),
            KeyBinding::new("pagedown", PageDown, None),
            KeyBinding::new("home", LineHome, None),
            KeyBinding::new("end", LineEnd, None),
            KeyBinding::new("shift-left", SelectLeft, None),
            KeyBinding::new("shift-right", SelectRight, None),
            KeyBinding::new("shift-up", SelectUp, None),
            KeyBinding::new("shift-down", SelectDown, None),
            KeyBinding::new("shift-home", SelectHome, None),
            KeyBinding::new("shift-end", SelectEnd, None),
            KeyBinding::new("shift-pageup", SelectPageUp, None),
            KeyBinding::new("shift-pagedown", SelectPageDown, None),
            KeyBinding::new("enter", Enter, None),
            KeyBinding::new("ctrl-g", FindNext, None),
            KeyBinding::new("shift-ctrl-g", FindPrev, None),
            KeyBinding::new("shift-enter", FindPrev, None),
            KeyBinding::new("escape", Escape, None),
            KeyBinding::new("ctrl-c", Copy, None),
            KeyBinding::new("cmd-c", Copy, None),
            KeyBinding::new("ctrl-x", Cut, None),
            KeyBinding::new("cmd-x", Cut, None),
            KeyBinding::new("ctrl-v", Paste, None),
            KeyBinding::new("cmd-v", Paste, None),
            KeyBinding::new("ctrl-q", Quit, None),
            KeyBinding::new("cmd-q", Quit, None),
        ]);

        let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("TxtLens".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                let settings = prefs::load_settings();
                let system_dark = matches!(
                    window.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                );
                let dark = settings.dark.unwrap_or(system_dark);
                cx.new(|cx| {
                    let mut editor = Editor {
                        focus_handle: cx.focus_handle(),
                        doc: None,
                        path: None,
                        status_msg: String::new(),
                        scroll_y: 0.0,
                        viewport_h: 600.0,
                        viewport_w: 1100.0,
                        anchor: (0, 0),
                        head: (0, 0),
                        goal_col: 0,
                        drag_mode: DragMode::None,
                        scrollbar_grab: 0.0,
                        marked: None,
                        caret_visible: true,
                        char_w: DEFAULT_FONT_SIZE * 0.55,
                        find_open: false,
                        find_query: String::new(),
                        find_hits: Vec::new(),
                        find_current: 0,
                        caret_bounds: Rc::new(Cell::new(Bounds::default())),
                        dialog_open: false,
                        tabs: vec![TabState::empty()],
                        active: 0,
                        untitled: None,
                        untitled_counter: 0,
                        settings,
                        dark,
                        recent: prefs::load_recent(),
                        menu_open: None,
                        confirm_close: None,
                        quit_pending: false,
                        replace_open: false,
                        replace_query: String::new(),
                        find_focus_replace: false,
                        md_mode: MdMode::Edit,
                        md_blocks: Vec::new(),
                        md_scroll: 0.0,
                        md_viewport_w: 1100.0,
                        md_viewport_h: 600.0,
                        tail: false,
                        tail_paused: false,
                        tail_stamp: None,
                        scroll_x: 0.0,
                        update_ui: UpdateUi::Idle,
                        update_manifest: None,
                        update_open: false,
                        about_open: false,
                        keybind_open: false,
                        keybind_search: String::new(),
                        recording: None,
                        keybind_msg: String::new(),
                        keybind_scroll: ScrollHandle::new(),
                        update_scroll: ScrollHandle::new(),
                    };
                    for path in &initial_paths {
                        // open_in_tab needs Context; do the first inline,
                        // rest via a deferred spawn below is overkill:
                        // open sequentially reusing tab logic manually.
                        match Document::open(path) {
                            Ok(doc) => {
                                editor.record_recent(path.clone());
                                let md = Editor::is_markdown_path(path);
                                if editor.doc.is_none() && editor.untitled.is_none() {
                                    editor.doc = Some(doc);
                                    editor.path = Some(path.clone());
                                    editor.md_mode = MdMode::from_is_markdown(md);
                                    if md {
                                        editor.rebuild_md();
                                    }
                                } else {
                                    let cur = editor.take_active();
                                    editor.tabs[editor.active] = cur;
                                    let mut t = TabState::empty();
                                    t.doc = Some(doc);
                                    t.path = Some(path.clone());
                                    t.md_mode = MdMode::from_is_markdown(md);
                                    editor.tabs.push(t);
                                    editor.active = editor.tabs.len() - 1;
                                    let t = std::mem::replace(
                                        &mut editor.tabs[editor.active],
                                        TabState::empty(),
                                    );
                                    editor.load_tab(t);
                                }
                            }
                            Err(e) => editor.status_msg = format!("打开失败：{e}"),
                        }
                    }
                    // Caret blink (only repaints; ~2fps, negligible CPU).
                    cx.spawn(async move |this, cx| loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(530))
                            .await;
                        let _ = this.update(cx, |this: &mut Editor, cx| {
                            this.caret_visible = !this.caret_visible;
                            cx.notify();
                        });
                    })
                    .detach();
                    // Log tail poll.
                    cx.spawn(async move |this, cx| loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(500))
                            .await;
                        let _ = this.update(cx, |this: &mut Editor, cx| this.tail_tick(cx));
                    })
                    .detach();
                    // Daily auto update check (silent unless new version).
                    let state = update::load_state();
                    if update::should_auto_check(&state, update::now_unix()) {
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let result = update::fetch_manifest(&update::manifest_url());
                            let mut state = update::load_state();
                            state.last_check_unix = Some(update::now_unix());
                            let _ = update::save_state(&state);
                            let _ = tx.send(result);
                        });
                        cx.spawn(async move |this, cx| {
                            let result = loop {
                                match rx.try_recv() {
                                    Ok(r) => break r,
                                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                                        cx.background_executor()
                                            .timer(std::time::Duration::from_millis(200))
                                            .await;
                                    }
                                    Err(_) => break Err("check thread exited".to_string()),
                                }
                            };
                            if let Ok(m) = result {
                                let state = update::load_state();
                                if update::should_prompt(&m, update::CURRENT_VERSION, &state, false)
                                {
                                    let _ = this.update(cx, |this: &mut Editor, cx| {
                                        this.update_manifest = Some(m.clone());
                                        this.update_ui = UpdateUi::Available(m);
                                        this.update_open = true;
                                        cx.notify();
                                    });
                                }
                            }
                        })
                        .detach();
                    }
                    editor
                })
            },
        );
        cx.spawn(async move |cx| {
            let window = opened.await?;
            window.update(cx, |view, window, cx| {
                window.focus(&view.focus_handle(cx), cx);
                cx.activate(true);
            })?;
            Ok::<_, anyhow::Error>(())
        })
        .detach_and_log_err(cx);
    });
}

#[cfg(test)]
mod tests {
    use super::{
        close_menu_on_outside_click, escape_outcome, hover_element_id, md_content_height,
        md_max_scroll, mod_key, mono_font, next_drag_mode, proportional_scroll, shortcut_hint,
        toggle_menu, ui_font, DragMode, EscapeOutcome, MdMode,
    };
    use crate::markdown::{Block, Inline};

    #[test]
    fn split_scroll_sync_is_proportional_and_clamped() {
        // Editor halfway -> preview halfway (both directions).
        assert_eq!(proportional_scroll(500.0, 1000.0, 2000.0), 1000.0);
        assert_eq!(proportional_scroll(1000.0, 2000.0, 1000.0), 500.0);
        // Ends and overscroll clamp to the target range.
        assert_eq!(proportional_scroll(0.0, 1000.0, 2000.0), 0.0);
        assert_eq!(proportional_scroll(1500.0, 1000.0, 2000.0), 2000.0);
        assert_eq!(proportional_scroll(-10.0, 1000.0, 2000.0), 0.0);
        // Content that fits (zero range on either side) never scrolls.
        assert_eq!(proportional_scroll(100.0, 0.0, 2000.0), 0.0);
        assert_eq!(proportional_scroll(100.0, 1000.0, 0.0), 0.0);
        // Round-trip is stable: syncing back lands where it started,
        // so a sync cannot echo into oscillation.
        let md = proportional_scroll(333.0, 1000.0, 777.0);
        assert!((proportional_scroll(md, 777.0, 1000.0) - 333.0).abs() < 1e-9);
    }

    #[test]
    fn menu_outside_click_closes_and_other_title_still_switches() {
        // Clicking blank/editor area while 帮助 (3) is open closes it.
        assert_eq!(close_menu_on_outside_click(Some(3)), None);
        assert_eq!(close_menu_on_outside_click(None), None);
        // Event order when clicking another title: the open menu's
        // on_mouse_down_out fires first (capture), then the title's
        // on_mouse_down toggles (bubble) — net effect is switching.
        let after_outside = close_menu_on_outside_click(Some(3));
        assert_eq!(toggle_menu(after_outside, 1), Some(1));
        // Clicking the open menu's own title is inside its wrapper, so no
        // outside-close fires; the toggle alone closes it (no reopen).
        assert_eq!(toggle_menu(Some(3), 3), None);
    }

    #[test]
    fn platform_fonts_and_mod_key() {
        if cfg!(target_os = "macos") {
            assert_eq!(ui_font(), ".SystemUIFont");
            assert_eq!(mono_font(), "SF Mono");
            assert_eq!(mod_key(), "Cmd");
            assert_eq!(shortcut_hint("X"), "Cmd+X");
            assert_eq!(shortcut_hint("Shift+V"), "Cmd+Shift+V");
        } else if cfg!(target_os = "windows") {
            assert_eq!(ui_font(), "Segoe UI");
            assert_eq!(mono_font(), "Cascadia Mono");
            assert_eq!(mod_key(), "Ctrl");
            assert_eq!(shortcut_hint("X"), "Ctrl+X");
        } else {
            assert_eq!(ui_font(), "DejaVu Sans");
            assert_eq!(mono_font(), "DejaVu Sans Mono");
            assert_eq!(shortcut_hint("V"), "Ctrl+V");
        }
    }

    #[test]
    fn escape_cancels_recording_before_closing_dialog() {
        // Recording + dialog open: first Esc only cancels recording.
        assert_eq!(
            escape_outcome(true, true, false, false, false, false),
            EscapeOutcome::CancelRecording
        );
        // Second Esc (no longer recording) closes the dialog.
        assert_eq!(
            escape_outcome(false, true, false, false, false, false),
            EscapeOutcome::CloseKeybindDialog
        );
        // Recording wins over every other layer too.
        assert_eq!(
            escape_outcome(true, true, true, true, true, true),
            EscapeOutcome::CancelRecording
        );
    }

    #[test]
    fn escape_priority_layers() {
        assert_eq!(
            escape_outcome(false, false, true, true, true, true),
            EscapeOutcome::CloseModal
        );
        assert_eq!(
            escape_outcome(false, false, false, true, true, true),
            EscapeOutcome::CloseMenu
        );
        assert_eq!(
            escape_outcome(false, false, false, false, true, true),
            EscapeOutcome::ExitPreview
        );
        assert_eq!(
            escape_outcome(false, false, false, false, false, true),
            EscapeOutcome::CloseFind
        );
        assert_eq!(
            escape_outcome(false, false, false, false, false, false),
            EscapeOutcome::None
        );
    }

    #[test]
    fn scrollbar_press_never_selects() {
        let m = next_drag_mode(DragMode::None, true, false, false);
        assert_eq!(m, DragMode::Scrollbar);
        // Moving over text mid-drag keeps Scrollbar until release.
        assert_eq!(next_drag_mode(m, false, true, false), DragMode::Scrollbar);
        assert_eq!(next_drag_mode(m, false, false, true), DragMode::None);
    }

    #[test]
    fn hover_element_ids_are_stable_and_unique() {
        // GPUI only persists hover state (and notifies on mouse-move) for
        // elements with an id; ids must be stable across frames and unique
        // per element, or menu highlight lags until the next timed redraw.
        assert_eq!(
            hover_element_id("menu-item", 3),
            hover_element_id("menu-item", 3)
        );
        assert_ne!(
            hover_element_id("menu-item", 3),
            hover_element_id("menu-item", 4)
        );
        assert_ne!(
            hover_element_id("menu-item", 3),
            hover_element_id("menu-title", 3)
        );
        // Every menu title/item slot across all four menus is distinct.
        let mut ids = std::collections::HashSet::new();
        for mi in 0..4 {
            assert!(ids.insert(hover_element_id("menu-title", mi)));
            for ii in 0..16 {
                assert!(ids.insert(hover_element_id("menu-item", mi * 16 + ii)));
            }
        }
    }

    #[test]
    fn menu_toggle_state_machine() {
        assert_eq!(toggle_menu(None, 0), Some(0));
        assert_eq!(toggle_menu(Some(0), 0), None);
        assert_eq!(toggle_menu(Some(0), 2), Some(2));
    }

    #[test]
    fn text_press_never_scrolls() {
        let m = next_drag_mode(DragMode::None, false, true, false);
        assert_eq!(m, DragMode::Select);
        assert_eq!(next_drag_mode(m, true, false, false), DragMode::Select);
        assert_eq!(next_drag_mode(m, false, false, true), DragMode::None);
    }
    #[test]
    fn md_mode_cycle_and_panes() {
        assert_eq!(MdMode::Edit.cycle(), MdMode::Split);
        assert_eq!(MdMode::Split.cycle(), MdMode::Preview);
        assert_eq!(MdMode::Preview.cycle(), MdMode::Edit);
        assert!(MdMode::Edit.shows_editor() && !MdMode::Edit.shows_preview());
        assert!(MdMode::Split.shows_editor() && MdMode::Split.shows_preview());
        assert!(!MdMode::Preview.shows_editor() && MdMode::Preview.shows_preview());
        assert_eq!(MdMode::from_is_markdown(true), MdMode::Preview);
        assert_eq!(MdMode::from_is_markdown(false), MdMode::Edit);
    }

    #[test]
    fn md_mode_buttons_only_for_markdown() {
        use std::path::Path;
        assert!(MdMode::buttons_visible(Some(Path::new("a.md"))));
        assert!(MdMode::buttons_visible(Some(Path::new("a.MARKDOWN"))));
        assert!(!MdMode::buttons_visible(Some(Path::new("a.txt"))));
        assert!(!MdMode::buttons_visible(None));
    }

    #[test]
    fn md_mode_large_file_guard() {
        // At threshold: allowed. Over either limit: preview/split fall back.
        assert_eq!(
            MdMode::resolve(MdMode::Split, 5_000_000, 200_000),
            (MdMode::Split, false)
        );
        assert_eq!(
            MdMode::resolve(MdMode::Preview, 5_000_001, 10),
            (MdMode::Edit, true)
        );
        assert_eq!(
            MdMode::resolve(MdMode::Split, 10, 200_001),
            (MdMode::Edit, true)
        );
        assert_eq!(
            MdMode::resolve(MdMode::Edit, usize::MAX, usize::MAX),
            (MdMode::Edit, false)
        );
    }

    #[test]
    fn md_short_doc_cannot_scroll() {
        // Screenshot case: a few rendered lines in a tall viewport must
        // have zero scroll range (no scrolling into blank space).
        let blocks = vec![
            Block::Heading {
                level: 1,
                text: "标题".into(),
            },
            Block::Paragraph(vec![Inline::Text("短段落".into())]),
            Block::List {
                items: vec![(0, false, vec![Inline::Text("一项".into())])],
            },
        ];
        assert_eq!(md_max_scroll(&blocks, 1100.0, 900.0), 0.0);
        assert_eq!(md_max_scroll(&[], 1100.0, 900.0), 0.0);
    }

    #[test]
    fn md_long_doc_max_scroll_matches_content() {
        let blocks: Vec<Block> = (0..100)
            .map(|_| Block::Paragraph(vec![Inline::Text("一行文字".into())]))
            .collect();
        let content = md_content_height(&blocks, 1100.0);
        // 48 container padding + 100 * (5+5 padding + 15*1.65 line).
        assert!((content - (48.0 + 100.0 * 34.75)).abs() < 0.01, "{content}");
        assert!((md_max_scroll(&blocks, 1100.0, 900.0) - (content - 900.0)).abs() < 0.01);
    }

    #[test]
    fn md_wrapped_paragraph_counts_extra_lines() {
        // 200 CJK chars at 15px in a 750px column wrap to 4 lines
        // (50 chars/line), not 1: height must grow so the bottom is
        // reachable, and narrower columns must be taller.
        let blocks = vec![Block::Paragraph(vec![Inline::Text("字".repeat(200))])];
        let wide = md_content_height(&blocks, 750.0);
        assert!((wide - (48.0 + 10.0 + 4.0 * 24.75)).abs() < 0.01, "{wide}");
        assert!(md_content_height(&blocks, 375.0) > wide);
    }

    #[test]
    fn md_code_block_height_includes_padding_and_margin() {
        // my 8*2 + padding 16*2 + 3 lines * 13.5*1.5.
        let blocks = vec![Block::CodeBlock("a\nb\nc".into())];
        let h = md_content_height(&blocks, 1100.0);
        assert!((h - (48.0 + 48.0 + 3.0 * 20.25)).abs() < 0.01, "{h}");
    }
}
