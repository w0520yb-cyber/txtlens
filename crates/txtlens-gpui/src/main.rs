//! TxtLens GPUI shell — migration phase 1 (parallel to the egui app).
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
    actions, canvas, div, fill, point, prelude::*, px, rgb, size, App, Bounds, Context,
    CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ScrollDelta, ScrollEvent, SharedString, Style, TextRun,
    TitlebarOptions, UTF16Selection, Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use txtlens_core::{Document, SearchHit};

actions!(
    txtlens,
    [
        Backspace, Delete, Left, Right, Up, Down, PageUp, PageDown, LineHome, LineEnd, DocHome,
        DocEnd, Enter, Save, Open, Find, FindNext, FindPrev, Escape, Undo, Redo, SelectAll, Quit
    ]
);

const FONT_SIZE: f32 = 14.5;
const LINE_HEIGHT: f32 = FONT_SIZE * 1.45;
const TEXT_LEFT_PAD: f32 = 12.0;
const MAX_DISPLAY_CHARS: usize = 2000;

type Pos = (usize, usize); // (line, char_col), 0-based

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
    selecting: bool,
    scrollbar_drag: Option<f32>,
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
        let content = self.line_count() as f64 * LINE_HEIGHT as f64;
        (content - self.viewport_h as f64).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll());
    }

    fn ensure_visible(&mut self, line: usize) {
        let top = line as f64 * LINE_HEIGHT as f64;
        let bottom = top + LINE_HEIGHT as f64;
        if top < self.scroll_y {
            self.scroll_y = top;
        } else if bottom > self.scroll_y + self.viewport_h as f64 {
            self.scroll_y = bottom - self.viewport_h as f64;
        }
        self.clamp_scroll();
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
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match Document::open(&path) {
            Ok(doc) => {
                self.status_msg = String::new();
                self.doc = Some(doc);
                self.path = Some(path);
                self.scroll_y = 0.0;
                self.anchor = (0, 0);
                self.head = (0, 0);
                self.find_hits.clear();
            }
            Err(e) => self.status_msg = format!("打开失败：{e}"),
        }
        cx.notify();
    }

    // ---- actions ----

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_open {
            self.find_query.pop();
            self.run_find(cx);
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
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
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
        ((self.viewport_h / LINE_HEIGHT) as usize).max(1)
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
        if self.find_open {
            self.find_step(1, window, cx);
            return;
        }
        self.insert_text("\n", window, cx);
    }

    fn save(&mut self, _: &Save, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = &mut self.doc {
            match doc.save() {
                Ok(()) => self.status_msg = "已保存".into(),
                Err(e) => self.status_msg = format!("保存失败：{e}"),
            }
        }
        cx.notify();
    }

    fn open(&mut self, _: &Open, _window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        self.status_msg = "正在打开文件选择…".into();
        cx.notify();
        // The native dialog must NOT run synchronously inside a GPUI action
        // callback: on Windows rfd's modal IFileDialog pumps messages, which
        // re-enters GPUI while this entity is mutably borrowed (panic/abort),
        // and its CoInitializeEx/CoUninitialize pair unbalances the COM state
        // GPUI set up on the UI thread. Run it on a dedicated thread (fresh
        // STA) and hand the path back over a channel.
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
                this.dialog_open = false;
                match result {
                    Ok(Some(path)) => this.open_path(path, cx),
                    Ok(None) => {
                        this.status_msg = String::new();
                        cx.notify();
                    }
                    Err(e) => {
                        log_line(&format!("open dialog failed: {e}"));
                        this.status_msg = format!("打开失败：{e}");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn undo(&mut self, _: &Undo, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = &mut self.doc {
            doc.undo();
        }
        self.clamp_caret();
        cx.notify();
    }

    fn redo(&mut self, _: &Redo, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = &mut self.doc {
            doc.redo();
        }
        self.clamp_caret();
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
        if self.find_open {
            self.find_open = false;
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    fn run_find(&mut self, cx: &mut Context<Self>) {
        self.find_hits = match &self.doc {
            Some(doc) if !self.find_query.is_empty() => doc.search(&self.find_query, 100_000),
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

    // ---- mouse ----

    fn pos_for_point(&self, position: Point<Pixels>, editor_top: f32) -> Pos {
        let y = f32::from(position.y) - editor_top + (self.scroll_y % LINE_HEIGHT as f64) as f32;
        let first = (self.scroll_y / LINE_HEIGHT as f64) as usize;
        let line =
            (first + (y.max(0.0) / LINE_HEIGHT) as usize).min(self.line_count().saturating_sub(1));
        let x = f32::from(position.x) - self.gutter_width() - TEXT_LEFT_PAD;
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

/// Display segments for one line with selection / find-hit backgrounds.
fn line_segments(
    text: &str,
    sel: Option<(usize, usize)>,
    hits: &[(usize, usize, bool)],
) -> Vec<(String, Option<u32>)> {
    let chars: Vec<char> = text.chars().take(MAX_DISPLAY_CHARS).collect();
    let mut marks: Vec<Option<u32>> = vec![None; chars.len()];
    if let Some((s, e)) = sel {
        for m in marks.iter_mut().take(e.min(chars.len())).skip(s) {
            *m = Some(0xB4D7FF);
        }
    }
    for &(s, e, current) in hits {
        let color = if current { 0xFFD60A } else { 0xFFF3B0 };
        for m in marks.iter_mut().take(e.min(chars.len())).skip(s) {
            *m = Some(color);
        }
    }
    let mut out: Vec<(String, Option<u32>)> = Vec::new();
    for (ch, mark) in chars.into_iter().zip(marks) {
        match out.last_mut() {
            Some((s, m)) if *m == mark => s.push(ch),
            _ => out.push((ch.to_string(), mark)),
        }
    }
    if out.is_empty() {
        out.push((String::new(), None));
    }
    out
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
            self.find_query.push_str(new_text);
            self.run_find(cx);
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
        let line_top = bounds.top() + px((line as f64 * LINE_HEIGHT as f64 - ed.scroll_y) as f32);
        let visible = line_top + px(LINE_HEIGHT) > bounds.top() && line_top < bounds.bottom();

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
            .shape_line(full, px(FONT_SIZE), &[run], None);
        let text_x = bounds.left() + px(ed.gutter_width() + TEXT_LEFT_PAD);
        let caret_x = text_x + shaped.width();
        ed.caret_bounds.set(Bounds::new(
            point(caret_x, line_top),
            size(px(2.), px(LINE_HEIGHT)),
        ));
        let caret = (visible && ed.caret_visible && ed.anchor == ed.head).then(|| {
            fill(
                Bounds::new(
                    point(caret_x, line_top + px(2.)),
                    size(px(2.), px(LINE_HEIGHT - 4.)),
                ),
                rgb(0x007AFF),
            )
        });
        let underline = (visible && !marked.is_empty()).then(|| {
            let start_x = text_x + shaped.x_for_index(prefix.len());
            fill(
                Bounds::from_corners(
                    point(start_x, line_top + px(LINE_HEIGHT - 3.)),
                    point(caret_x, line_top + px(LINE_HEIGHT - 2.)),
                ),
                rgb(0x1D1D1F),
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

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                .shape_line(probe, px(FONT_SIZE), &[run], None)
                .width(),
        ) / 10.0;

        let total = self.line_count();
        let first = (self.scroll_y / LINE_HEIGHT as f64) as usize;
        let frac = (self.scroll_y % LINE_HEIGHT as f64) as f32;
        let visible_count = (self.viewport_h / LINE_HEIGHT) as usize + 2;
        let (sel_start, sel_end) = self.selection();
        let gutter_w = self.gutter_width();
        let query_chars = self.find_query.chars().count();

        let mut rows = Vec::new();
        for line in first..(first + visible_count).min(total) {
            let mut text = self.line_text(line);
            if line == self.head.0 {
                if let Some(marked) = &self.marked {
                    let byte = text
                        .char_indices()
                        .nth(self.head.1)
                        .map(|(i, _)| i)
                        .unwrap_or(text.len());
                    text.insert_str(byte, marked);
                }
            }
            let sel = if sel_start != sel_end && line >= sel_start.0 && line <= sel_end.0 {
                let s = if line == sel_start.0 { sel_start.1 } else { 0 };
                let e = if line == sel_end.0 {
                    sel_end.1
                } else {
                    text.chars().count()
                };
                Some((s, e))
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
                        hits.push((pos.1, pos.1 + query_chars, i == self.find_current));
                    }
                }
            }
            let segments = line_segments(&text, sel, &hits);
            let is_cursor = line == self.head.0;
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .h(px(LINE_HEIGHT))
                    .flex_shrink_0()
                    .when(is_cursor, |d| d.bg(rgb(0xF5F5F7)))
                    .child(
                        div()
                            .w(px(gutter_w))
                            .flex_shrink_0()
                            .pr(px(12.))
                            .text_right()
                            .text_size(px(12.))
                            .text_color(if is_cursor {
                                rgb(0x6E6E73)
                            } else {
                                rgb(0xAEAEB2)
                            })
                            .child(format!("{}", line + 1)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .pl(px(TEXT_LEFT_PAD))
                            .whitespace_nowrap()
                            .children(segments.into_iter().map(|(s, mark)| {
                                div().when_some(mark, |d, c| d.bg(rgb(c))).child(s)
                            })),
                    ),
            );
        }

        let file_label = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未打开文件".into());
        let dirty = self.doc.as_ref().is_some_and(|d| d.is_dirty());
        let encoding = self
            .doc
            .as_ref()
            .map(|d| d.encoding_name().to_string())
            .unwrap_or_else(|| "UTF-8".into());

        let menu_item = |label: &'static str| {
            div()
                .px(px(10.))
                .py(px(4.))
                .rounded(px(5.))
                .text_size(px(13.))
                .text_color(rgb(0x6E6E73))
                .hover(|s| s.bg(gpui::rgba(0x0000000D)).text_color(rgb(0x1D1D1F)))
                .child(label)
        };

        // Scrollbar geometry (f64 fraction).
        let content_h = total as f64 * LINE_HEIGHT as f64;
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
        let thumb_top = (self.viewport_h - thumb_h) * fraction;
        let entity = cx.entity();

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0xFFFFFF))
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
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::select_all))
            // Menu bar placeholder.
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(30.))
                    .px(px(6.))
                    .bg(rgb(0xF6F6F6))
                    .border_b_1()
                    .border_color(rgb(0xE5E5E5))
                    .font_family("Segoe UI")
                    .child(menu_item("文件"))
                    .child(menu_item("编辑"))
                    .child(menu_item("视图"))
                    .child(menu_item("帮助"))
                    .child(
                        div()
                            .ml_auto()
                            .pr(px(8.))
                            .text_size(px(12.))
                            .text_color(rgb(0xAEAEB2))
                            .child("TxtLens GPUI（阶段一）"),
                    ),
            )
            // Tab bar placeholder: single tab.
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(32.))
                    .px(px(8.))
                    .bg(rgb(0xF6F6F6))
                    .border_b_1()
                    .border_color(rgb(0xE5E5E5))
                    .font_family("Segoe UI")
                    .child(
                        div()
                            .px(px(12.))
                            .py(px(4.))
                            .rounded(px(8.))
                            .bg(rgb(0xFFFFFF))
                            .text_size(px(13.))
                            .text_color(rgb(0x1D1D1F))
                            .child(if dirty {
                                format!("● {file_label}")
                            } else {
                                file_label.clone()
                            }),
                    ),
            )
            // Editor area.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .cursor(CursorStyle::IBeam)
                    .font_family("Cascadia Mono")
                    .text_size(px(FONT_SIZE))
                    .line_height(px(LINE_HEIGHT))
                    .text_color(rgb(0x2C2C2E))
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                        let dy = match event.delta {
                            ScrollDelta::Pixels(p) => f32::from(p.y) as f64,
                            ScrollDelta::Lines(p) => p.y as f64 * LINE_HEIGHT as f64 * 3.0,
                        };
                        this.scroll_y -= dy;
                        this.clamp_scroll();
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus_handle, cx);
                            let top = 30.0 + 32.0;
                            let pos = this.pos_for_point(event.position, top);
                            this.anchor = pos;
                            this.head = pos;
                            this.goal_col = pos.1;
                            this.selecting = true;
                            this.caret_visible = true;
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                        if this.selecting && event.dragging() {
                            let pos = this.pos_for_point(event.position, 62.0);
                            this.head = pos;
                            this.ensure_visible(pos.0);
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _event: &MouseUpEvent, _window, _cx| {
                            this.selecting = false;
                        }),
                    )
                    .child(
                        canvas(|_, _, _| (), {
                            let entity = entity.clone();
                            move |bounds, _, _window, cx| {
                                entity.update(cx, |this, _| {
                                    this.viewport_h = f32::from(bounds.size.height);
                                    this.viewport_w = f32::from(bounds.size.width);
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
                    .when(total == 0, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_family("Segoe UI")
                                .text_size(px(14.))
                                .text_color(rgb(0xAEAEB2))
                                .child("Ctrl+O 打开文件，或以文件路径为参数启动"),
                        )
                    })
                    .child(EditorOverlay {
                        editor: cx.entity(),
                    })
                    // Scrollbar thumb with drag (capture via window mouse events).
                    .child(
                        div()
                            .absolute()
                            .top(px(thumb_top))
                            .right(px(2.))
                            .w(px(8.))
                            .h(px(thumb_h))
                            .rounded_full()
                            .bg(gpui::rgba(0x00000040))
                            .hover(|s| s.bg(gpui::rgba(0x00000066)))
                            .child(
                                canvas(
                                    |_, _, _| (),
                                    move |thumb_bounds, _, window, _| {
                                        let e = entity.clone();
                                        window.on_mouse_event(
                                            move |ev: &MouseDownEvent, _, _, cx| {
                                                if thumb_bounds.contains(&ev.position) {
                                                    e.update(cx, |this, _| {
                                                        this.scrollbar_drag = Some(
                                                            f32::from(ev.position.y)
                                                                - f32::from(thumb_bounds.top()),
                                                        );
                                                        this.selecting = false;
                                                    });
                                                }
                                            },
                                        );
                                        let e = entity.clone();
                                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                                            e.update(cx, |this, _| this.scrollbar_drag = None);
                                        });
                                        let e = entity.clone();
                                        window.on_mouse_event(
                                            move |ev: &MouseMoveEvent, _, _, cx| {
                                                if !ev.dragging() {
                                                    return;
                                                }
                                                e.update(cx, |this, cx| {
                                                    if let Some(grab) = this.scrollbar_drag {
                                                        let track =
                                                            (this.viewport_h - thumb_h).max(1.0);
                                                        let frac = ((f32::from(ev.position.y)
                                                            - 62.0
                                                            - grab)
                                                            / track)
                                                            .clamp(0.0, 1.0);
                                                        this.scroll_y =
                                                            this.max_scroll() * frac as f64;
                                                        cx.notify();
                                                    }
                                                });
                                            },
                                        );
                                    },
                                )
                                .size_full(),
                            ),
                    )
                    // Find popup (basic).
                    .when(self.find_open, |d| {
                        let count = if self.find_query.is_empty() {
                            String::new()
                        } else if self.find_hits.is_empty() {
                            "无结果".into()
                        } else {
                            format!("{} / {}", self.find_current + 1, self.find_hits.len())
                        };
                        d.child(
                            div()
                                .absolute()
                                .top(px(8.))
                                .right(px(12.))
                                .w(px(360.))
                                .p(px(12.))
                                .rounded(px(12.))
                                .bg(rgb(0xFFFFFF))
                                .border_1()
                                .border_color(rgb(0xE5E5E5))
                                .shadow_lg()
                                .font_family("Segoe UI")
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .h(px(32.))
                                        .px(px(10.))
                                        .rounded(px(8.))
                                        .bg(rgb(0xF0F0F2))
                                        .child(
                                            div()
                                                .flex_1()
                                                .text_size(px(14.))
                                                .text_color(rgb(0x1D1D1F))
                                                .child(if self.find_query.is_empty() {
                                                    "查找".to_string()
                                                } else {
                                                    self.find_query.clone()
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(rgb(0x6E6E73))
                                                .child(count),
                                        ),
                                )
                                .child(
                                    div()
                                        .pt(px(6.))
                                        .text_size(px(12.))
                                        .text_color(rgb(0xAEAEB2))
                                        .child("Enter 下一个 · Shift+Enter 上一个 · Esc 关闭"),
                                ),
                        )
                    }),
            )
            // Status bar.
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(24.))
                    .px(px(12.))
                    .bg(rgb(0xF6F6F6))
                    .border_t_1()
                    .border_color(rgb(0xE5E5E5))
                    .font_family("Segoe UI")
                    .text_size(px(12.))
                    .text_color(rgb(0x6E6E73))
                    .child(if self.marked.is_some() {
                        "输入法组字中…".to_string()
                    } else if dirty {
                        "● 未保存".to_string()
                    } else {
                        self.status_msg.clone()
                    })
                    .child(div().ml_auto().child(format!(
                        "第 {} 行，第 {} 列 · 共 {} 行    {}",
                        self.head.0 + 1,
                        self.head.1 + 1,
                        total,
                        encoding
                    ))),
            )
    }
}

fn main() {
    install_panic_hook();
    log_line("txtlens-gpui started");
    let initial_path = std::env::args().nth(1).map(PathBuf::from);
    application().run(move |cx: &mut App| {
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
            KeyBinding::new("ctrl-home", DocHome, None),
            KeyBinding::new("ctrl-end", DocEnd, None),
            KeyBinding::new("cmd-home", DocHome, None),
            KeyBinding::new("cmd-end", DocEnd, None),
            KeyBinding::new("enter", Enter, None),
            KeyBinding::new("ctrl-s", Save, None),
            KeyBinding::new("cmd-s", Save, None),
            KeyBinding::new("ctrl-o", Open, None),
            KeyBinding::new("cmd-o", Open, None),
            KeyBinding::new("ctrl-f", Find, None),
            KeyBinding::new("cmd-f", Find, None),
            KeyBinding::new("ctrl-g", FindNext, None),
            KeyBinding::new("shift-ctrl-g", FindPrev, None),
            KeyBinding::new("shift-enter", FindPrev, None),
            KeyBinding::new("escape", Escape, None),
            KeyBinding::new("ctrl-z", Undo, None),
            KeyBinding::new("cmd-z", Undo, None),
            KeyBinding::new("ctrl-y", Redo, None),
            KeyBinding::new("shift-ctrl-z", Redo, None),
            KeyBinding::new("shift-cmd-z", Redo, None),
            KeyBinding::new("ctrl-a", SelectAll, None),
            KeyBinding::new("cmd-a", SelectAll, None),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx: &mut App| cx.quit());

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
            move |_, cx| {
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
                        selecting: false,
                        scrollbar_drag: None,
                        marked: None,
                        caret_visible: true,
                        char_w: FONT_SIZE * 0.55,
                        find_open: false,
                        find_query: String::new(),
                        find_hits: Vec::new(),
                        find_current: 0,
                        caret_bounds: Rc::new(Cell::new(Bounds::default())),
                        dialog_open: false,
                    };
                    if let Some(path) = initial_path.clone() {
                        match Document::open(&path) {
                            Ok(doc) => {
                                editor.doc = Some(doc);
                                editor.path = Some(path);
                            }
                            Err(e) => editor.status_msg = format!("打开失败：{e}"),
                        }
                    }
                    // Caret blink.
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
