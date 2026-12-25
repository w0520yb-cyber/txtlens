//! 极简 GUI：细菜单栏 + 中央虚拟滚动文本区 + 底部状态栏，查找为 Ctrl+F 浮动弹窗。
//! 非目标：语法高亮、插件、项目树、设置中心。（多标签 0.1.9 应发起人要求加入。）

use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

use eframe::egui::{
    self, Align2, CentralPanel, Color32, Event, FontId, ImeEvent, Key, Modifiers, Pos2, Rect,
    Sense, Stroke, TopBottomPanel, Vec2,
};

use crate::fonts;
use crate::highlight::{Language, TokenKind};
use crate::keybind::{Action, Binding};
use crate::markdown::{self, Block as MdBlock};
use crate::prefs::{self, RecentEntry, Settings};
use crate::source::{CoreSource, EmptySource, Hit, MemorySource, Pos, TextSource};
use crate::update::{self, CheckOutcome, DownloadError, DownloadProgress, Manifest, UpdateState};

/// 当前版本号（Cargo.toml），检查更新与关于对话框共用。
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 搜索命中缓存上限；超大日志里 ERROR 可能有几百万处，只缓存前段。
const SEARCH_LIMIT: usize = 100_000;
/// 全部替换上限保护：命中超过此数拒绝执行（文档不修改）。
const REPLACE_LIMIT: usize = 1_000_000;

const DEFAULT_FONT_SIZE: f32 = 14.5;
/// 紧凑布局（0.1.7 真机反馈收紧留白，接近 macOS 文本编辑密度）。
const MENU_BAR_HEIGHT: f32 = 30.0;
const STATUS_BAR_HEIGHT: f32 = 24.0;
const LINE_HEIGHT_FACTOR: f32 = 1.45;
const INFO_CARD_WIDTH: f32 = 320.0;
const UPDATE_CARD_WIDTH: f32 = 400.0;
const DIALOG_BUTTON_HEIGHT: f32 = 32.0;
const DIALOG_RADIUS: f32 = 16.0;
const SCROLLBAR_WIDTH: f32 = 12.0;
/// 手动检查更新时状态栏文案；检查结束必须清掉（0.1.8 真机残留修复）。
const CHECKING_UPDATE_MESSAGE: &str = "正在检查更新…";
/// 下拉菜单最小宽度/行高（0.1.8 真机：下拉过小过挤、字贴边）。
const MENU_DROPDOWN_MIN_WIDTH: f32 = 200.0;
const MENU_ROW_HEIGHT: f32 = 28.0;
const MD_PREVIEW_HINT: &str = "预览模式，按 Ctrl+Shift+V 切回编辑（或点右上角「编辑」）";
/// 可见行 galley 缓存上限（行）。滚动命中缓存零解码零布局（0.2.2 性能）。
const LINE_CACHE_CAP: usize = 256;
/// 行布局缓存字节上限（估算），防滚动全文件时缓存膨胀（0.2.3 内存）。
const LINE_CACHE_BYTE_CAP: usize = 8 * 1024 * 1024;
/// 超过此字符数的行只布局横向可见窗口片段，不整行布局。
const LONG_LINE_CHARS: usize = 3000;
const LONG_LINE_WINDOW_CHARS: usize = 1200;
const LONG_LINE_BUCKET_CHARS: usize = 256;

type LineCacheKey = (u64, usize, u64, u32, bool, u8, usize);

/// 简单 LRU：HashMap + 顺序队列，超上限淘汰最旧。
struct LruCache<K: Eq + Hash + Clone, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
    cap: usize,
    byte_cap: usize,
    total_bytes: usize,
    value_bytes: fn(&V) -> usize,
}
impl<K: Eq + Hash + Clone, V: Clone> LruCache<K, V> {
    #[cfg(test)]
    fn new(cap: usize) -> Self {
        Self::with_byte_cap(cap, usize::MAX, |_| 0)
    }
    fn with_byte_cap(cap: usize, byte_cap: usize, value_bytes: fn(&V) -> usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            cap,
            byte_cap,
            total_bytes: 0,
            value_bytes,
        }
    }
    fn get(&mut self, key: &K) -> Option<V> {
        let v = self.map.get(key)?.clone();
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
            self.order.push_back(key.clone());
        }
        Some(v)
    }
    fn insert(&mut self, key: K, value: V) {
        let bytes = (self.value_bytes)(&value);
        if let Some(old) = self.map.insert(key.clone(), value) {
            self.total_bytes = self.total_bytes.saturating_sub((self.value_bytes)(&old));
        } else {
            self.order.push_back(key);
        }
        self.total_bytes += bytes;
        while self.map.len() > self.cap || self.total_bytes > self.byte_cap {
            if self.map.len() <= 1 {
                break;
            }
            if let Some(old) = self.order.pop_front() {
                if let Some(v) = self.map.remove(&old) {
                    self.total_bytes = self.total_bytes.saturating_sub((self.value_bytes)(&v));
                }
            } else {
                break;
            }
        }
    }
    #[cfg(test)]
    fn len(&self) -> usize {
        self.map.len()
    }
}

/// 一行已布局结果。超长行只含窗口片段：start_col/end_col 为片段字符列范围，
/// prefix_w 为片段之前文本的估算像素宽（等宽字体下足够定位）。
#[derive(Clone)]
struct CachedLine {
    galley: Arc<egui::Galley>,
    start_col: usize,
    end_col: usize,
    prefix_w: f32,
    est_bytes: usize,
}

fn est_char_w(c: char, font_size: f32) -> f32 {
    // 等宽拉丁约 0.6em；CJK/全角约 1em。
    if (c as u32) >= 0x1100 {
        font_size
    } else {
        font_size * 0.6
    }
}

/// 超长行窗口：返回 (起始字符列, 片段文本, 片段前估算宽度)。
/// 普通行整行返回。bucket 对齐使横向小幅滚动命中同一缓存。
fn line_window(text: &str, h_offset: f32, font_size: f32) -> (usize, String, f32) {
    let total = text.chars().count();
    if total <= LONG_LINE_CHARS {
        return (0, text.to_owned(), 0.0);
    }
    let approx_col = (h_offset / (font_size * 0.6)) as usize;
    let start = approx_col.saturating_sub(200) / LONG_LINE_BUCKET_CHARS * LONG_LINE_BUCKET_CHARS;
    let mut prefix_w = 0.0f32;
    let mut slice = String::new();
    for (i, c) in text.chars().enumerate() {
        if i < start {
            prefix_w += est_char_w(c, font_size);
        } else if i < start + LONG_LINE_WINDOW_CHARS {
            slice.push(c);
        } else {
            break;
        }
    }
    (start, slice, prefix_w)
}

fn bucket_for(h_offset: f32, font_size: f32) -> usize {
    let approx_col = (h_offset / (font_size * 0.6)) as usize;
    approx_col.saturating_sub(200) / LONG_LINE_BUCKET_CHARS * LONG_LINE_BUCKET_CHARS
}

/// 缓存行内字符列 -> 相对行首的像素 x（片段外按等宽估算外推）。
/// 拖动模式状态机：滚动条拖动与文本选区互斥，指针移出区域不切换模式，
/// 只有释放才回到 None（0.2.2 真机 bug：拖滚动条移开变文本选择）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DragMode {
    None,
    Scrollbar,
    Select,
}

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

fn col_x_cached(line: &CachedLine, col: usize, font_size: f32) -> f32 {
    if col <= line.start_col {
        line.prefix_w - (line.start_col - col) as f32 * font_size * 0.6
    } else if col >= line.end_col {
        line.prefix_w + line.galley.size().x + (col - line.end_col) as f32 * font_size * 0.6
    } else {
        line.prefix_w + col_x(&line.galley, col - line.start_col)
    }
}

/// 检查更新结束后状态栏文案：只清自己的「正在检查更新…」，
/// 不误删检查期间用户触发的其它提示。
fn message_after_update_check(current: &str) -> &str {
    if current == CHECKING_UPDATE_MESSAGE {
        ""
    } else {
        current
    }
}

struct PendingSearch {
    needle: String,
    rx: Receiver<Option<Vec<Hit>>>,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU8>,
    /// 完成后跳转方向：1 下一个，-1 上一个，0 只更新计数不跳（输入中自动搜索）。
    jump_dir: i32,
}

struct PendingReplace {
    rx: Receiver<Result<usize, String>>,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU8>,
}

/// 应用内下载安装包的后台消息。
enum DownloadMsg {
    Progress(DownloadProgress),
    Done(Result<PathBuf, DownloadError>),
}

/// 进行中的应用内下载（更新弹窗内显示进度，可取消）。
struct PendingDownload {
    rx: Receiver<DownloadMsg>,
    cancel: Arc<AtomicBool>,
    progress: DownloadProgress,
}

/// 一个标签的完整独立状态：文档/光标/滚动/查找/Markdown 模式互不干扰。
/// 当前标签的状态直接活在 TxtLensApp 字段里（编辑/搜索逻辑零改动），
/// 非当前标签以 TabState 存放在 tabs 向量对应槽位，切换时互换。
struct TabState {
    source: Box<dyn TextSource>,
    scroll_offset: f64,
    h_offset: f32,
    cursor: Pos,
    anchor: Option<Pos>,
    goal_col: usize,
    ime_preedit: String,
    find_text: String,
    find_open: bool,
    find_cache: Option<(String, Vec<Hit>)>,
    find_current: Option<usize>,
    find_pending: Option<PendingSearch>,
    replace_text: String,
    replace_open: bool,
    /// 日志尾随开关与暂停态（用户上滚暂停、滚回底部恢复）。
    tail: bool,
    tail_paused: bool,
    tail_stamp: Option<(u64, Option<std::time::SystemTime>)>,
    md_preview: bool,
    md_blocks: Option<Vec<MdBlock>>,
    message: String,
}

impl TabState {
    fn fresh(source: Box<dyn TextSource>, message: String) -> Self {
        Self {
            source,
            scroll_offset: 0.0,
            h_offset: 0.0,
            cursor: (0, 0),
            anchor: None,
            goal_col: 0,
            ime_preedit: String::new(),
            find_text: String::new(),
            find_open: false,
            find_cache: None,
            find_current: None,
            find_pending: None,
            replace_text: String::new(),
            replace_open: false,
            tail: false,
            tail_paused: false,
            tail_stamp: None,
            md_preview: false,
            md_blocks: None,
            message,
        }
    }
}

/// 关闭标签决策：未保存必须先确认。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseDecision {
    CloseNow,
    ConfirmUnsaved,
}

fn close_decision(dirty: bool) -> CloseDecision {
    if dirty {
        CloseDecision::ConfirmUnsaved
    } else {
        CloseDecision::CloseNow
    }
}

/// 关闭下标 closed 的标签后应激活的下标（len_after 为关闭后标签数，
/// 为 0 时返回 0，由调用方补空状态标签）。
fn active_after_close(closed: usize, active: usize, len_after: usize) -> usize {
    if len_after == 0 {
        return 0;
    }
    if closed < active {
        active - 1
    } else if closed == active {
        closed.min(len_after - 1)
    } else {
        active
    }
}

/// 同一文件已打开则返回其标签下标（路径规范化后比较，失败退回字面比较）。
fn find_tab_by_path(paths: &[Option<PathBuf>], target: &Path) -> Option<usize> {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let target = canon(target);
    paths
        .iter()
        .position(|p| p.as_ref().is_some_and(|p| canon(p) == target))
}

/// 标签名截断：超过 18 字符加省略号。
fn tab_label(name: &str) -> String {
    if name.chars().count() > 18 {
        let head: String = name.chars().take(17).collect();
        format!("{head}…")
    } else {
        name.to_owned()
    }
}

pub struct TxtLensApp {
    source: Box<dyn TextSource>,
    /// 垂直滚动偏移（像素，f64 保证百万行下精度）。
    scroll_offset: f64,
    /// 水平滚动偏移（像素，Shift+滚轮）。
    h_offset: f32,
    /// 光标（行, 字符列）。
    cursor: Pos,
    /// 选区锚点；与 cursor 构成选区，None 为无选区。
    anchor: Option<Pos>,
    /// 上下移动时保持的目标列。
    goal_col: usize,
    /// IME 预编辑串（未上屏），画在光标处带下划线。
    ime_preedit: String,
    find_text: String,
    /// 查找弹窗是否打开（默认关闭，Ctrl/Cmd+F 弹出）。
    find_open: bool,
    /// 已完成搜索的命中缓存：(关键词, 命中升序)。
    find_cache: Option<(String, Vec<Hit>)>,
    /// 当前命中在缓存中的下标（第 k/N 处的 k-1）。
    find_current: Option<usize>,
    /// 进行中的后台搜索；置位 cancel 即真取消（core 分块检查）。
    find_pending: Option<PendingSearch>,
    find_focused: bool,
    /// 打开弹窗后需要聚焦并全选关键词（下一帧弹窗绘制时执行）。
    want_find_focus: bool,
    find_id: Option<egui::Id>,
    font_size: f32,
    show_line_numbers: bool,
    dark: bool,
    theme_applied: Option<bool>,
    message: String,
    font_status: String,
    last_viewport_height: f32,
    gutter_width: f32,
    /// 光标移动/编辑后需要在绘制时把光标带进横向视口。
    follow_cursor: bool,
    last_dirty: bool,
    title_dirty: bool,
    /// 检查更新持久化状态（节流/跳过/稍后提醒）。
    update_state: UpdateState,
    /// 进行中的后台检查结果通道：(是否手动检查, 结果)。
    update_rx: Option<Receiver<(bool, CheckOutcome)>>,
    /// 待展示的更新对话框（新版本清单）。
    update_dialog: Option<Manifest>,
    /// 进行中的应用内下载（弹窗内进度条）。
    update_download: Option<PendingDownload>,
    /// 下载/启动失败原因（弹窗内展示 + 浏览器兜底按钮）。
    download_error: Option<String>,
    /// 已下载校验通过、等未保存修改确认后启动的安装包路径。
    pending_installer: Option<PathBuf>,
    /// 信息对话框（已是最新/检查失败/关于）：(标题, 正文)。
    info_dialog: Option<(String, String)>,
    /// 启动自动检查是否已触发（只在首帧判断一次）。
    update_auto_started: bool,
    /// Markdown 预览模式（.md 打开自动进入，Ctrl+Shift+V/菜单切换）。
    md_preview: bool,
    /// 预览块模型（进入预览时解析，编辑模式下为 None）。
    md_blocks: Option<Vec<MdBlock>>,
    /// 初始文件是否已做 Markdown 自动识别（命令行打开的首帧）。
    md_auto_checked: bool,
    /// 全部标签槽位；当前标签槽位为 None（状态在上方字段里）。
    tabs: Vec<Option<TabState>>,
    active_tab: usize,
    /// 待确认关闭的标签下标（未保存确认卡片）。
    pending_close: Option<usize>,
    untitled_counter: usize,
    line_cache: LruCache<LineCacheKey, CachedLine>,
    /// 累计实际布局行数（基准/测试计数，缓存命中不增）。
    layout_count: u64,
    digit_w_cache: Option<f32>,
    drag_mode: DragMode,
    replace_text: String,
    replace_open: bool,
    replace_pending: Option<PendingReplace>,
    tail: bool,
    tail_paused: bool,
    tail_stamp: Option<(u64, Option<std::time::SystemTime>)>,
    tail_last_poll: Option<std::time::Instant>,
    recent: Vec<RecentEntry>,
    settings: Settings,
    shortcuts_open: bool,
    shortcuts_filter: String,
    recording: Option<Action>,
    conflict_pending: Option<(Action, Binding, Action)>,
}

impl TxtLensApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        source: Box<dyn TextSource>,
        message: String,
    ) -> Self {
        let settings = prefs::load_settings();
        let dark = settings
            .dark
            .unwrap_or_else(|| system_dark().unwrap_or(false));
        apply_theme(&cc.egui_ctx, dark);
        let font_status = fonts::install_fonts(&cc.egui_ctx);
        let mut app = Self::with_defaults(source, message, dark, font_status);
        app.font_size = clamp_font_size(settings.font_size);
        app.show_line_numbers = settings.show_line_numbers;
        app.settings = settings;
        app.recent = prefs::load_recent();
        if let Some(path) = app.source.file_path_owned() {
            app.record_recent(path);
        }
        app
    }

    fn with_defaults(
        source: Box<dyn TextSource>,
        message: String,
        dark: bool,
        font_status: String,
    ) -> Self {
        Self {
            source,
            scroll_offset: 0.0,
            h_offset: 0.0,
            cursor: (0, 0),
            anchor: None,
            goal_col: 0,
            ime_preedit: String::new(),
            find_text: String::new(),
            find_open: false,
            find_cache: None,
            find_current: None,
            find_pending: None,
            find_focused: false,
            want_find_focus: false,
            find_id: None,
            font_size: DEFAULT_FONT_SIZE,
            show_line_numbers: true,
            dark,
            theme_applied: Some(dark),
            message,
            font_status,
            last_viewport_height: 600.0,
            gutter_width: 56.0,
            follow_cursor: false,
            last_dirty: false,
            title_dirty: true,
            update_state: update::load_state(),
            update_rx: None,
            update_dialog: None,
            update_download: None,
            download_error: None,
            pending_installer: None,
            info_dialog: None,
            update_auto_started: false,
            md_preview: false,
            md_blocks: None,
            md_auto_checked: false,
            tabs: vec![None],
            active_tab: 0,
            pending_close: None,
            untitled_counter: 0,
            line_cache: LruCache::with_byte_cap(
                LINE_CACHE_CAP,
                LINE_CACHE_BYTE_CAP,
                |c: &CachedLine| c.est_bytes,
            ),
            layout_count: 0,
            digit_w_cache: None,
            drag_mode: DragMode::None,
            replace_text: String::new(),
            replace_open: false,
            replace_pending: None,
            tail: false,
            tail_paused: false,
            tail_stamp: None,
            tail_last_poll: None,
            recent: Vec::new(),
            settings: Settings::default(),
            shortcuts_open: false,
            shortcuts_filter: String::new(),
            recording: None,
            conflict_pending: None,
        }
    }

    /// 启动后台检查更新线程（不阻塞打开文件）；结果经通道回 UI 线程。
    fn start_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.update_rx.is_some() {
            if manual {
                self.message = CHECKING_UPDATE_MESSAGE.to_owned();
            }
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        if manual {
            self.message = CHECKING_UPDATE_MESSAGE.to_owned();
        }
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = update::check_now(CURRENT_VERSION);
            let _ = tx.send((manual, outcome));
            ctx.request_repaint();
        });
    }

    /// 轮询后台检查结果；自动检查失败静默，手动检查无论结果都反馈。
    fn poll_update(&mut self) {
        let Some(rx) = &self.update_rx else { return };
        let (manual, outcome) = match rx.try_recv() {
            Ok(v) => v,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.update_rx = None;
                self.message = message_after_update_check(&self.message).to_owned();
                return;
            }
        };
        self.update_rx = None;
        // 无论有更新/已最新/失败，状态栏都不再残留「正在检查更新…」；
        // 启动静默检查从不写该文案，手动检查结果由弹窗反馈。
        self.message = message_after_update_check(&self.message).to_owned();
        self.update_state.last_check_unix = Some(update::now_unix());
        match outcome {
            CheckOutcome::UpdateAvailable(manifest) => {
                if update::should_prompt(&manifest, CURRENT_VERSION, &self.update_state, manual) {
                    self.download_error = None;
                    self.pending_installer = None;
                    self.update_dialog = Some(manifest);
                } else {
                    // 已跳过此版本：自动检查不打扰。
                    self.update_state.remind_next_launch = false;
                }
            }
            CheckOutcome::UpToDate => {
                self.update_state.remind_next_launch = false;
                if manual {
                    self.info_dialog = Some((
                        "检查更新".to_owned(),
                        format!("已是最新版本（当前 v{CURRENT_VERSION}）。"),
                    ));
                }
            }
            CheckOutcome::Failed(reason) => {
                // 自动检查失败静默（清单尚未部署时不打扰）；手动检查展示原因。
                if manual {
                    self.info_dialog =
                        Some(("检查更新".to_owned(), format!("检查更新失败：{reason}")));
                }
            }
        }
        update::save_state(&self.update_state);
    }

    /// 启动应用内下载安装包（后台线程流式下载，进度经通道回弹窗）。
    fn start_download(&mut self, ctx: &egui::Context, manifest: &Manifest) {
        if self.update_download.is_some() {
            return;
        }
        self.download_error = None;
        self.pending_installer = None;
        let (tx, rx) = mpsc::channel::<DownloadMsg>();
        let cancel = Arc::new(AtomicBool::new(false));
        self.update_download = Some(PendingDownload {
            rx,
            cancel: Arc::clone(&cancel),
            progress: DownloadProgress {
                downloaded: 0,
                total: None,
            },
        });
        let manifest = manifest.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let progress_ctx = ctx.clone();
            let last = std::sync::atomic::AtomicU64::new(0);
            let result = update::download_installer(&manifest, &cancel, &|p| {
                // 进度回调节流 100ms，避免每分块唤醒 UI（CPU）。
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                if now.saturating_sub(last.load(Ordering::Relaxed)) >= 100 {
                    last.store(now, Ordering::Relaxed);
                    let _ = progress_tx.send(DownloadMsg::Progress(p));
                    progress_ctx.request_repaint();
                }
            });
            let _ = tx.send(DownloadMsg::Done(result));
            ctx.request_repaint();
        });
    }

    /// 轮询下载进度/结果；完成校验后：有未保存修改先确认，否则启动安装。
    fn poll_download(&mut self) {
        loop {
            let msg = match &self.update_download {
                None => return,
                Some(d) => match d.rx.try_recv() {
                    Ok(m) => m,
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => {
                        self.update_download = None;
                        self.download_error = Some("下载线程异常结束".to_owned());
                        return;
                    }
                },
            };
            match msg {
                DownloadMsg::Progress(p) => {
                    if let Some(d) = &mut self.update_download {
                        d.progress = p;
                    }
                }
                DownloadMsg::Done(result) => {
                    self.update_download = None;
                    match result {
                        Ok(path) => {
                            if self.any_dirty() {
                                // 启动安装前先确认未保存修改，不直接丢数据。
                                self.pending_installer = Some(path);
                            } else {
                                self.launch_pending_installer(path);
                            }
                        }
                        Err(DownloadError::Cancelled) => {
                            // 取消回弹窗，可重新下载/稍后/跳过。
                            self.message = "已取消下载更新".to_owned();
                        }
                        Err(DownloadError::Failed(e)) => {
                            self.download_error = Some(e);
                        }
                    }
                    return;
                }
            }
        }
    }

    /// 启动已校验安装包；成功关弹窗提示，失败留弹窗给浏览器兜底。
    fn launch_pending_installer(&mut self, path: PathBuf) {
        match update::launch_installer(&path) {
            Ok(()) => {
                self.update_dialog = None;
                self.pending_installer = None;
                self.download_error = None;
                self.update_state.remind_next_launch = false;
                update::save_state(&self.update_state);
                self.info_dialog = Some((
                    "更新已下载".to_owned(),
                    "安装程序已启动，按提示完成安装。如安装程序提示关闭 TxtLens，\n请先保存当前文件、关闭 TxtLens 后再继续安装。".to_owned(),
                ));
            }
            Err(e) => {
                self.download_error = Some(e);
            }
        }
    }

    /// 更新对话框：新版本号、发布时间、更新内容（可滚动）、应用内下载
    /// （进度/取消/失败浏览器兜底）/稍后/跳过。
    fn update_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(manifest) = self.update_dialog.clone() else {
            return;
        };
        let downloading = self.update_download.is_some();
        let mut action: Option<&str> = None;
        let pal = palette(self.dark);
        modal_card(ctx, self.dark, "update-card", UPDATE_CARD_WIDTH, |ui| {
            dialog_title(ui, &pal, "发现新版本");
            ui.add_space(4.0);
            let mut subtitle = format!(
                "TxtLens v{}（当前 v{}）",
                manifest.version.trim_start_matches('v'),
                CURRENT_VERSION
            );
            if !manifest.published_at.is_empty() {
                subtitle.push_str(&format!(" · {}", manifest.published_at));
            }
            ui.label(
                egui::RichText::new(subtitle)
                    .size(13.0)
                    .color(pal.secondary),
            );
            ui.add_space(12.0);
            egui::ScrollArea::vertical()
                .max_height(160.0)
                .show(ui, |ui| {
                    let notes = if manifest.notes.is_empty() {
                        "（无更新说明）"
                    } else {
                        &manifest.notes
                    };
                    ui.label(egui::RichText::new(notes).size(13.0).color(pal.text));
                });
            ui.add_space(16.0);
            if let Some(d) = &self.update_download {
                let p = d.progress;
                match p.percent() {
                    Some(pct) => {
                        ui.add(
                            egui::ProgressBar::new(pct / 100.0)
                                .show_percentage()
                                .desired_width(UPDATE_CARD_WIDTH - 40.0),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "正在下载安装包… {} / {}",
                                update::format_bytes(p.downloaded),
                                update::format_bytes(p.total.unwrap_or(0))
                            ))
                            .size(13.0)
                            .color(pal.secondary),
                        );
                    }
                    None => {
                        ui.add(
                            egui::ProgressBar::new(0.0)
                                .animate(true)
                                .desired_width(UPDATE_CARD_WIDTH - 40.0),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "正在下载安装包… 已下载 {}",
                                update::format_bytes(p.downloaded)
                            ))
                            .size(13.0)
                            .color(pal.secondary),
                        );
                    }
                }
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, &pal, "取消下载").clicked() {
                        action = Some("cancel_download");
                    }
                });
            } else if self.pending_installer.is_some() {
                ui.label(
                    egui::RichText::new("安装包已下载。当前文件有未保存的修改，安装前请先处理。")
                        .size(13.0)
                        .color(pal.text),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if text_button(ui, &pal, "取消").clicked() {
                        action = Some("cancel_install");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, &pal, "保存并安装").clicked() {
                            action = Some("save_and_install");
                        }
                        if secondary_button(ui, &pal, "放弃修改").clicked() {
                            action = Some("discard_and_install");
                        }
                    });
                });
            } else if let Some(err) = &self.download_error {
                ui.label(
                    egui::RichText::new(format!("下载失败：{err}"))
                        .size(13.0)
                        .color(pal.error),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if text_button(ui, &pal, "稍后提醒").clicked() {
                        action = Some("later");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, &pal, "重试下载").clicked() {
                            action = Some("download");
                        }
                        if secondary_button(ui, &pal, "浏览器下载").clicked() {
                            action = Some("browser_download");
                        }
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    if text_button(ui, &pal, "跳过此版本").clicked() {
                        action = Some("skip");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, &pal, "立即下载").clicked() {
                            action = Some("download");
                        }
                        if secondary_button(ui, &pal, "稍后提醒").clicked() {
                            action = Some("later");
                        }
                    });
                });
            }
        });
        // Esc：下载中等同取消下载，其余等同稍后提醒。
        if action.is_none() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = Some(if downloading {
                "cancel_download"
            } else {
                "later"
            });
        }
        match action {
            Some("download") => self.start_download(ctx, &manifest),
            Some("cancel_download") => {
                if let Some(d) = &self.update_download {
                    d.cancel.store(true, Ordering::Relaxed);
                }
            }
            Some("browser_download") => match update::open_download_url(&manifest.download_url) {
                Ok(()) => {
                    self.update_dialog = None;
                    self.download_error = None;
                    self.update_state.remind_next_launch = false;
                    update::save_state(&self.update_state);
                }
                Err(e) => self.download_error = Some(e),
            },
            Some("save_and_install") => {
                self.save();
                if self.any_dirty() {
                    self.download_error = Some("保存失败，请先处理未保存修改再安装".to_owned());
                    self.pending_installer = None;
                } else if let Some(path) = self.pending_installer.take() {
                    self.launch_pending_installer(path);
                }
            }
            Some("discard_and_install") => {
                if let Some(path) = self.pending_installer.take() {
                    self.launch_pending_installer(path);
                }
            }
            Some("cancel_install") => {
                self.pending_installer = None;
            }
            Some("later") => {
                self.update_dialog = None;
                self.download_error = None;
                self.pending_installer = None;
                self.update_state.remind_next_launch = true;
                update::save_state(&self.update_state);
            }
            Some("skip") => {
                self.update_dialog = None;
                self.download_error = None;
                self.pending_installer = None;
                self.update_state.skipped_version = Some(manifest.version.clone());
                self.update_state.remind_next_launch = false;
                update::save_state(&self.update_state);
            }
            _ => {}
        }
    }

    /// 信息对话框（已是最新/检查失败/关于）。
    fn info_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some((title, body)) = self.info_dialog.clone() else {
            return;
        };
        let pal = palette(self.dark);
        let width = if title.starts_with("关于") {
            360.0
        } else {
            INFO_CARD_WIDTH
        };
        let mut close = false;
        modal_card(ctx, self.dark, "info-card", width, |ui| {
            dialog_title(ui, &pal, &title);
            ui.add_space(8.0);
            ui.label(egui::RichText::new(&body).size(13.0).color(pal.secondary));
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, &pal, "确定").clicked() {
                    close = true;
                }
            });
        });
        if close || ctx.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter)) {
            self.info_dialog = None;
        }
    }

    // ---- 多标签 ----

    /// 把当前标签状态收进槽位（source 用空状态占位换出，马上会被覆盖/丢弃）。
    fn stash_current(&mut self) {
        let placeholder: Box<dyn TextSource> = Box::new(EmptySource);
        let state = TabState {
            source: std::mem::replace(&mut self.source, placeholder),
            scroll_offset: self.scroll_offset,
            h_offset: self.h_offset,
            cursor: self.cursor,
            anchor: self.anchor,
            goal_col: self.goal_col,
            ime_preedit: std::mem::take(&mut self.ime_preedit),
            find_text: std::mem::take(&mut self.find_text),
            find_open: self.find_open,
            find_cache: self.find_cache.take(),
            find_current: self.find_current,
            find_pending: self.find_pending.take(),
            replace_text: std::mem::take(&mut self.replace_text),
            replace_open: self.replace_open,
            tail: self.tail,
            tail_paused: self.tail_paused,
            tail_stamp: self.tail_stamp,
            md_preview: self.md_preview,
            md_blocks: self.md_blocks.take(),
            message: std::mem::take(&mut self.message),
        };
        if self.active_tab >= self.tabs.len() {
            self.tabs.resize_with(self.active_tab + 1, || None);
        }
        self.tabs[self.active_tab] = Some(state);
    }

    fn load_state(&mut self, state: TabState) {
        self.source = state.source;
        self.scroll_offset = state.scroll_offset;
        self.h_offset = state.h_offset;
        self.cursor = state.cursor;
        self.anchor = state.anchor;
        self.goal_col = state.goal_col;
        self.ime_preedit = state.ime_preedit;
        self.find_text = state.find_text;
        self.find_open = state.find_open;
        self.find_cache = state.find_cache;
        self.find_current = state.find_current;
        self.find_pending = state.find_pending;
        self.replace_text = state.replace_text;
        self.replace_open = state.replace_open;
        self.tail = state.tail;
        self.tail_paused = state.tail_paused;
        self.tail_stamp = state.tail_stamp;
        self.md_preview = state.md_preview;
        self.md_blocks = state.md_blocks;
        self.message = state.message;
        self.find_focused = false;
        self.want_find_focus = false;
        self.title_dirty = true;
        self.last_dirty = self.source.is_dirty();
    }

    fn switch_tab(&mut self, idx: usize) {
        if idx == self.active_tab || idx >= self.tabs.len() {
            return;
        }
        self.stash_current();
        self.active_tab = idx;
        let state = self.tabs[idx]
            .take()
            .unwrap_or_else(|| TabState::fresh(Box::new(EmptySource), String::new()));
        self.load_state(state);
    }

    /// 每个标签的路径（当前标签从 app 字段取），供打开去重。
    fn tab_paths(&self) -> Vec<Option<PathBuf>> {
        self.tabs
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                if i == self.active_tab {
                    self.source.file_path_owned()
                } else {
                    slot.as_ref().and_then(|t| t.source.file_path_owned())
                }
            })
            .collect()
    }

    fn any_dirty(&self) -> bool {
        self.source.is_dirty() || self.tabs.iter().flatten().any(|t| t.source.is_dirty())
    }

    fn record_recent(&mut self, path: PathBuf) {
        prefs::push_recent(&mut self.recent, path, update::now_unix());
        prefs::save_recent(&self.recent);
    }

    fn persist_settings(&mut self) {
        // dark 仅在用户手动切换时写入（菜单处设置），否则保持 None 跟随系统。
        self.settings.font_size = self.font_size;
        self.settings.show_line_numbers = self.show_line_numbers;
        prefs::save_settings(&self.settings);
    }

    fn shortcut_label(&self, action: Action) -> String {
        self.settings.keybindings.primary_display(action)
    }

    /// 在新标签打开文件；已打开则切到已有标签，不替换当前文档。
    fn open_path(&mut self, path: PathBuf) {
        if let Some(idx) = find_tab_by_path(&self.tab_paths(), &path) {
            self.switch_tab(idx);
            self.record_recent(path.clone());
            self.message = format!("已切换到 {}", path.display());
            return;
        }
        match CoreSource::open(&path) {
            Ok(src) => {
                if self.source.is_empty_state() && self.tabs.len() == 1 {
                    // 空状态页打开文件：直接占用当前标签，不多留一个空标签。
                } else {
                    self.stash_current();
                    self.tabs.push(None);
                    self.active_tab = self.tabs.len() - 1;
                }
                let message = format!("已打开 {}", path.display());
                self.load_state(TabState::fresh(Box::new(src), message));
                self.record_recent(path.clone());
                // .md/.markdown 自动识别并进入预览（超大文件停留编辑并提示）。
                self.auto_md_preview();
            }
            Err(e) => {
                self.message = format!("打开失败 {}：{e}", path.display());
            }
        }
    }

    fn new_tab(&mut self) {
        self.untitled_counter += 1;
        let n = self.untitled_counter;
        self.stash_current();
        self.tabs.push(None);
        self.active_tab = self.tabs.len() - 1;
        self.load_state(TabState::fresh(
            Box::new(MemorySource::new_untitled(n)),
            "新建文档，保存时选择位置".to_owned(),
        ));
    }

    /// 请求关闭标签：未保存先切过去弹确认卡片。
    fn request_close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let dirty = if idx == self.active_tab {
            self.source.is_dirty()
        } else {
            self.tabs[idx].as_ref().is_some_and(|t| t.source.is_dirty())
        };
        match close_decision(dirty) {
            CloseDecision::CloseNow => self.do_close_tab(idx),
            CloseDecision::ConfirmUnsaved => {
                self.switch_tab(idx);
                self.pending_close = Some(idx);
            }
        }
    }

    fn do_close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        // 取消被关标签的后台搜索，隔离线程结果。
        if idx == self.active_tab {
            self.cancel_search(false);
        } else if let Some(state) = &self.tabs[idx] {
            if let Some(pending) = &state.find_pending {
                pending.cancel.store(true, Ordering::Relaxed);
            }
        }
        let was_active = idx == self.active_tab;
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            // 关闭最后一个标签：回到空状态页。
            self.tabs.push(None);
            self.active_tab = 0;
            self.load_state(TabState::fresh(Box::new(EmptySource), String::new()));
            return;
        }
        let next = active_after_close(idx, self.active_tab, self.tabs.len());
        if was_active {
            self.active_tab = next;
            let state = self.tabs[next]
                .take()
                .unwrap_or_else(|| TabState::fresh(Box::new(EmptySource), String::new()));
            self.load_state(state);
        } else {
            self.active_tab = next;
        }
        self.title_dirty = true;
    }

    /// 当前文件是否为 Markdown（按扩展名自动识别）。
    fn is_markdown(&self) -> bool {
        self.source
            .file_path_owned()
            .map(|p| markdown::is_markdown_path(&p))
            .unwrap_or(false)
    }

    /// 打开 Markdown 文件时自动进入预览；超限则停留编辑并在状态栏提示。
    fn auto_md_preview(&mut self) {
        if self.is_markdown() {
            self.enter_md_preview(true);
        }
    }

    /// 进入预览：先做大文件保护判定，通过才取全文解析。
    fn enter_md_preview(&mut self, auto: bool) {
        let bytes = self.source.byte_len().unwrap_or(0);
        let lines = self.source.line_count();
        if !markdown::preview_allowed(bytes, lines) {
            self.md_preview = false;
            self.md_blocks = None;
            self.message = format!(
                "文件过大（{} MB / {} 行），Markdown 预览已禁用，停留在编辑模式",
                bytes / (1024 * 1024),
                lines
            );
            return;
        }
        self.md_blocks = Some(markdown::parse(&self.source.full_text()));
        self.md_preview = true;
        // 状态栏已有「Markdown 预览 · Ctrl+Shift+V 回编辑」常驻文案，
        // 这里不再写 message，避免两处重复拼接（真机截图实证）。
        let _ = auto;
        self.message.clear();
    }

    fn exit_md_preview(&mut self) {
        self.md_preview = false;
        self.md_blocks = None;
        self.message = "Markdown 编辑".to_owned();
    }

    /// Ctrl+Shift+V / 菜单切换；非 Markdown 文件给出提示。
    fn toggle_md_preview(&mut self) {
        if self.md_preview {
            self.exit_md_preview();
        } else if self.is_markdown() {
            self.enter_md_preview(false);
        } else {
            self.message = "当前文件不是 Markdown（.md/.markdown），无预览".to_owned();
        }
    }

    fn row_height(&self) -> f32 {
        (self.font_size * LINE_HEIGHT_FACTOR).round()
    }

    fn max_offset(&self) -> f64 {
        let total = self.source.line_count() as f64 * self.row_height() as f64;
        (total - self.last_viewport_height as f64).max(0.0)
    }

    fn clamp_offset(&mut self) {
        self.scroll_offset = self.scroll_offset.clamp(0.0, self.max_offset());
    }

    fn line_len(&self, line: usize) -> usize {
        self.source.line_text(line).chars().count()
    }

    fn clamp_pos(&self, pos: Pos) -> Pos {
        let total = self.source.line_count();
        if total == 0 {
            return (0, 0);
        }
        let line = pos.0.min(total - 1);
        (line, pos.1.min(self.line_len(line)))
    }

    fn selection(&self) -> Option<(Pos, Pos)> {
        self.anchor.and_then(|a| selection_range(a, self.cursor))
    }

    fn ensure_cursor_visible(&mut self) {
        let top = self.cursor.0 as f64 * self.row_height() as f64;
        let bottom = top + self.row_height() as f64;
        if top < self.scroll_offset {
            self.scroll_offset = top;
        } else if bottom > self.scroll_offset + self.last_viewport_height as f64 {
            self.scroll_offset = bottom - self.last_viewport_height as f64;
        }
        self.clamp_offset();
        self.follow_cursor = true;
    }

    /// 移动光标；extend 为 Shift 扩展选区。vertical 时保留 goal_col。
    fn move_cursor(&mut self, pos: Pos, extend: bool, vertical: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = self.clamp_pos(pos);
        if !vertical {
            self.goal_col = self.cursor.1;
        }
        self.ensure_cursor_visible();
    }

    fn move_vertical(&mut self, delta_lines: isize, extend: bool) {
        let total = self.source.line_count();
        if total == 0 {
            return;
        }
        let line = (self.cursor.0 as isize + delta_lines).clamp(0, total as isize - 1) as usize;
        let col = self.goal_col.min(self.line_len(line));
        self.move_cursor((line, col), extend, true);
    }

    // ---- 编辑 ----

    /// 编辑前取消进行中的搜索：既释放 core 读锁让写锁尽快拿到，
    /// 也避免旧命中行号与新内容对不上。命中缓存一并作废。
    fn before_edit(&mut self) {
        self.cancel_search(false);
        self.find_cache = None;
        self.find_current = None;
    }

    fn insert_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if !self.source.is_editable() {
            self.message = "当前无打开的文件，打开文件后可编辑".to_owned();
            return;
        }
        self.before_edit();
        if let Some((start, end)) = self.selection() {
            if let Err(e) = self.source.delete_range(start, end) {
                self.message = format!("删除选区失败：{e}");
                return;
            }
            self.cursor = start;
            self.anchor = None;
        }
        match self.source.insert_at(self.cursor, text) {
            Ok(()) => {
                self.cursor = advance_pos(self.cursor, text);
                self.goal_col = self.cursor.1;
                self.ensure_cursor_visible();
            }
            Err(e) => self.message = format!("插入失败：{e}"),
        }
    }

    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        self.before_edit();
        match self.source.delete_range(start, end) {
            Ok(()) => {
                self.cursor = start;
                self.anchor = None;
                self.goal_col = start.1;
                self.ensure_cursor_visible();
                true
            }
            Err(e) => {
                self.message = format!("删除失败：{e}");
                true
            }
        }
    }

    fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if !self.source.is_editable() || self.cursor == (0, 0) {
            return;
        }
        let prev_len = if self.cursor.0 > 0 {
            Some(self.line_len(self.cursor.0 - 1))
        } else {
            None
        };
        let target = pos_left(self.cursor, prev_len);
        self.before_edit();
        match self.source.delete_range(target, self.cursor) {
            Ok(()) => {
                self.cursor = target;
                self.goal_col = target.1;
                self.ensure_cursor_visible();
            }
            Err(e) => self.message = format!("删除失败：{e}"),
        }
    }

    fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        if !self.source.is_editable() {
            return;
        }
        let total = self.source.line_count();
        if total == 0 {
            return;
        }
        let target = pos_right(
            self.cursor,
            self.line_len(self.cursor.0),
            self.cursor.0 + 1 < total,
        );
        if target == self.cursor {
            return;
        }
        self.before_edit();
        if let Err(e) = self.source.delete_range(self.cursor, target) {
            self.message = format!("删除失败：{e}");
        }
    }

    fn open_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new().set_title("打开文件").pick_file() {
            self.open_path(path);
        }
    }

    fn set_font_size(&mut self, size: f32) {
        let old_row = self.row_height();
        self.font_size = clamp_font_size(size);
        if (self.settings.font_size - self.font_size).abs() > f32::EPSILON {
            self.persist_settings();
        }
        // 保持视口顶部行不变，避免缩放时画面跳走。
        let top_line = self.scroll_offset / old_row as f64;
        self.scroll_offset = top_line * self.row_height() as f64;
        self.clamp_offset();
        self.ensure_cursor_visible();
    }

    fn save(&mut self) {
        if !self.source.is_editable() {
            self.message = "当前无打开的文件，无需保存".to_owned();
            return;
        }
        // 保存要拿写锁，先取消搜索释放读锁。
        self.cancel_search(false);
        if self.source.file_path_owned().is_none() {
            // 新建空标签首次保存：另存为对话框，保存后标题更新为文件名。
            if let Some(path) = rfd::FileDialog::new()
                .set_title("另存为")
                .set_file_name("未命名.txt")
                .save_file()
            {
                match self.source.save_as(&path) {
                    Ok(()) => {
                        self.record_recent(path.clone());
                        self.message = format!("已保存 {}", path.display());
                        if self.is_markdown() {
                            self.auto_md_preview();
                        }
                    }
                    Err(e) => self.message = format!("保存失败：{e}（编辑内容还在，可重试）"),
                }
            }
            self.title_dirty = true;
            return;
        }
        match self.source.save() {
            Ok(()) => self.message = "已保存".to_owned(),
            Err(e) => self.message = format!("保存失败：{e}（编辑内容还在，可重试）"),
        }
        self.title_dirty = true;
    }

    fn undo(&mut self) {
        self.before_edit();
        if self.source.undo() {
            self.anchor = None;
            self.cursor = self.clamp_pos(self.cursor);
            self.goal_col = self.cursor.1;
            self.ensure_cursor_visible();
            self.message = "已撤销".to_owned();
        } else {
            self.message = "没有可撤销的编辑".to_owned();
        }
    }

    fn redo(&mut self) {
        self.before_edit();
        if self.source.redo() {
            self.anchor = None;
            self.cursor = self.clamp_pos(self.cursor);
            self.goal_col = self.cursor.1;
            self.ensure_cursor_visible();
            self.message = "已重做".to_owned();
        } else {
            self.message = "没有可重做的编辑".to_owned();
        }
    }

    fn copy_selection(&mut self, ctx: &egui::Context) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        match self.source.text_range(start, end) {
            Some(text) => {
                let n = text.chars().count();
                ctx.copy_text(text);
                self.message = format!("已复制 {n} 个字符");
                true
            }
            None => {
                self.message = "选区过大，未复制".to_owned();
                false
            }
        }
    }

    // ---- 查找 ----

    fn open_find(&mut self) {
        self.find_open = true;
        self.want_find_focus = true;
        // 已有关键词且无缓存时立即搜索，计数马上能显示。
        if !self.find_text.is_empty()
            && self.find_cache.as_ref().map(|(n, _)| n) != Some(&self.find_text)
            && self.find_pending.is_none()
        {
            self.start_search(0);
        }
    }

    fn close_find(&mut self, ctx: &egui::Context) {
        self.find_open = false;
        self.find_focused = false;
        if let Some(id) = self.find_id {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
    }

    /// 跳到缓存中第 idx 处命中（定位到命中列）。
    fn jump_to_index(&mut self, idx: usize) {
        let Some((_, hits)) = &self.find_cache else {
            return;
        };
        let Some(hit) = hits.get(idx).copied() else {
            return;
        };
        self.find_current = Some(idx);
        self.cursor = (hit.line, hit.col);
        self.anchor = None;
        self.goal_col = hit.col;
        self.ensure_cursor_visible();
    }

    /// dir=1 下一个，-1 上一个；无缓存则先后台搜索、完成后跳。
    fn find_step(&mut self, dir: i32) {
        if self.find_text.is_empty() {
            return;
        }
        if let Some((needle, hits)) = &self.find_cache {
            if *needle == self.find_text {
                if let Some(idx) = hit_index(hits, self.cursor, self.find_current, dir) {
                    self.jump_to_index(idx);
                }
                return;
            }
        }
        if let Some(pending) = &mut self.find_pending {
            if pending.needle == self.find_text {
                pending.jump_dir = dir;
                return;
            }
        }
        self.start_search(dir);
    }

    fn start_search(&mut self, jump_dir: i32) {
        self.cancel_search(false);
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU8::new(0));
        self.source.spawn_search(
            self.find_text.clone(),
            SEARCH_LIMIT,
            Arc::clone(&cancel),
            Arc::clone(&progress),
            tx,
        );
        self.find_pending = Some(PendingSearch {
            needle: self.find_text.clone(),
            rx,
            cancel,
            progress,
            jump_dir,
        });
    }

    /// 查找框文字变化：作废旧结果并自动搜索（不跳转，只更新计数/高亮）。
    fn on_find_text_changed(&mut self) {
        self.find_current = None;
        if self.find_text.is_empty() {
            self.cancel_search(false);
            self.find_cache = None;
            return;
        }
        self.start_search(0);
    }

    fn poll_search(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.find_pending else {
            return;
        };
        match pending.rx.try_recv() {
            Ok(Some(hits)) => {
                let needle = pending.needle.clone();
                let jump_dir = pending.jump_dir;
                self.find_pending = None;
                if needle == self.find_text {
                    self.find_cache = Some((needle, hits));
                    if jump_dir != 0 {
                        if let Some((_, hits)) = &self.find_cache {
                            let idx = hit_index(hits, self.cursor, None, jump_dir);
                            if let Some(idx) = idx {
                                self.jump_to_index(idx);
                            }
                        }
                    } else {
                        // 输入中自动搜索：把当前处对齐到光标处/之后第一处，只计数不跳。
                        self.find_current = self.find_cache.as_ref().and_then(|(_, hits)| {
                            hits.iter()
                                .position(|h| (h.line, h.col) >= self.cursor)
                                .or(if hits.is_empty() { None } else { Some(0) })
                        });
                    }
                }
            }
            Ok(None) => {
                self.find_pending = None;
                self.message = "已取消搜索".to_owned();
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(TryRecvError::Disconnected) => {
                self.find_pending = None;
                self.message = "搜索失败：后台线程异常退出".to_owned();
            }
        }
    }

    fn cancel_search(&mut self, announce: bool) {
        if let Some(pending) = self.find_pending.take() {
            pending.cancel.store(true, Ordering::Relaxed);
            if announce {
                self.message = "正在取消搜索…".to_owned();
            }
        }
    }

    // ---- 查找替换 ----

    fn open_replace(&mut self) {
        self.replace_open = true;
        self.open_find();
    }

    /// 替换当前命中并跳到下一处；无当前命中则先定位下一处。
    fn replace_current(&mut self) {
        if self.find_text.is_empty() || !self.source.is_editable() {
            return;
        }
        let hit = self
            .find_current
            .and_then(|idx| {
                self.find_cache
                    .as_ref()
                    .and_then(|(_, hits)| hits.get(idx).copied())
            })
            .filter(|h| (h.line, h.col) == self.cursor);
        let Some(hit) = hit else {
            self.find_step(1);
            return;
        };
        let needle_chars = self.find_text.chars().count();
        let end = (hit.line, hit.col + needle_chars);
        let replacement = self.replace_text.clone();
        self.before_edit();
        match self
            .source
            .replace_range((hit.line, hit.col), end, &replacement)
        {
            Ok(()) => {
                self.cursor = advance_pos((hit.line, hit.col), &replacement);
                self.anchor = None;
                self.goal_col = self.cursor.1;
                self.message = "已替换 1 处".to_owned();
                // 刷新命中并定位下一处。
                self.start_search(1);
            }
            Err(e) => self.message = format!("替换失败：{e}"),
        }
    }

    fn replace_all(&mut self) {
        if self.find_text.is_empty() || !self.source.is_editable() || self.replace_pending.is_some()
        {
            return;
        }
        self.before_edit();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU8::new(0));
        self.source.spawn_replace_all(
            self.find_text.clone(),
            self.replace_text.clone(),
            REPLACE_LIMIT,
            Arc::clone(&cancel),
            Arc::clone(&progress),
            tx,
        );
        self.replace_pending = Some(PendingReplace {
            rx,
            cancel,
            progress,
        });
    }

    fn poll_replace(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.replace_pending else {
            return;
        };
        match pending.rx.try_recv() {
            Ok(Ok(n)) => {
                self.replace_pending = None;
                self.cursor = self.clamp_pos(self.cursor);
                self.anchor = None;
                self.message = format!("已全部替换 {n} 处（一次撤销可还原）");
                self.start_search(0);
            }
            Ok(Err(e)) => {
                self.replace_pending = None;
                self.message = e;
                self.start_search(0);
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(TryRecvError::Disconnected) => {
                self.replace_pending = None;
                self.message = "全部替换失败：后台线程异常退出".to_owned();
            }
        }
    }

    // ---- 日志尾随 ----

    fn toggle_tail(&mut self) {
        self.tail = !self.tail;
        self.tail_paused = false;
        self.tail_stamp = self.file_stamp();
        if self.tail {
            self.scroll_offset = self.max_offset();
            self.message = "尾随已开启：文件追加时自动滚到底部".to_owned();
        } else {
            self.message = "尾随已关闭".to_owned();
        }
    }

    fn file_stamp(&self) -> Option<(u64, Option<std::time::SystemTime>)> {
        let path = self.source.file_path_owned()?;
        let meta = std::fs::metadata(path).ok()?;
        Some((meta.len(), meta.modified().ok()))
    }

    /// 每 500ms 轮询 mtime+size（不引入 notify 依赖）；追加增量索引、
    /// 截断/轮转重载，未保存修改时绝不覆盖。
    fn poll_tail(&mut self, ctx: &egui::Context) {
        if !self.tail {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        let now = std::time::Instant::now();
        if self
            .tail_last_poll
            .is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(450))
        {
            return;
        }
        self.tail_last_poll = Some(now);
        let Some(stamp) = self.file_stamp() else {
            return;
        };
        if self.tail_stamp == Some(stamp) {
            return;
        }
        let force_reload = self.tail_stamp.is_some_and(|(size, _)| size == stamp.0);
        self.tail_stamp = Some(stamp);
        if self.source.is_dirty() {
            if !self.tail_paused {
                self.message = "文件已变化，但有未保存修改，尾随未覆盖".to_owned();
            }
            return;
        }
        self.cancel_search(false);
        match self.source.refresh_external(force_reload) {
            Ok(txtlens_core::RefreshOutcome::Unchanged) => {}
            Ok(outcome) => {
                self.find_cache = None;
                self.find_current = None;
                self.cursor = self.clamp_pos(self.cursor);
                if !self.tail_paused {
                    self.scroll_offset = self.max_offset();
                }
                self.message = match outcome {
                    txtlens_core::RefreshOutcome::Appended { .. } => {
                        format!("尾随：已追加，共 {} 行", self.source.line_count())
                    }
                    txtlens_core::RefreshOutcome::Reloaded => {
                        "尾随：文件已截断/轮转，已重载".to_owned()
                    }
                    txtlens_core::RefreshOutcome::Unchanged => String::new(),
                };
            }
            Err(e) => {
                self.message = format!("尾随刷新失败：{e}");
            }
        }
    }

    /// 用户滚动后更新尾随暂停态：上滚暂停、滚回底部恢复。
    fn note_user_scroll(&mut self) {
        if self.tail {
            self.tail_paused = self.scroll_offset < self.max_offset() - 1.0;
        }
    }

    // ---- 输入 ----

    fn handle_events(&mut self, ctx: &egui::Context) {
        if !self.find_open {
            self.find_focused = false;
        }
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            match event {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if self.recording.is_some() {
                        self.capture_recording(key, modifiers);
                    } else {
                        self.handle_key(key, modifiers);
                    }
                }
                Event::Text(_) if self.md_preview && !self.find_focused => {
                    self.message = MD_PREVIEW_HINT.to_owned();
                }
                Event::Text(text)
                    if !self.find_focused && !self.md_preview && !self.shortcuts_open =>
                {
                    // 控制字符不插入（回车/Tab 走 Key 事件）。
                    let text: String = text.chars().filter(|c| !c.is_control()).collect();
                    self.insert_text(&text);
                }
                Event::Ime(_) if self.md_preview && !self.find_focused => {
                    self.message = MD_PREVIEW_HINT.to_owned();
                }
                Event::Ime(ime)
                    if !self.find_focused && !self.md_preview && !self.shortcuts_open =>
                {
                    match ime {
                        ImeEvent::Commit(text) => {
                            self.ime_preedit.clear();
                            self.insert_text(&text);
                        }
                        ImeEvent::Preedit(text) => self.ime_preedit = text,
                        ImeEvent::Enabled => {}
                        ImeEvent::Disabled => self.ime_preedit.clear(),
                    }
                }
                Event::Copy if !self.find_focused && !self.md_preview && !self.shortcuts_open => {
                    self.copy_selection(ctx);
                }
                Event::Cut if !self.find_focused && !self.md_preview && !self.shortcuts_open => {
                    if self.copy_selection(ctx) {
                        self.delete_selection();
                    }
                }
                Event::Paste(_) if self.md_preview && !self.find_focused => {
                    self.message = MD_PREVIEW_HINT.to_owned();
                }
                Event::Paste(text)
                    if !self.find_focused && !self.md_preview && !self.shortcuts_open =>
                {
                    let text = text.replace("\r\n", "\n").replace('\r', "\n");
                    self.insert_text(&text);
                }
                _ => {}
            }
        }
    }

    /// 录制模式捕获组合键：Esc 取消；无修饰普通键拒绝；冲突弹覆盖确认。
    fn capture_recording(&mut self, key: Key, modifiers: Modifiers) {
        let Some(action) = self.recording else {
            return;
        };
        if key == Key::Escape {
            self.recording = None;
            return;
        }
        // egui 不为纯修饰键发 Key 事件，无需过滤。
        let binding = Binding::from_event(key, modifiers);
        if !binding.is_bindable() {
            self.message = "快捷键需带 Ctrl/Cmd 或 Alt（或功能键），避免劫持打字".to_owned();
            return;
        }
        self.recording = None;
        match self
            .settings
            .keybindings
            .set_binding(action, binding, false)
        {
            Ok(()) => {
                self.persist_settings();
                self.message = format!("「{}」已设为 {}", action.label(), binding.display());
            }
            Err(other) => {
                self.conflict_pending = Some((action, binding, other));
            }
        }
    }

    fn run_action(&mut self, action: Action, shift: bool) {
        match action {
            Action::NewTab => self.new_tab(),
            Action::Open => self.open_dialog(),
            Action::Save => self.save(),
            Action::CloseTab => self.request_close_tab(self.active_tab),
            Action::Undo => {
                if !self.find_focused {
                    self.undo();
                }
            }
            Action::Redo => {
                if !self.find_focused {
                    self.redo();
                }
            }
            Action::SelectAll => {
                if !self.find_focused {
                    let total = self.source.line_count();
                    if total > 0 {
                        self.anchor = Some((0, 0));
                        self.cursor = (total - 1, self.line_len(total - 1));
                        self.goal_col = self.cursor.1;
                    }
                }
            }
            Action::Find => self.open_find(),
            Action::Replace => self.open_replace(),
            Action::ToggleMarkdown => self.toggle_md_preview(),
            Action::ToggleTail => self.toggle_tail(),
            Action::ZoomIn => self.set_font_size(self.font_size + 1.0),
            Action::ZoomOut => self.set_font_size(self.font_size - 1.0),
            Action::ZoomReset => self.set_font_size(DEFAULT_FONT_SIZE),
            Action::NextTab => {
                let n = self.tabs.len();
                if n > 1 {
                    self.switch_tab((self.active_tab + 1) % n);
                }
            }
            Action::PrevTab => {
                let n = self.tabs.len();
                if n > 1 {
                    self.switch_tab((self.active_tab + n - 1) % n);
                }
            }
            Action::DocStart => {
                if !self.find_focused {
                    self.move_cursor((0, 0), shift, false);
                }
            }
            Action::DocEnd => {
                if !self.find_focused {
                    let total = self.source.line_count();
                    if total > 0 {
                        let last = total - 1;
                        let col = self.line_len(last);
                        self.move_cursor((last, col), shift, false);
                    }
                }
            }
        }
    }

    fn handle_key(&mut self, key: Key, modifiers: Modifiers) {
        // 快捷键一览弹窗打开时只响应 Esc（录制捕获在 handle_events）。
        if self.shortcuts_open {
            if key == Key::Escape && self.conflict_pending.is_none() {
                self.shortcuts_open = false;
            }
            return;
        }
        // 绑定表查询（自定义快捷键），不再硬编码组合键。
        // Ctrl/Cmd+1..9 跳标签为固定绑定（不在自定义表内）。
        if modifiers.command && !modifiers.shift && !modifiers.alt {
            let tab_idx = match key {
                Key::Num1 => Some(0),
                Key::Num2 => Some(1),
                Key::Num3 => Some(2),
                Key::Num4 => Some(3),
                Key::Num5 => Some(4),
                Key::Num6 => Some(5),
                Key::Num7 => Some(6),
                Key::Num8 => Some(7),
                Key::Num9 => Some(8),
                _ => None,
            };
            if let Some(idx) = tab_idx {
                if idx < self.tabs.len() {
                    self.switch_tab(idx);
                }
                return;
            }
        }
        let binding = Binding::from_event(key, modifiers);
        if let Some(action) = self.settings.keybindings.action_for(binding) {
            // Markdown 预览：只放行切换/保存/字号/查找替换，编辑动作不误触。
            if self.md_preview
                && !matches!(
                    action,
                    Action::ToggleMarkdown
                        | Action::Save
                        | Action::ZoomIn
                        | Action::ZoomOut
                        | Action::ZoomReset
                        | Action::NewTab
                        | Action::CloseTab
                        | Action::NextTab
                        | Action::PrevTab
                )
            {
                return;
            }
            self.run_action(action, modifiers.shift);
            return;
        }
        if self.md_preview {
            if key == Key::Escape {
                self.exit_md_preview();
            }
            return;
        }
        if modifiers.command || modifiers.alt {
            return;
        }
        if self.find_focused {
            return;
        }
        let shift = modifiers.shift;
        let page = ((self.last_viewport_height / self.row_height()) as usize).max(1) as isize;
        match key {
            Key::ArrowLeft => {
                if !shift {
                    if let Some((start, _)) = self.selection() {
                        self.move_cursor(start, false, false);
                        return;
                    }
                }
                let prev_len = if self.cursor.0 > 0 {
                    Some(self.line_len(self.cursor.0 - 1))
                } else {
                    None
                };
                let target = pos_left(self.cursor, prev_len);
                self.move_cursor(target, shift, false);
            }
            Key::ArrowRight => {
                if !shift {
                    if let Some((_, end)) = self.selection() {
                        self.move_cursor(end, false, false);
                        return;
                    }
                }
                let total = self.source.line_count();
                let target = pos_right(
                    self.cursor,
                    self.line_len(self.cursor.0),
                    self.cursor.0 + 1 < total,
                );
                self.move_cursor(target, shift, false);
            }
            Key::ArrowUp => self.move_vertical(-1, shift),
            Key::ArrowDown => self.move_vertical(1, shift),
            Key::PageUp => self.move_vertical(-page, shift),
            Key::PageDown => self.move_vertical(page, shift),
            Key::Home => self.move_cursor((self.cursor.0, 0), shift, false),
            Key::End => {
                let col = self.line_len(self.cursor.0);
                self.move_cursor((self.cursor.0, col), shift, false);
            }
            Key::Backspace => self.backspace(),
            Key::Delete => self.delete_forward(),
            Key::Enter => self.insert_text("\n"),
            Key::Tab => self.insert_text("\t"),
            Key::Escape => {
                if self.find_pending.is_some() {
                    self.cancel_search(true);
                } else {
                    self.anchor = None;
                    self.ime_preedit.clear();
                }
            }
            _ => {}
        }
    }
}

/// 插入文本后光标的新位置。
fn advance_pos(pos: Pos, text: &str) -> Pos {
    let mut line = pos.0;
    let mut col = pos.1;
    for ch in text.chars() {
        if ch == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// 光标左移一格；行首则去上一行行尾（prev_line_len 为上一行字符数）。
fn pos_left(pos: Pos, prev_line_len: Option<usize>) -> Pos {
    if pos.1 > 0 {
        (pos.0, pos.1 - 1)
    } else if let Some(len) = prev_line_len {
        (pos.0 - 1, len)
    } else {
        pos
    }
}

/// 光标右移一格；行尾则去下一行行首。
fn pos_right(pos: Pos, cur_line_len: usize, has_next: bool) -> Pos {
    if pos.1 < cur_line_len {
        (pos.0, pos.1 + 1)
    } else if has_next {
        (pos.0 + 1, 0)
    } else {
        pos
    }
}

/// 锚点与光标构成的选区（已排序）；重合时无选区。
fn selection_range(anchor: Pos, cursor: Pos) -> Option<(Pos, Pos)> {
    if anchor == cursor {
        None
    } else if anchor < cursor {
        Some((anchor, cursor))
    } else {
        Some((cursor, anchor))
    }
}

/// 给定滚动偏移与视口高度，算出需要渲染的行范围（虚拟滚动核心）。
fn visible_range(offset: f64, viewport_height: f32, total: usize, row_height: f32) -> Range<usize> {
    if total == 0 {
        return 0..0;
    }
    let first = ((offset / row_height as f64).floor() as usize).min(total - 1);
    let count = (viewport_height / row_height).ceil() as usize + 2;
    first..(first + count).min(total)
}

/// 一行排版后第 col 列的 x 坐标（相对行首）。
fn col_x(galley: &egui::Galley, col: usize) -> f32 {
    match galley.rows.first() {
        Some(row) => row
            .glyphs
            .get(col)
            .map(|g| g.pos.x)
            .unwrap_or_else(|| galley.size().x),
        None => 0.0,
    }
}

/// 点击 x 坐标（相对行首）落在哪一列：取最近的字形边界。
fn col_at_x(galley: &egui::Galley, rel_x: f32) -> usize {
    let Some(row) = galley.rows.first() else {
        return 0;
    };
    for (i, glyph) in row.glyphs.iter().enumerate() {
        if rel_x < glyph.pos.x + glyph.advance_width / 2.0 {
            return i;
        }
    }
    row.glyphs.len()
}

/// 下一个/上一个命中的下标（回绕）。有当前命中时顺次移动；
/// 否则按光标位置找 dir 方向最近一处。
fn hit_index(hits: &[Hit], cursor: Pos, current: Option<usize>, dir: i32) -> Option<usize> {
    if hits.is_empty() {
        return None;
    }
    if let Some(cur) = current.filter(|&i| i < hits.len()) {
        let n = hits.len() as i64;
        return Some((cur as i64 + dir as i64).rem_euclid(n) as usize);
    }
    if dir >= 0 {
        Some(
            hits.iter()
                .position(|h| (h.line, h.col) > cursor)
                .unwrap_or(0),
        )
    } else {
        Some(
            hits.iter()
                .rposition(|h| (h.line, h.col) < cursor)
                .unwrap_or(hits.len() - 1),
        )
    }
}

/// 查找弹窗计数文案。
fn find_count_label(total: Option<usize>, current: Option<usize>, searching: bool) -> String {
    if searching {
        return "搜索中…".to_owned();
    }
    match (total, current) {
        (None, _) => String::new(),
        (Some(0), _) => "无结果".to_owned(),
        (Some(n), Some(k)) => format!("第 {}/{n} 处", k + 1),
        (Some(n), None) => format!("{n} 处"),
    }
}

/// 行号栏宽：位数 × 12px 实测单数字宽 + 左右各 8px padding，最小 36px。
fn gutter_width_for(digits: usize, digit_width: f32) -> f32 {
    (digits as f32 * digit_width + 16.0).max(36.0)
}

fn clamp_font_size(size: f32) -> f32 {
    size.clamp(12.0, 24.0)
}

/// 主题色板：Apple 系统色（docs/DESIGN.md §2）。主文字不纯黑、
/// 行号三级灰退后、光标系统蓝、分隔线 hairline。
struct Palette {
    bg: Color32,
    chrome_bg: Color32,
    gutter_text: Color32,
    gutter_current: Color32,
    divider: Color32,
    text: Color32,
    secondary: Color32,
    current_line: Color32,
    selection: Color32,
    hit: Color32,
    hit_current: Color32,
    cursor: Color32,
    scrollbar_thumb: Color32,
    scrollbar_thumb_hover: Color32,
    accent: Color32,
    error: Color32,
    input_bg: Color32,
    syn_keyword: Color32,
    syn_string: Color32,
    syn_number: Color32,
    syn_comment: Color32,
}

impl Palette {
    fn token_color(&self, kind: TokenKind) -> Color32 {
        match kind {
            TokenKind::Keyword => self.syn_keyword,
            TokenKind::Str => self.syn_string,
            TokenKind::Number => self.syn_number,
            TokenKind::Comment => self.syn_comment,
        }
    }
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: Color32::from_rgb(0x1E, 0x1E, 0x1E),
            chrome_bg: Color32::from_rgb(0x2C, 0x2C, 0x2E),
            gutter_text: Color32::from_rgb(0x63, 0x63, 0x66),
            gutter_current: Color32::from_rgb(0xAE, 0xAE, 0xB2),
            divider: Color32::from_white_alpha(31),
            text: Color32::from_rgb(0xE8, 0xE8, 0xED),
            secondary: Color32::from_rgb(0x98, 0x98, 0x9F),
            current_line: Color32::from_rgb(0x2A, 0x2A, 0x2C),
            selection: Color32::from_rgba_unmultiplied(10, 132, 255, 97),
            hit: Color32::from_rgba_unmultiplied(255, 214, 10, 71),
            hit_current: Color32::from_rgb(0xFF, 0xD6, 0x0A),
            cursor: Color32::from_rgb(0x0A, 0x84, 0xFF),
            scrollbar_thumb: Color32::from_white_alpha(71),
            scrollbar_thumb_hover: Color32::from_white_alpha(115),
            accent: Color32::from_rgb(0x0A, 0x84, 0xFF),
            error: Color32::from_rgb(0xFF, 0x45, 0x3A),
            input_bg: Color32::from_rgb(0x3A, 0x3A, 0x3C),
            // Xcode 深色语法色：关键字粉紫、字符串橙红、数字橙、注释灰。
            syn_keyword: Color32::from_rgb(0xFC, 0x5F, 0xA3),
            syn_string: Color32::from_rgb(0xFC, 0x6A, 0x5D),
            syn_number: Color32::from_rgb(0xD0, 0xB8, 0xF5),
            syn_comment: Color32::from_rgb(0x6C, 0x79, 0x86),
        }
    } else {
        Palette {
            bg: Color32::WHITE,
            chrome_bg: Color32::from_rgb(0xF6, 0xF6, 0xF6),
            gutter_text: Color32::from_rgb(0xAE, 0xAE, 0xB2),
            gutter_current: Color32::from_rgb(0x6E, 0x6E, 0x73),
            divider: Color32::from_rgb(0xE5, 0xE5, 0xE5),
            text: Color32::from_rgb(0x2C, 0x2C, 0x2E),
            secondary: Color32::from_rgb(0x6E, 0x6E, 0x73),
            current_line: Color32::from_rgb(0xF5, 0xF5, 0xF7),
            selection: Color32::from_rgb(0xB4, 0xD7, 0xFF),
            hit: Color32::from_rgb(0xFF, 0xF3, 0xB0),
            hit_current: Color32::from_rgb(0xFF, 0xD6, 0x0A),
            cursor: Color32::from_rgb(0x00, 0x7A, 0xFF),
            scrollbar_thumb: Color32::from_black_alpha(64),
            scrollbar_thumb_hover: Color32::from_black_alpha(102),
            accent: Color32::from_rgb(0x00, 0x7A, 0xFF),
            error: Color32::from_rgb(0xFF, 0x3B, 0x30),
            input_bg: Color32::from_rgb(0xF0, 0xF0, 0xF2),
            // Xcode 浅色语法色：关键字蓝紫、字符串红棕、数字蓝、注释灰。
            syn_keyword: Color32::from_rgb(0x9B, 0x23, 0x93),
            syn_string: Color32::from_rgb(0xC4, 0x1A, 0x16),
            syn_number: Color32::from_rgb(0x1C, 0x00, 0xCF),
            syn_comment: Color32::from_rgb(0x5D, 0x6C, 0x79),
        }
    }
}

/// 苹果式模态卡片：半透明遮罩 + 居中圆角 16 卡片，无灰色标题栏。
fn modal_card(
    ctx: &egui::Context,
    dark: bool,
    id: &str,
    width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let pal = palette(dark);
    egui::Area::new(egui::Id::new(format!("{id}-dim")))
        .fixed_pos(Pos2::ZERO)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            let rect = ctx.screen_rect();
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(46));
            ui.allocate_rect(rect, Sense::click());
        });
    let mut frame = egui::Frame::none()
        .fill(if dark { pal.chrome_bg } else { pal.bg })
        .rounding(DIALOG_RADIUS)
        .stroke(Stroke::new(
            0.5_f32,
            if dark {
                Color32::from_white_alpha(26)
            } else {
                Color32::from_black_alpha(20)
            },
        ))
        .inner_margin(egui::Margin::same(20.0));
    frame.shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 12.0),
        blur: 40.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if dark { 120 } else { 51 }),
    };
    egui::Area::new(egui::Id::new(id))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            frame.show(ui, |ui| {
                ui.set_width(width - 40.0);
                add_contents(ui);
            });
        });
}

fn dialog_title(ui: &mut egui::Ui, pal: &Palette, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .size(17.0)
            .strong()
            .color(pal.text),
    );
}

fn primary_button(ui: &mut egui::Ui, pal: &Palette, text: &str) -> egui::Response {
    ui.add_sized(
        [92.0, DIALOG_BUTTON_HEIGHT],
        egui::Button::new(egui::RichText::new(text).size(13.0).color(Color32::WHITE))
            .fill(pal.accent)
            .rounding(8.0),
    )
}

fn secondary_button(ui: &mut egui::Ui, pal: &Palette, text: &str) -> egui::Response {
    ui.add_sized(
        [92.0, DIALOG_BUTTON_HEIGHT],
        egui::Button::new(egui::RichText::new(text).size(13.0).color(pal.text))
            .fill(pal.input_bg)
            .rounding(8.0),
    )
}

fn text_button(ui: &mut egui::Ui, pal: &Palette, text: &str) -> egui::Response {
    ui.add_sized(
        [92.0, DIALOG_BUTTON_HEIGHT],
        egui::Button::new(egui::RichText::new(text).size(13.0).color(pal.secondary))
            .fill(Color32::TRANSPARENT)
            .rounding(8.0),
    )
}

fn apply_theme(ctx: &egui::Context, dark: bool) {
    let pal = palette(dark);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    // Apple 几何：弹窗圆角 12、下拉菜单 8、控件 6（DESIGN §3/§5）。
    visuals.window_rounding = 12.0.into();
    visuals.menu_rounding = 8.0.into();
    visuals.window_fill = if dark { pal.chrome_bg } else { pal.bg };
    visuals.panel_fill = pal.chrome_bg;
    visuals.faint_bg_color = pal.input_bg;
    visuals.extreme_bg_color = pal.input_bg;
    visuals.code_bg_color = pal.input_bg;
    visuals.hyperlink_color = pal.accent;
    visuals.error_fg_color = pal.error;
    visuals.selection.bg_fill = pal.selection;
    visuals.selection.stroke.color = pal.text;
    visuals.window_stroke = Stroke::new(
        0.5_f32,
        if dark {
            Color32::from_white_alpha(26)
        } else {
            Color32::from_black_alpha(20)
        },
    );
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 8.0),
        blur: 32.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if dark { 100 } else { 41 }),
    };
    visuals.window_shadow = visuals.popup_shadow;
    for w in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        w.rounding = 6.0.into();
        w.fg_stroke.color = pal.text;
    }
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.divider);
    visuals.widgets.inactive.bg_fill = pal.input_bg;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.hovered.bg_fill = if dark {
        Color32::from_white_alpha(18)
    } else {
        Color32::from_black_alpha(13)
    };
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.active.bg_fill = if dark {
        Color32::from_white_alpha(28)
    } else {
        Color32::from_black_alpha(20)
    };
    visuals.widgets.open.bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.open.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style.spacing.menu_margin = egui::Margin::same(6.0);
        style.spacing.window_margin = egui::Margin::same(16.0);
        // UI 字号层级（DESIGN §1.2）：菜单/按钮 13、次要 12、标题 15。
        use egui::TextStyle::*;
        style.text_styles.insert(Body, FontId::proportional(13.0));
        style.text_styles.insert(Button, FontId::proportional(13.0));
        style.text_styles.insert(Small, FontId::proportional(12.0));
        style
            .text_styles
            .insert(Heading, FontId::proportional(15.0));
    });
}

/// 系统是否深色（P1 跟随系统）：Windows 读注册表 AppsUseLightTheme，
/// macOS 读 AppleInterfaceStyle；读不到返回 None（默认浅色）。
fn system_dark() -> Option<bool> {
    #[cfg(target_os = "windows")]
    {
        let out = std::process::Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "/v",
                "AppsUseLightTheme",
            ])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        if text.contains("0x0") {
            return Some(true);
        }
        if text.contains("0x1") {
            return Some(false);
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).contains("Dark"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// 下拉菜单统一尺寸：最小宽度 + 内边距（0.1.8 真机下拉过小过挤）。
fn menu_dropdown_setup(ui: &mut egui::Ui) {
    ui.set_min_width(MENU_DROPDOWN_MIN_WIDTH);
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.spacing_mut().button_padding = Vec2::new(10.0, 6.0);
}

/// 下拉菜单一行：固定行高、标签左对齐、快捷键右对齐次级灰，
/// 悬停整行浅灰圆角高亮（macOS 菜单式）。返回是否点击。
fn menu_row(ui: &mut egui::Ui, label: &str, shortcut: &str, enabled: bool) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(MENU_DROPDOWN_MIN_WIDTH, MENU_ROW_HEIGHT), sense);
    let visuals = ui.visuals();
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(rect, 6.0, visuals.widgets.hovered.weak_bg_fill);
    }
    let text_color = if enabled {
        visuals.text_color()
    } else {
        visuals.weak_text_color()
    };
    ui.painter().text(
        Pos2::new(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        text_color,
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            Pos2::new(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            FontId::proportional(12.0),
            visuals.weak_text_color(),
        );
    }
    enabled && resp.clicked()
}

impl TxtLensApp {
    fn menu_bar(&mut self, ctx: &egui::Context) {
        let pal = palette(self.dark);
        TopBottomPanel::top("menu-bar")
            .exact_height(MENU_BAR_HEIGHT)
            .frame(
                egui::Frame::none()
                    .fill(pal.chrome_bg)
                    .inner_margin(egui::Margin::symmetric(8.0, 0.0))
                    .stroke(Stroke::new(1.0_f32, pal.divider)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    egui::menu::bar(ui, |ui| {
                ui.menu_button("文件", |ui| {
                    menu_dropdown_setup(ui);
                    if menu_row(ui, "新建标签", &self.shortcut_label(Action::NewTab), true) {
                        ui.close_menu();
                        self.new_tab();
                    }
                    if menu_row(ui, "打开…", &self.shortcut_label(Action::Open), true) {
                        ui.close_menu();
                        self.open_dialog();
                    }
                    // 最近文件子菜单（失效文件点击移除）。
                    let recent = self.recent.clone();
                    let mut open_recent: Option<PathBuf> = None;
                    let mut remove_recent: Option<PathBuf> = None;
                    let mut clear_recent = false;
                    ui.menu_button("最近文件", |ui| {
                        menu_dropdown_setup(ui);
                        if recent.is_empty() {
                            menu_row(ui, "（无最近文件）", "", false);
                        }
                        for entry in &recent {
                            let name = entry
                                .path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| entry.path.display().to_string());
                            let exists = entry.path.is_file();
                            let label = if exists { name } else { format!("{name}（已失效）") };
                            if menu_row(ui, &label, "", exists) {
                                ui.close_menu();
                                open_recent = Some(entry.path.clone());
                            }
                            if !exists {
                                // 失效项提供移除入口（同名行下方小字不可点，改用菜单行）。
                                if menu_row(ui, "　移除失效记录", "", true) {
                                    ui.close_menu();
                                    remove_recent = Some(entry.path.clone());
                                }
                            }
                        }
                        if !recent.is_empty() {
                            ui.separator();
                            if menu_row(ui, "清除最近记录", "", true) {
                                ui.close_menu();
                                clear_recent = true;
                            }
                        }
                    });
                    if let Some(path) = open_recent {
                        self.open_path(path);
                    }
                    if let Some(path) = remove_recent {
                        self.recent.retain(|e| e.path != path);
                        prefs::save_recent(&self.recent);
                    }
                    if clear_recent {
                        self.recent.clear();
                        prefs::save_recent(&self.recent);
                    }
                    if menu_row(ui, "保存", &self.shortcut_label(Action::Save), true) {
                        ui.close_menu();
                        self.save();
                    }
                    if menu_row(ui, "关闭标签", &self.shortcut_label(Action::CloseTab), true) {
                        ui.close_menu();
                        self.request_close_tab(self.active_tab);
                    }
                });
                ui.menu_button("编辑", |ui| {
                    menu_dropdown_setup(ui);
                    if menu_row(ui, "撤销", &self.shortcut_label(Action::Undo), true) {
                        ui.close_menu();
                        self.undo();
                    }
                    if menu_row(ui, "重做", &self.shortcut_label(Action::Redo), true) {
                        ui.close_menu();
                        self.redo();
                    }
                    ui.separator();
                    if menu_row(ui, "查找", &self.shortcut_label(Action::Find), true) {
                        ui.close_menu();
                        self.open_find();
                    }
                    if menu_row(ui, "查找替换", &self.shortcut_label(Action::Replace), true) {
                        ui.close_menu();
                        self.open_replace();
                    }
                });
                ui.menu_button("视图", |ui| {
                    menu_dropdown_setup(ui);
                    if menu_row(ui, "放大字号", &self.shortcut_label(Action::ZoomIn), true) {
                        self.set_font_size(self.font_size + 1.0);
                    }
                    if menu_row(ui, "缩小字号", &self.shortcut_label(Action::ZoomOut), true) {
                        self.set_font_size(self.font_size - 1.0);
                    }
                    if menu_row(ui, "恢复字号", &self.shortcut_label(Action::ZoomReset), true) {
                        self.set_font_size(DEFAULT_FONT_SIZE);
                    }
                    ui.separator();
                    let md_label = if self.md_preview {
                        "✓ Markdown 预览"
                    } else {
                        "　Markdown 预览"
                    };
                    if menu_row(ui, md_label, &self.shortcut_label(Action::ToggleMarkdown), self.is_markdown()) {
                        ui.close_menu();
                        self.toggle_md_preview();
                    }
                    let ln_label = if self.show_line_numbers {
                        "✓ 显示行号"
                    } else {
                        "　显示行号"
                    };
                    if menu_row(ui, ln_label, "", true) {
                        self.show_line_numbers = !self.show_line_numbers;
                        self.persist_settings();
                    }
                    let dark_label = if self.dark {
                        "✓ 深色模式"
                    } else {
                        "　深色模式"
                    };
                    if menu_row(ui, dark_label, "", true) {
                        self.dark = !self.dark;
                        self.settings.dark = Some(self.dark);
                        self.persist_settings();
                    }
                    let tail_label = if self.tail {
                        "✓ 日志尾随"
                    } else {
                        "　日志尾随"
                    };
                    if menu_row(ui, tail_label, &self.shortcut_label(Action::ToggleTail), self.source.file_path_owned().is_some()) {
                        ui.close_menu();
                        self.toggle_tail();
                    }
                });
                ui.menu_button("帮助", |ui| {
                    menu_dropdown_setup(ui);
                    if menu_row(ui, "快捷键", "", true) {
                        ui.close_menu();
                        self.shortcuts_open = true;
                    }
                    if menu_row(ui, "检查更新", "", true) {
                        ui.close_menu();
                        self.start_update_check(ctx, true);
                    }
                    if menu_row(ui, "关于 TxtLens", "", true) {
                        ui.close_menu();
                        self.info_dialog = Some((
                            "关于 TxtLens".to_owned(),
                            format!(
                                "TxtLens v{CURRENT_VERSION}\n像记事本一样简单，但大文件秒开、能搜、能改。\n{}",
                                self.font_status
                            ),
                        ));
                    }
                });
                    });
                });
            });
    }

    /// 标签栏（菜单栏下方 32px，苹果风格胶囊标签 + 横向滚动 + 新建按钮）。
    fn tab_bar(&mut self, ctx: &egui::Context) {
        let pal = palette(self.dark);
        let mut switch_to: Option<usize> = None;
        let mut close_idx: Option<usize> = None;
        let mut new_tab = false;
        TopBottomPanel::top("tab-bar")
            .exact_height(32.0)
            .frame(
                egui::Frame::none()
                    .fill(pal.chrome_bg)
                    .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                    .stroke(Stroke::new(1.0_f32, pal.divider)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    egui::ScrollArea::horizontal()
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for idx in 0..self.tabs.len() {
                                    let (label, dirty) = if idx == self.active_tab {
                                        (self.source.tab_title(), self.source.is_dirty())
                                    } else {
                                        match &self.tabs[idx] {
                                            Some(t) => (t.source.tab_title(), t.source.is_dirty()),
                                            None => ("…".to_owned(), false),
                                        }
                                    };
                                    let active = idx == self.active_tab;
                                    let text = tab_label(&label);
                                    let width = (text.chars().count() as f32 * 13.0 + 44.0)
                                        .clamp(96.0, 220.0);
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(width, 24.0),
                                        Sense::click(),
                                    );
                                    let painter = ui.painter_at(rect);
                                    let bg = if active {
                                        pal.bg
                                    } else if resp.hovered() {
                                        pal.input_bg
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    painter.rect_filled(rect, 8.0, bg);
                                    let color = if active { pal.text } else { pal.secondary };
                                    painter.text(
                                        egui::pos2(rect.left() + 12.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        &text,
                                        FontId::proportional(13.0),
                                        color,
                                    );
                                    // 未保存圆点 / 关闭 ×（右端 20px 区）。
                                    let close_rect = Rect::from_center_size(
                                        egui::pos2(rect.right() - 14.0, rect.center().y),
                                        egui::vec2(20.0, 20.0),
                                    );
                                    let close_hover = ui
                                        .ctx()
                                        .input(|i| i.pointer.hover_pos())
                                        .is_some_and(|p| close_rect.contains(p));
                                    if dirty && !close_hover {
                                        painter.circle_filled(
                                            close_rect.center(),
                                            3.5,
                                            pal.secondary,
                                        );
                                    } else {
                                        painter.text(
                                            close_rect.center(),
                                            Align2::CENTER_CENTER,
                                            "×",
                                            FontId::proportional(14.0),
                                            pal.secondary,
                                        );
                                    }
                                    if resp.clicked() {
                                        if close_hover {
                                            close_idx = Some(idx);
                                        } else {
                                            switch_to = Some(idx);
                                        }
                                    }
                                    if resp.middle_clicked() {
                                        close_idx = Some(idx);
                                    }
                                    if let Some(path) = if idx == self.active_tab {
                                        self.source.file_path_owned()
                                    } else {
                                        self.tabs[idx]
                                            .as_ref()
                                            .and_then(|t| t.source.file_path_owned())
                                    } {
                                        resp.on_hover_text(path.display().to_string());
                                    }
                                }
                            });
                        });
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(28.0, 24.0), Sense::click());
                    if resp.hovered() {
                        ui.painter_at(rect).rect_filled(rect, 8.0, pal.input_bg);
                    }
                    ui.painter_at(rect).text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "+",
                        FontId::proportional(16.0),
                        pal.secondary,
                    );
                    if resp.clicked() {
                        new_tab = true;
                    }
                    resp.on_hover_text("新建标签 (Ctrl+N)");
                });
            });
        if let Some(idx) = close_idx {
            self.request_close_tab(idx);
        } else if let Some(idx) = switch_to {
            self.switch_tab(idx);
        } else if new_tab {
            self.new_tab();
        }
    }

    /// 关闭未保存标签的确认卡片：保存 / 放弃 / 取消。
    fn close_confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(idx) = self.pending_close else {
            return;
        };
        let pal = palette(self.dark);
        let name = self.source.tab_title();
        let mut action: Option<&str> = None;
        modal_card(ctx, self.dark, "close-confirm", INFO_CARD_WIDTH, |ui| {
            dialog_title(ui, &pal, "未保存的修改");
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(format!("「{name}」有未保存的修改，关闭前要保存吗？"))
                    .size(13.0)
                    .color(pal.secondary),
            );
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if text_button(ui, &pal, "放弃修改").clicked() {
                    action = Some("discard");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, &pal, "保存").clicked() {
                        action = Some("save");
                    }
                    if secondary_button(ui, &pal, "取消").clicked() {
                        action = Some("cancel");
                    }
                });
            });
        });
        match action {
            Some("save") => {
                self.save();
                if !self.source.is_dirty() {
                    self.pending_close = None;
                    self.do_close_tab(idx);
                }
                // 保存失败/取消另存为：保留卡片与标签。
            }
            Some("discard") => {
                self.pending_close = None;
                self.do_close_tab(idx);
            }
            Some("cancel") => self.pending_close = None,
            _ => {
                if ctx.input(|i| i.key_pressed(Key::Escape)) {
                    self.pending_close = None;
                }
            }
        }
    }

    /// Ctrl+F 浮动查找框：右上角弹窗，带阴影圆角，Esc 关闭。
    fn find_popup(&mut self, ctx: &egui::Context) {
        if !self.find_open {
            return;
        }
        // macOS 查找浮层式卡片：360px、圆角 12、柔和大阴影（DESIGN §4.4）。
        let pal = palette(self.dark);
        let mut frame = egui::Frame::popup(&ctx.style());
        frame.fill = if self.dark {
            pal.chrome_bg
        } else {
            Color32::from_white_alpha(245)
        };
        frame.rounding = 12.0.into();
        frame.shadow = egui::epaint::Shadow {
            offset: Vec2::new(0.0, 8.0),
            blur: 32.0,
            spread: 0.0,
            color: Color32::from_black_alpha(if self.dark { 100 } else { 41 }),
        };
        frame.stroke = Stroke::new(
            0.5_f32,
            if self.dark {
                Color32::from_white_alpha(26)
            } else {
                Color32::from_black_alpha(20)
            },
        );
        frame.inner_margin = egui::Margin::same(12.0);
        egui::Area::new(egui::Id::new("find-popup"))
            .anchor(Align2::RIGHT_TOP, Vec2::new(-12.0, MENU_BAR_HEIGHT + 8.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.set_width(336.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("⌕").size(14.0).color(pal.gutter_text));
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.find_text)
                                .hint_text("查找")
                                .font(FontId::proportional(14.0))
                                .desired_width(180.0),
                        );
                        self.find_id = Some(resp.id);
                        self.find_focused = resp.has_focus();
                        if self.want_find_focus {
                            resp.request_focus();
                            // 全选已有关键词，直接打字即替换。
                            let mut state =
                                egui::TextEdit::load_state(ctx, resp.id).unwrap_or_default();
                            state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(0),
                                    egui::text::CCursor::new(self.find_text.chars().count()),
                                )));
                            state.store(ctx, resp.id);
                            self.want_find_focus = false;
                        }
                        if resp.changed() {
                            self.on_find_text_changed();
                        }
                        let searching = self.find_pending.is_some();
                        let total = self
                            .find_cache
                            .as_ref()
                            .filter(|(n, _)| *n == self.find_text)
                            .map(|(_, hits)| hits.len());
                        let label = if searching {
                            let pct = self
                                .find_pending
                                .as_ref()
                                .map(|p| p.progress.load(Ordering::Relaxed))
                                .unwrap_or(0);
                            format!("搜索中… {pct}%")
                        } else if self.find_text.is_empty() {
                            String::new()
                        } else {
                            find_count_label(total, self.find_current, false)
                        };
                        let label_color = if label == "无结果" {
                            pal.error
                        } else {
                            pal.secondary
                        };
                        ui.label(egui::RichText::new(label).size(12.0).color(label_color));
                        if ui
                            .add_enabled(total.unwrap_or(0) > 0, egui::Button::new("↑"))
                            .on_hover_text("上一个 (Shift+Enter)")
                            .clicked()
                        {
                            self.find_step(-1);
                        }
                        if ui
                            .add_enabled(total.unwrap_or(0) > 0, egui::Button::new("↓"))
                            .on_hover_text("下一个 (Enter)")
                            .clicked()
                        {
                            self.find_step(1);
                        }
                        if ui.button("✕").on_hover_text("关闭 (Esc)").clicked() {
                            self.close_find(ctx);
                        }
                    });
                    if self.replace_open {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("⇄").size(14.0).color(pal.gutter_text));
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.replace_text)
                                    .hint_text("替换为")
                                    .font(FontId::proportional(14.0))
                                    .desired_width(180.0),
                            );
                            if resp.has_focus() {
                                self.find_focused = true;
                            }
                            let editable = self.source.is_editable() && !self.find_text.is_empty();
                            if ui
                                .add_enabled(
                                    editable && self.replace_pending.is_none(),
                                    egui::Button::new("替换"),
                                )
                                .on_hover_text("替换当前命中并跳到下一处")
                                .clicked()
                            {
                                self.replace_current();
                            }
                            if ui
                                .add_enabled(
                                    editable && self.replace_pending.is_none(),
                                    egui::Button::new("全部替换"),
                                )
                                .on_hover_text("一次撤销可全部还原")
                                .clicked()
                            {
                                self.replace_all();
                            }
                        });
                        if let Some(pending) = &self.replace_pending {
                            let pct = pending.progress.load(Ordering::Relaxed);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("全部替换中… {pct}%"))
                                        .size(12.0)
                                        .color(pal.secondary),
                                );
                                if ui.button("取消").clicked() {
                                    pending.cancel.store(true, Ordering::Relaxed);
                                }
                            });
                        }
                    }
                });
            });
        // 弹窗内快捷键：Enter/Shift+Enter 跳转，Esc 关闭（焦点还给编辑区）。
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.close_find(ctx);
        } else if self.find_focused && ctx.input(|i| i.key_pressed(Key::Enter)) {
            let shift = ctx.input(|i| i.modifiers.shift);
            self.find_step(if shift { -1 } else { 1 });
        }
    }

    /// Markdown 预览区：可滚动、阅读宽自适应（上限 1100px 居中）、链接开浏览器。
    fn md_preview_ui(&mut self, ctx: &egui::Context, pal: &Palette) {
        let colors = markdown::MdColors {
            text: pal.text,
            strong: if self.dark {
                Color32::WHITE
            } else {
                Color32::BLACK
            },
            weak: pal.secondary,
            code_bg: if self.dark {
                Color32::from_rgb(0x2C, 0x2C, 0x2E)
            } else {
                Color32::from_rgb(0xF5, 0xF5, 0xF7)
            },
            link: pal.accent,
            divider: pal.divider,
            quote_bar: if self.dark {
                Color32::from_rgb(0x48, 0x48, 0x4A)
            } else {
                Color32::from_rgb(0xD1, 0xD1, 0xD6)
            },
        };
        let font_size = 15.0; // 阅读正文 15px / 行高 1.65（0.1.9 排版重做）
        let mut link_error: Option<String> = None;
        let mut exit_preview = false;
        egui::Area::new(egui::Id::new("md-edit-btn"))
            .anchor(Align2::RIGHT_TOP, Vec2::new(-16.0, MENU_BAR_HEIGHT + 12.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if ui
                    .add_sized(
                        [168.0, 32.0],
                        egui::Button::new(
                            egui::RichText::new("✎ 编辑  Ctrl+Shift+V")
                                .size(13.0)
                                .color(Color32::WHITE),
                        )
                        .fill(pal.accent)
                        .rounding(8.0),
                    )
                    .clicked()
                {
                    exit_preview = true;
                }
            });
        if exit_preview {
            self.exit_md_preview();
            return;
        }
        CentralPanel::default()
            .frame(egui::Frame::none().fill(pal.bg))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail = ui.available_width();
                        let content_w = markdown::reading_width(avail);
                        ui.horizontal(|ui| {
                            ui.add_space(((avail - content_w) / 2.0).max(16.0));
                            ui.vertical(|ui| {
                                ui.set_width(content_w);
                                ui.add_space(32.0);
                                if let Some(blocks) = &self.md_blocks {
                                    let mut on_link = |url: &str| {
                                        if let Err(e) = update::open_download_url(url) {
                                            link_error = Some(e);
                                        }
                                    };
                                    markdown::render(ui, blocks, font_size, &colors, &mut on_link);
                                }
                                ui.add_space(24.0);
                            });
                        });
                    });
            });
        if let Some(e) = link_error {
            self.message = e;
        }
    }

    /// 空状态页（无打开文件）：居中名称/标语/打开按钮/快捷键提示。
    fn empty_state_ui(&mut self, ctx: &egui::Context, pal: &Palette) {
        let mut open = false;
        let mut new_tab = false;
        let mut open_recent: Option<PathBuf> = None;
        let mut remove_recent: Option<PathBuf> = None;
        let recent = self.recent.clone();
        CentralPanel::default()
            .frame(egui::Frame::none().fill(pal.bg))
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                let center = rect.center();
                let painter = ui.painter_at(rect);
                // 图标占位：蓝紫渐变感圆角方块 + 白色文档线条（与应用图标同风格）。
                let icon = Rect::from_center_size(
                    Pos2::new(center.x, center.y - 130.0),
                    Vec2::splat(72.0),
                );
                painter.rect_filled(icon, 16.0, Color32::from_rgb(0x5E, 0x5C, 0xE6));
                for i in 0..3 {
                    let y = icon.top() + 24.0 + i as f32 * 12.0;
                    painter.line_segment(
                        [
                            Pos2::new(icon.left() + 18.0, y),
                            Pos2::new(icon.right() - 18.0, y),
                        ],
                        Stroke::new(3.0_f32, Color32::WHITE),
                    );
                }
                painter.text(
                    Pos2::new(center.x, center.y - 62.0),
                    Align2::CENTER_CENTER,
                    "TxtLens",
                    FontId::proportional(32.0),
                    pal.text,
                );
                painter.text(
                    Pos2::new(center.x, center.y - 28.0),
                    Align2::CENTER_CENTER,
                    "像记事本一样简单，大文件秒开、能搜、能改",
                    FontId::proportional(14.0),
                    pal.secondary,
                );
                let btn = Rect::from_center_size(
                    Pos2::new(center.x, center.y + 24.0),
                    Vec2::new(200.0, 38.0),
                );
                let resp = ui.interact(btn, ui.id().with("empty-open"), Sense::click());
                painter.rect_filled(btn, 10.0, pal.accent);
                painter.text(
                    btn.center(),
                    Align2::CENTER_CENTER,
                    "打开文件  Ctrl+O",
                    FontId::proportional(14.0),
                    Color32::WHITE,
                );
                if resp.clicked() {
                    open = true;
                }
                let btn2 = Rect::from_center_size(
                    Pos2::new(center.x, center.y + 72.0),
                    Vec2::new(200.0, 38.0),
                );
                let resp2 = ui.interact(btn2, ui.id().with("empty-new"), Sense::click());
                painter.rect_filled(btn2, 10.0, pal.input_bg);
                painter.text(
                    btn2.center(),
                    Align2::CENTER_CENTER,
                    "新建文件  Ctrl+N",
                    FontId::proportional(14.0),
                    pal.text,
                );
                if resp2.clicked() {
                    new_tab = true;
                }
                painter.text(
                    Pos2::new(center.x, center.y + 124.0),
                    Align2::CENTER_CENTER,
                    "Ctrl+F 查找 · Ctrl+H 替换 · 拖放文件到窗口打开",
                    FontId::proportional(12.0),
                    pal.secondary,
                );
                // 最近文件列表（最多显示 6 条，失效灰显、点击移除）。
                if !recent.is_empty() {
                    let list_w = 520.0f32.min(rect.width() - 48.0);
                    let x0 = center.x - list_w / 2.0;
                    let mut y = center.y + 152.0;
                    painter.text(
                        Pos2::new(x0, y),
                        Align2::LEFT_CENTER,
                        "最近文件",
                        FontId::proportional(12.0),
                        pal.secondary,
                    );
                    y += 18.0;
                    for (i, entry) in recent.iter().take(6).enumerate() {
                        let row = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(list_w, 34.0));
                        let resp = ui.interact(row, ui.id().with(("recent", i)), Sense::click());
                        if resp.hovered() {
                            painter.rect_filled(row, 8.0, pal.input_bg);
                        }
                        let exists = entry.path.is_file();
                        let name = entry
                            .path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| entry.path.display().to_string());
                        let name_color = if exists { pal.text } else { pal.gutter_text };
                        painter.text(
                            Pos2::new(x0 + 12.0, y + 10.0),
                            Align2::LEFT_CENTER,
                            if exists {
                                name
                            } else {
                                format!("{name}（已失效，点击移除）")
                            },
                            FontId::proportional(13.0),
                            name_color,
                        );
                        painter.text(
                            Pos2::new(x0 + 12.0, y + 25.0),
                            Align2::LEFT_CENTER,
                            entry.path.display().to_string(),
                            FontId::proportional(11.0),
                            pal.secondary,
                        );
                        if resp.clicked() {
                            if exists {
                                open_recent = Some(entry.path.clone());
                            } else {
                                remove_recent = Some(entry.path.clone());
                            }
                        }
                        y += 38.0;
                    }
                }
            });
        if let Some(path) = open_recent {
            self.open_path(path);
            return;
        }
        if let Some(path) = remove_recent {
            self.recent.retain(|e| e.path != path);
            prefs::save_recent(&self.recent);
            return;
        }
        if open {
            self.open_dialog();
        } else if new_tab {
            self.new_tab();
        }
    }

    /// 快捷键一览弹窗：分组、可搜索、点击修改录制、冲突覆盖确认、恢复默认。
    fn shortcuts_ui(&mut self, ctx: &egui::Context) {
        if !self.shortcuts_open {
            return;
        }
        let pal = palette(self.dark);
        let mut close = false;
        let mut start_record: Option<Action> = None;
        let mut reset = false;
        let mut resolve_conflict: Option<bool> = None; // true 覆盖 / false 取消
        modal_card(ctx, self.dark, "shortcuts", 520.0, |ui| {
            dialog_title(ui, &pal, "快捷键");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.shortcuts_filter)
                        .hint_text("搜索动作或快捷键")
                        .desired_width(300.0),
                );
                if secondary_button(ui, &pal, "恢复默认").clicked() {
                    reset = true;
                }
                if secondary_button(ui, &pal, "关闭").clicked() {
                    close = true;
                }
            });
            if let Some(action) = self.recording {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!(
                        "正在录制「{}」：请按下新组合键（Esc 取消）",
                        action.label()
                    ))
                    .size(13.0)
                    .strong()
                    .color(pal.accent),
                );
            }
            if let Some((action, binding, other)) = self.conflict_pending {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{} 已被「{}」占用，覆盖后「{}」将解绑。",
                        binding.display(),
                        other.label(),
                        other.label()
                    ))
                    .size(13.0)
                    .color(pal.error),
                );
                ui.horizontal(|ui| {
                    if primary_button(ui, &pal, "覆盖").clicked() {
                        resolve_conflict = Some(true);
                    }
                    if secondary_button(ui, &pal, "取消").clicked() {
                        resolve_conflict = Some(false);
                    }
                    let _ = action;
                });
            }
            ui.add_space(8.0);
            let filter = self.shortcuts_filter.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    let mut last_group = "";
                    for action in Action::ALL {
                        let bindings: Vec<String> = self
                            .settings
                            .keybindings
                            .bindings(*action)
                            .iter()
                            .map(|b| b.display())
                            .collect();
                        let binding_text = if bindings.is_empty() {
                            "（未绑定）".to_owned()
                        } else {
                            bindings.join(" / ")
                        };
                        if !filter.is_empty()
                            && !action.label().to_lowercase().contains(&filter)
                            && !binding_text.to_lowercase().contains(&filter)
                            && !action.group().contains(&filter)
                        {
                            continue;
                        }
                        if action.group() != last_group {
                            last_group = action.group();
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(last_group)
                                    .size(12.0)
                                    .strong()
                                    .color(pal.secondary),
                            );
                        }
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(action.label())
                                    .size(13.0)
                                    .color(pal.text),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let recording = self.recording == Some(*action);
                                    if ui
                                        .button(if recording { "录制中…" } else { "修改" })
                                        .clicked()
                                    {
                                        start_record = Some(*action);
                                    }
                                    ui.label(
                                        egui::RichText::new(binding_text.clone())
                                            .size(13.0)
                                            .color(pal.secondary),
                                    );
                                },
                            );
                        });
                    }
                    // 固定快捷键（不可自定义）。
                    if filter.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("固定")
                                .size(12.0)
                                .strong()
                                .color(pal.secondary),
                        );
                        for (label, keys) in [
                            ("跳到第 1–9 个标签", "Ctrl+1..9"),
                            ("移动光标 / 选区", "方向键 · Shift+方向键"),
                            ("行首 / 行尾", "Home / End"),
                            ("翻页", "PageUp / PageDown"),
                            ("查找下一个 / 上一个", "Enter / Shift+Enter"),
                            ("关闭弹窗", "Esc"),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(label).size(13.0).color(pal.text));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(keys)
                                                .size(13.0)
                                                .color(pal.secondary),
                                        );
                                    },
                                );
                            });
                        }
                    }
                });
        });
        if let Some(action) = start_record {
            self.recording = Some(action);
            self.conflict_pending = None;
        }
        if reset {
            self.settings.keybindings.reset_defaults();
            self.recording = None;
            self.conflict_pending = None;
            self.persist_settings();
            self.message = "快捷键已恢复默认".to_owned();
        }
        if let Some(overwrite) = resolve_conflict {
            if let Some((action, binding, _)) = self.conflict_pending.take() {
                if overwrite {
                    let _ = self.settings.keybindings.set_binding(action, binding, true);
                    self.persist_settings();
                    self.message = format!("「{}」已设为 {}", action.label(), binding.display());
                }
            }
        }
        if close {
            self.shortcuts_open = false;
            self.recording = None;
            self.conflict_pending = None;
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context, dirty: bool) {
        // 极简化（DESIGN §4.3）：左保存状态/消息，右行列+总行数+编码；
        // 字体名与版本号已移出（在「关于」里）。
        let pal = palette(self.dark);
        TopBottomPanel::bottom("status-bar")
            .exact_height(STATUS_BAR_HEIGHT)
            .frame(
                egui::Frame::none()
                    .fill(pal.chrome_bg)
                    .inner_margin(egui::Margin::symmetric(12.0, 0.0))
                    .stroke(Stroke::new(1.0_f32, pal.divider)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let small = |t: String, c: Color32| egui::RichText::new(t).size(12.0).color(c);
                    if dirty {
                        ui.label(small("● 未保存".to_owned(), pal.secondary));
                    } else if !self.source.is_editable() {
                        ui.label(small("未打开文件".to_owned(), pal.secondary));
                    }
                    if self.md_preview {
                        ui.label(
                            egui::RichText::new("👁 Markdown 预览 · Ctrl+Shift+V 回编辑")
                                .size(12.0)
                                .strong()
                                .color(pal.accent),
                        );
                    }
                    if self.tail {
                        let label = if self.tail_paused {
                            "⏸ 尾随已暂停（滚回底部恢复）"
                        } else {
                            "● 尾随中"
                        };
                        if ui
                            .add(
                                egui::Button::new(small(label.to_owned(), pal.accent)).frame(false),
                            )
                            .on_hover_text("点击关闭尾随")
                            .clicked()
                        {
                            self.toggle_tail();
                        }
                    }
                    if !self.message.is_empty() {
                        ui.label(small(self.message.clone(), pal.secondary));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let total = self.source.line_count();
                        ui.label(small(self.source.encoding_name().to_owned(), pal.secondary));
                        ui.label(small(
                            format!(
                                "第 {} 行，第 {} 列 · 共 {total} 行",
                                if total == 0 { 0 } else { self.cursor.0 + 1 },
                                self.cursor.1 + 1
                            ),
                            pal.secondary,
                        ));
                    });
                });
            });
    }
}

impl eframe::App for TxtLensApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.theme_applied != Some(self.dark) {
            apply_theme(ctx, self.dark);
            self.theme_applied = Some(self.dark);
        }
        let dirty = self.source.is_dirty();
        if dirty != self.last_dirty {
            self.last_dirty = dirty;
            self.title_dirty = true;
        }
        if self.title_dirty {
            let title = if dirty {
                format!("{} ●", self.source.title())
            } else {
                self.source.title()
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
            self.title_dirty = false;
        }

        // 拖放打开（单文件极简定位）。
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for path in dropped {
            self.open_path(path);
        }

        // 启动自动检查（每天最多一次；稍后提醒后下次启动再查）。首帧触发，
        // 后台线程执行，不阻塞打开文件；失败静默。
        if !self.update_auto_started {
            self.update_auto_started = true;
            if update::should_auto_check(&self.update_state, update::now_unix()) {
                self.start_update_check(ctx, false);
            }
        }
        // 命令行打开的初始文件首帧做 Markdown 自动识别。
        if !self.md_auto_checked {
            self.md_auto_checked = true;
            self.auto_md_preview();
        }
        self.poll_search(ctx);
        self.poll_replace(ctx);
        self.poll_tail(ctx);
        self.poll_update();
        self.poll_download();
        self.menu_bar(ctx);
        if !(self.tabs.len() == 1 && self.source.is_empty_state()) {
            self.tab_bar(ctx);
        }
        self.status_bar(ctx, dirty);
        self.find_popup(ctx);
        self.update_dialog_ui(ctx);
        self.info_dialog_ui(ctx);
        self.close_confirm_ui(ctx);
        self.shortcuts_ui(ctx);
        // 对话框打开时不把打字/快捷键送进编辑区。
        if self.update_dialog.is_none()
            && self.info_dialog.is_none()
            && self.pending_close.is_none()
        {
            self.handle_events(ctx);
        }

        let pal = palette(self.dark);
        if self.source.is_empty_state() {
            self.empty_state_ui(ctx, &pal);
            return;
        }
        if self.md_preview {
            self.md_preview_ui(ctx, &pal);
            return;
        }
        let row_height = self.row_height();
        CentralPanel::default()
            .frame(egui::Frame::none().fill(pal.bg))
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                self.last_viewport_height = rect.height();
                let response = ui.allocate_rect(rect, Sense::click_and_drag());
                let total = self.source.line_count();
                let font = FontId::monospace(self.font_size);
                let digits = total.max(1).to_string().len();
                self.gutter_width = if self.show_line_numbers {
                    // 按实际数字字宽测量（等宽字体下每位等宽），不估算。
                    let digit_w = *self.digit_w_cache.get_or_insert_with(|| {
                        ui.painter()
                            .layout_no_wrap("0".to_owned(), FontId::monospace(12.0), pal.text)
                            .size()
                            .x
                    });
                    gutter_width_for(digits, digit_w)
                } else {
                    12.0
                };
                let text_x = rect.left() + self.gutter_width + 12.0;
                let scrollbar_rect = Rect::from_min_max(
                    Pos2::new(rect.right() - SCROLLBAR_WIDTH, rect.top()),
                    rect.right_bottom(),
                );

                // 滚轮（Shift 横滚，Ctrl 缩放字号）。
                if ui.rect_contains_pointer(rect) {
                    let (delta, shift, command) = ctx.input(|i| {
                        (
                            i.smooth_scroll_delta,
                            i.modifiers.shift,
                            i.modifiers.command,
                        )
                    });
                    if command && delta.y != 0.0 {
                        let step = if delta.y > 0.0 { 1.0 } else { -1.0 };
                        self.set_font_size(self.font_size + step);
                    } else if shift {
                        self.h_offset = (self.h_offset - delta.y - delta.x).max(0.0);
                    } else if delta.y != 0.0 {
                        self.scroll_offset -= delta.y as f64;
                        self.clamp_offset();
                        self.note_user_scroll();
                    }
                }

                // 点击/拖动状态机：按下位置决定模式，拖动中指针移出滚动条/
                // 编辑区不切换模式，释放才结束。滚动条模式禁用选区与光标定位。
                let (pressed, down, released, pointer_pos) = ctx.input(|i| {
                    (
                        i.pointer.primary_pressed(),
                        i.pointer.primary_down(),
                        i.pointer.primary_released(),
                        i.pointer.latest_pos(),
                    )
                });
                if total > 0 {
                    let in_scrollbar = pointer_pos.is_some_and(|pos| scrollbar_rect.contains(pos));
                    let in_text = pointer_pos
                        .is_some_and(|pos| rect.contains(pos) && !scrollbar_rect.contains(pos));
                    self.drag_mode = next_drag_mode(
                        self.drag_mode,
                        pressed && in_scrollbar,
                        pressed && in_text,
                        released,
                    );
                }
                if self.drag_mode == DragMode::Scrollbar {
                    if down {
                        if let Some(pos) = pointer_pos {
                            let frac = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                            self.scroll_offset = frac as f64 * self.max_offset();
                            self.note_user_scroll();
                        }
                    }
                } else if total > 0 && (response.clicked() || response.dragged()) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if scrollbar_rect.contains(pos) {
                            // 已由状态机处理（按下帧 drag_mode 已切 Scrollbar），此处不达。
                        } else {
                            let row = ((self.scroll_offset + (pos.y - rect.top()) as f64)
                                / row_height as f64)
                                .floor() as usize;
                            let row = row.min(total - 1);
                            let painter = ui.painter_at(rect);
                            let (start_col, slice, prefix_w) = line_window(
                                &self.source.line_text(row),
                                self.h_offset,
                                self.font_size,
                            );
                            let galley = painter.layout_no_wrap(slice, font.clone(), pal.text);
                            let col = start_col
                                + col_at_x(&galley, pos.x - (text_x - self.h_offset + prefix_w));
                            let shift = ctx.input(|i| i.modifiers.shift);
                            if response.drag_started() && !shift {
                                self.anchor = Some((row, col));
                                self.cursor = (row, col);
                                self.goal_col = col;
                            } else {
                                self.move_cursor((row, col), shift || response.dragged(), false);
                            }
                            if response.clicked() && self.find_focused {
                                if let Some(id) = self.find_id {
                                    ctx.memory_mut(|m| m.surrender_focus(id));
                                }
                                self.find_focused = false;
                            }
                        }
                    }
                }

                // 选区拖到边缘自动滚动（指针在编辑区外仍跟随）。
                if self.drag_mode == DragMode::Select && down {
                    if let Some(pos) = pointer_pos {
                        if pos.y < rect.top() + 4.0 {
                            self.scroll_offset -= row_height as f64;
                            self.clamp_offset();
                            ctx.request_repaint();
                        } else if pos.y > rect.bottom() - 4.0 {
                            self.scroll_offset += row_height as f64;
                            self.clamp_offset();
                            ctx.request_repaint();
                        }
                    }
                }

                // ---- 绘制（只画可见行）----
                let painter = ui.painter_at(rect);
                // 行号栏透明底、无分隔线，靠留白区分（DESIGN §2/§3）。
                painter.rect_filled(rect, 0.0, pal.bg);

                let selection = self.selection();
                let range = visible_range(self.scroll_offset, rect.height(), total, row_height);
                // 文本 y 对齐物理像素网格，避免分数像素位置额外模糊（DESIGN §7.5）。
                let ppp = ctx.pixels_per_point();
                let snap = |v: f32| (v * ppp).round() / ppp;
                let first_top = snap(rect.top() - (self.scroll_offset % row_height as f64) as f32);
                // 可见行内的搜索命中（缓存与当前关键词一致时才高亮）。
                let needle_chars = self.find_text.chars().count();
                let visible_hits: Vec<(usize, Hit)> = if self.find_open && needle_chars > 0 {
                    match &self.find_cache {
                        Some((needle, hits)) if *needle == self.find_text => {
                            let lo = hits.partition_point(|h| h.line < range.start);
                            let hi = hits.partition_point(|h| h.line < range.end);
                            hits[lo..hi]
                                .iter()
                                .enumerate()
                                .map(|(i, h)| (lo + i, *h))
                                .collect()
                        }
                        _ => Vec::new(),
                    }
                } else {
                    Vec::new()
                };
                let text_y_pad = (row_height - self.font_size) / 2.0;
                // 语法高亮语言按扩展名选（.sql 等）；只扫可见行。
                let language = self
                    .source
                    .file_path_owned()
                    .and_then(|p| Language::from_path(&p));
                let lang_id: u8 = match language {
                    Some(Language::Sql) => 1,
                    None => 0,
                };
                let source_hash = {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    self.source.title().hash(&mut h);
                    h.finish()
                };
                let content_version = self.source.content_version();
                let bucket = bucket_for(self.h_offset, self.font_size);
                let mut cursor_px: Option<Pos2> = None;
                for (slot, line) in range.enumerate() {
                    let y = first_top + slot as f32 * row_height;
                    if line == self.cursor.0 && total > 0 {
                        painter.rect_filled(
                            Rect::from_min_size(
                                Pos2::new(rect.left(), y),
                                Vec2::new(rect.width(), row_height),
                            ),
                            0.0,
                            pal.current_line,
                        );
                    }
                    let key = |b: usize| -> LineCacheKey {
                        (
                            source_hash,
                            line,
                            content_version,
                            self.font_size.to_bits(),
                            self.dark,
                            lang_id,
                            b,
                        )
                    };
                    let cached = self
                        .line_cache
                        .get(&key(bucket))
                        .or_else(|| self.line_cache.get(&key(0)));
                    let cached = match cached {
                        Some(c) => c,
                        None => {
                            self.layout_count += 1;
                            // 超长行只解码字节窗口，绝不整行分配（0.2.3 内存：
                            // 旧版每帧整行解码+布局，堆保留导致 GB 级占用）。
                            let byte_len = self.source.line_byte_len(line);
                            let is_long = byte_len > LONG_LINE_CHARS * 4;
                            let (start_col, slice, prefix_w) = if is_long {
                                let start = bucket;
                                let slice = self.source.line_text_range(
                                    line,
                                    start,
                                    LONG_LINE_WINDOW_CHARS * 4,
                                );
                                let slice: String =
                                    slice.chars().take(LONG_LINE_WINDOW_CHARS).collect();
                                (start, slice, start as f32 * self.font_size * 0.6)
                            } else {
                                let line_text = self.source.line_text(line);
                                line_window(&line_text, self.h_offset, self.font_size)
                            };
                            let end_col = start_col + slice.chars().count();
                            let slice_len = slice.len();
                            let galley = match language {
                                Some(lang) => {
                                    let mut job = egui::text::LayoutJob::default();
                                    job.wrap.max_width = f32::INFINITY;
                                    let fmt = |color: Color32| egui::TextFormat {
                                        font_id: font.clone(),
                                        color,
                                        ..Default::default()
                                    };
                                    let mut pos = 0;
                                    for (range, kind) in lang.spans(&slice) {
                                        if range.start > pos {
                                            job.append(
                                                &slice[pos..range.start],
                                                0.0,
                                                fmt(pal.text),
                                            );
                                        }
                                        job.append(
                                            &slice[range.clone()],
                                            0.0,
                                            fmt(pal.token_color(kind)),
                                        );
                                        pos = range.end;
                                    }
                                    if pos < slice.len() {
                                        job.append(&slice[pos..], 0.0, fmt(pal.text));
                                    }
                                    painter.layout_job(job)
                                }
                                None => painter.layout_no_wrap(slice, font.clone(), pal.text),
                            };
                            let est_bytes = slice_len * 32 + 256;
                            let c = CachedLine {
                                galley,
                                start_col,
                                end_col,
                                prefix_w,
                                est_bytes,
                            };
                            self.line_cache
                                .insert(key(if is_long { bucket } else { 0 }), c.clone());
                            c
                        }
                    };
                    let galley = &cached.galley;
                    // 搜索命中高亮（文字之下，当前命中更醒目）。
                    for (idx, hit) in visible_hits.iter().filter(|(_, h)| h.line == line) {
                        let x0 =
                            text_x - self.h_offset + col_x_cached(&cached, hit.col, self.font_size);
                        let x1 = text_x - self.h_offset
                            + col_x_cached(&cached, hit.col + needle_chars, self.font_size);
                        let color = if self.find_current == Some(*idx) {
                            pal.hit_current
                        } else {
                            pal.hit
                        };
                        painter.rect_filled(
                            Rect::from_min_max(
                                Pos2::new(x0, y + 1.0),
                                Pos2::new(x1.max(x0 + 2.0), y + row_height - 1.0),
                            ),
                            3.0,
                            color,
                        );
                    }
                    // 选区高亮。
                    if let Some((start, end)) = selection {
                        if line >= start.0 && line <= end.0 {
                            let from = if line == start.0 { start.1 } else { 0 };
                            let to = if line == end.0 { end.1 } else { cached.end_col };
                            let x0 = text_x - self.h_offset
                                + col_x_cached(&cached, from, self.font_size);
                            let mut x1 =
                                text_x - self.h_offset + col_x_cached(&cached, to, self.font_size);
                            if line < end.0 {
                                x1 += 8.0;
                            }
                            painter.rect_filled(
                                Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x1, y + row_height)),
                                0.0,
                                pal.selection,
                            );
                        }
                    }
                    if self.show_line_numbers {
                        let num_color = if line == self.cursor.0 {
                            pal.gutter_current
                        } else {
                            pal.gutter_text
                        };
                        painter.text(
                            Pos2::new(
                                rect.left() + self.gutter_width - 8.0,
                                y + (row_height - 12.0) / 2.0,
                            ),
                            Align2::RIGHT_TOP,
                            (line + 1).to_string(),
                            FontId::monospace(12.0),
                            num_color,
                        );
                    }
                    painter.galley(
                        Pos2::new(text_x - self.h_offset + cached.prefix_w, y + text_y_pad),
                        galley.clone(),
                        pal.text,
                    );
                    if line == self.cursor.0 && total > 0 {
                        cursor_px = Some(Pos2::new(
                            text_x - self.h_offset
                                + col_x_cached(&cached, self.cursor.1, self.font_size),
                            y,
                        ));
                    }
                }
                if total == 0 {
                    cursor_px = Some(Pos2::new(text_x - self.h_offset, rect.top()));
                }

                // 光标移动后横向跟随。
                if self.follow_cursor {
                    if let Some(px) = cursor_px {
                        let right_limit = rect.right() - SCROLLBAR_WIDTH - 4.0;
                        if px.x > right_limit {
                            self.h_offset += px.x - right_limit;
                            ctx.request_repaint();
                        } else if px.x < text_x {
                            self.h_offset = (self.h_offset - (text_x - px.x)).max(0.0);
                            ctx.request_repaint();
                        }
                    }
                    self.follow_cursor = false;
                }

                // 光标竖线（闪烁）+ IME 预编辑串。
                if let Some(px) = cursor_px {
                    let time = ctx.input(|i| i.time);
                    let blink_on = (time % 1.06) < 0.53;
                    if !self.find_focused && (blink_on || !self.ime_preedit.is_empty()) {
                        painter.line_segment(
                            [
                                Pos2::new(px.x, px.y + 2.0),
                                Pos2::new(px.x, px.y + row_height - 2.0),
                            ],
                            Stroke::new(2.0_f32, pal.cursor),
                        );
                    }
                    if !self.ime_preedit.is_empty() {
                        let galley = painter.layout_no_wrap(
                            self.ime_preedit.clone(),
                            font.clone(),
                            pal.text,
                        );
                        let w = galley.size().x;
                        painter.rect_filled(
                            Rect::from_min_size(px, Vec2::new(w, row_height)),
                            0.0,
                            pal.bg,
                        );
                        painter.galley(Pos2::new(px.x, px.y + text_y_pad), galley, pal.text);
                        painter.line_segment(
                            [
                                Pos2::new(px.x, px.y + row_height - 2.0),
                                Pos2::new(px.x + w, px.y + row_height - 2.0),
                            ],
                            Stroke::new(1.0_f32, pal.cursor),
                        );
                    }
                    if ctx.input(|i| i.viewport().focused.unwrap_or(true)) {
                        ctx.request_repaint_after(std::time::Duration::from_millis(530));
                    }
                }

                // 覆盖式细滚动条：轨道透明、滑块 8px 全圆角半透明（DESIGN §3）。
                if total > 0 {
                    let content_h = total as f64 * row_height as f64;
                    let thumb_h = ((rect.height() as f64 / content_h) * rect.height() as f64)
                        .clamp(40.0, rect.height() as f64) as f32;
                    let max = self.max_offset();
                    let frac = if max > 0.0 {
                        (self.scroll_offset / max) as f32
                    } else {
                        0.0
                    };
                    let thumb_y = rect.top() + frac * (rect.height() - thumb_h);
                    let hovered = ui.rect_contains_pointer(scrollbar_rect);
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(scrollbar_rect.right() - 10.0, thumb_y + 2.0),
                            Vec2::new(8.0, (thumb_h - 4.0).max(36.0)),
                        ),
                        4.0,
                        if hovered {
                            pal.scrollbar_thumb_hover
                        } else {
                            pal.scrollbar_thumb
                        },
                    );
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_mode_scrollbar_sticks_until_release() {
        // 按下滚动条 -> Scrollbar；移出后按文本区判定也不切换；释放回 None。
        let m = next_drag_mode(DragMode::None, true, false, false);
        assert_eq!(m, DragMode::Scrollbar);
        assert_eq!(next_drag_mode(m, false, true, false), DragMode::Scrollbar);
        assert_eq!(next_drag_mode(m, false, false, true), DragMode::None);
        let m = next_drag_mode(DragMode::None, false, true, false);
        assert_eq!(m, DragMode::Select);
        assert_eq!(next_drag_mode(m, true, false, false), DragMode::Select);
        assert_eq!(next_drag_mode(m, false, false, true), DragMode::None);
    }

    #[test]
    fn line_window_truncates_long_lines() {
        let text = "x".repeat(20_000);
        let (start, slice, prefix) = line_window(&text, 0.0, 14.5);
        assert_eq!(start, 0);
        assert_eq!(slice.chars().count(), LONG_LINE_WINDOW_CHARS);
        assert_eq!(prefix, 0.0);
        // 横滚到约 5000 列：窗口对齐 bucket、片段有界、前缀宽为正。
        let (start, slice, prefix) = line_window(&text, 5000.0 * 14.5 * 0.6, 14.5);
        assert!(start > 4000 && start % LONG_LINE_BUCKET_CHARS == 0);
        assert!(slice.chars().count() <= LONG_LINE_WINDOW_CHARS);
        assert!(prefix > 0.0);
        // 普通行整行返回。
        let (start, slice, _) = line_window("hello", 9999.0, 14.5);
        assert_eq!((start, slice.as_str()), (0, "hello"));
    }

    #[test]
    fn lru_cache_byte_cap_evicts() {
        let mut c: LruCache<usize, usize> = LruCache::with_byte_cap(100, 25, |v| *v);
        for i in 0..10 {
            c.insert(i, 10);
        }
        assert!(c.total_bytes <= 25, "total_bytes={}", c.total_bytes);
        assert!(c.len() <= 3);
    }

    #[test]
    fn lru_cache_evicts_oldest() {
        let mut c: LruCache<usize, usize> = LruCache::new(3);
        for i in 0..5 {
            c.insert(i, i * 10);
        }
        assert_eq!(c.len(), 3);
        assert_eq!(c.get(&0), None);
        assert_eq!(c.get(&4), Some(40));
        // 命中刷新顺序后不被淘汰。
        assert_eq!(c.get(&2), Some(20));
        c.insert(9, 90);
        assert_eq!(c.get(&2), Some(20));
    }

    #[test]
    fn visible_range_only_covers_viewport() {
        // 100 万行、视口 540px：只渲染约 32 行，不是全量。
        let range = visible_range(0.0, 540.0, 1_000_000, 20.0);
        assert_eq!(range.start, 0);
        assert!(range.len() <= 34, "range = {range:?}");
    }

    #[test]
    fn advance_pos_handles_newlines_and_cjk() {
        assert_eq!(advance_pos((0, 2), "中文"), (0, 4));
        assert_eq!(advance_pos((0, 2), "a\nbc"), (1, 2));
        assert_eq!(advance_pos((3, 5), "\n"), (4, 0));
        assert_eq!(advance_pos((3, 5), "x\n\nyz"), (5, 2));
    }

    #[test]
    fn pos_left_right_cross_line_boundaries() {
        // 行内移动
        assert_eq!(pos_left((1, 3), Some(10)), (1, 2));
        assert_eq!(pos_right((1, 3), 10, true), (1, 4));
        // 行首左移 -> 上一行行尾；文档开头不动
        assert_eq!(pos_left((1, 0), Some(7)), (0, 7));
        assert_eq!(pos_left((0, 0), None), (0, 0));
        // 行尾右移 -> 下一行行首；文档结尾不动
        assert_eq!(pos_right((1, 10), 10, true), (2, 0));
        assert_eq!(pos_right((1, 10), 10, false), (1, 10));
    }

    #[test]
    fn selection_range_normalizes_direction() {
        assert_eq!(selection_range((2, 5), (2, 5)), None);
        assert_eq!(selection_range((1, 3), (3, 1)), Some(((1, 3), (3, 1))));
        assert_eq!(selection_range((3, 1), (1, 3)), Some(((1, 3), (3, 1))));
    }

    #[test]
    fn hit_navigation_next_prev_wraps() {
        let hits = vec![
            Hit { line: 2, col: 5 },
            Hit { line: 9, col: 0 },
            Hit { line: 9, col: 20 },
        ];
        // 无当前命中：下一个取光标之后第一处，上一个取光标之前最后一处。
        assert_eq!(hit_index(&hits, (0, 0), None, 1), Some(0));
        assert_eq!(hit_index(&hits, (9, 10), None, 1), Some(2));
        assert_eq!(hit_index(&hits, (9, 10), None, -1), Some(1));
        // 有当前命中：顺次移动并回绕。
        assert_eq!(hit_index(&hits, (9, 20), Some(2), 1), Some(0));
        assert_eq!(hit_index(&hits, (2, 5), Some(0), -1), Some(2));
        assert_eq!(hit_index(&hits, (9, 0), Some(1), 1), Some(2));
        assert_eq!(hit_index(&[], (0, 0), None, 1), None);
    }

    #[test]
    fn find_count_label_states() {
        assert_eq!(find_count_label(None, None, false), "");
        assert_eq!(find_count_label(Some(0), None, false), "无结果");
        assert_eq!(find_count_label(Some(12), Some(2), false), "第 3/12 处");
        assert_eq!(find_count_label(Some(12), None, false), "12 处");
        assert_eq!(find_count_label(None, None, true), "搜索中…");
    }

    #[test]
    fn gutter_width_scales_with_digits() {
        // 单数字宽 8px：左右各 8px padding，最小 36。
        assert_eq!(gutter_width_for(1, 8.0), 36.0);
        assert_eq!(gutter_width_for(4, 8.0), 48.0);
        assert_eq!(gutter_width_for(7, 8.0), 72.0);
        // 字号变大数字变宽，栏宽随之变宽；位数越多越宽。
        assert!(gutter_width_for(7, 9.0) > gutter_width_for(7, 8.0));
        assert!(gutter_width_for(7, 8.0) > gutter_width_for(4, 8.0));
    }

    #[test]
    fn compact_layout_metrics() {
        // 0.1.7 真机反馈：留白收紧到 macOS 文本编辑密度。
        assert_eq!(MENU_BAR_HEIGHT, 30.0);
        assert_eq!(STATUS_BAR_HEIGHT, 24.0);
        assert_eq!(LINE_HEIGHT_FACTOR, 1.45);
        assert_eq!(INFO_CARD_WIDTH, 320.0);
        assert_eq!(DIALOG_BUTTON_HEIGHT, 32.0);
        assert_eq!(DIALOG_RADIUS, 16.0);
    }

    #[test]
    fn update_check_message_cleared_after_poll() {
        // 0.1.8 真机：状态栏长期卡「正在检查更新…」。
        assert_eq!(message_after_update_check(CHECKING_UPDATE_MESSAGE), "");
        // 检查期间用户触发的其它提示不被误删。
        assert_eq!(message_after_update_check("已保存"), "已保存");
        assert_eq!(MENU_DROPDOWN_MIN_WIDTH, 200.0);
        assert_eq!(MENU_ROW_HEIGHT, 28.0);
    }

    #[test]
    fn font_size_clamped() {
        assert_eq!(clamp_font_size(14.0), 14.0);
        assert_eq!(clamp_font_size(4.0), 12.0);
        assert_eq!(clamp_font_size(99.0), 24.0);
    }

    #[test]
    fn visible_range_at_bottom_and_empty() {
        let total = 1_000_000;
        let offset = total as f64 * 20.0 - 540.0;
        let range = visible_range(offset, 540.0, total, 20.0);
        assert_eq!(range.end, total);
        assert_eq!(visible_range(0.0, 540.0, 0, 20.0), 0..0);
    }
    #[test]
    fn tab_dedup_by_path() {
        let paths: Vec<Option<PathBuf>> = vec![
            None,
            Some(PathBuf::from("/tmp/a.txt")),
            Some(PathBuf::from("/tmp/b.md")),
        ];
        assert_eq!(find_tab_by_path(&paths, Path::new("/tmp/b.md")), Some(2));
        assert_eq!(find_tab_by_path(&paths, Path::new("/tmp/c.txt")), None);
        // 相对/绝对同一文件也应去重（canonicalize 成功时）。
        let dir = std::env::temp_dir();
        let file = dir.join("txtlens-tab-dedup.txt");
        std::fs::write(&file, "x").unwrap();
        let paths = vec![Some(file.clone())];
        assert_eq!(find_tab_by_path(&paths, &file), Some(0));
        std::fs::remove_file(file).ok();
    }

    #[test]
    fn tab_close_decision_and_active_after_close() {
        assert_eq!(close_decision(false), CloseDecision::CloseNow);
        assert_eq!(close_decision(true), CloseDecision::ConfirmUnsaved);
        // 关闭当前中间标签 -> 激活原位置的下一个；关闭末尾 -> 前一个。
        assert_eq!(active_after_close(1, 1, 2), 1);
        assert_eq!(active_after_close(2, 2, 2), 1);
        // 关闭当前之前的标签 -> active 下标减一；之后的 -> 不变。
        assert_eq!(active_after_close(0, 2, 2), 1);
        assert_eq!(active_after_close(2, 0, 2), 0);
        // 只剩一个时关闭后回到 0（空状态占位）。
        assert_eq!(active_after_close(0, 0, 0), 0);
    }

    #[test]
    fn tab_label_truncates_long_names() {
        assert_eq!(tab_label("a.txt"), "a.txt");
        let long = tab_label("这是一个非常非常长的文件名称用来测试截断效果.md");
        assert!(long.ends_with('…'));
        assert!(long.chars().count() <= 19);
    }
    fn test_app() -> TxtLensApp {
        TxtLensApp::with_defaults(Box::new(EmptySource), String::new(), false, String::new())
    }

    #[test]
    fn open_real_file_from_empty_state_is_editable() {
        let file = std::env::temp_dir().join("txtlens-edit-regression.txt");
        std::fs::write(&file, "hello").unwrap();
        let mut app = test_app();
        app.open_path(file.clone());
        assert!(!app.source.is_empty_state());
        assert!(app.source.is_editable());
        app.insert_text("X");
        assert_eq!(app.source.line_text(0), "Xhello");
        assert!(app.source.is_dirty());
        std::fs::remove_file(file).ok();
    }

    #[test]
    fn typing_in_markdown_preview_hints_and_toggle_restores_editing() {
        let file = std::env::temp_dir().join("txtlens-edit-regression.md");
        std::fs::write(&file, "# Title").unwrap();
        let mut app = test_app();
        app.open_path(file.clone());
        assert!(app.md_preview, ".md 应自动进入预览");
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input.events.push(Event::Text("X".to_owned()));
        let _ = ctx.run(input, |ctx| app.handle_events(ctx));
        assert!(app.md_preview, "预览中打字不直接改文档");
        assert_eq!(app.message, MD_PREVIEW_HINT);
        assert_eq!(app.source.line_text(0), "# Title");
        // Ctrl+Shift+V 切回编辑后可编辑。
        app.handle_key(
            Key::V,
            Modifiers {
                command: true,
                shift: true,
                ..Default::default()
            },
        );
        assert!(!app.md_preview);
        app.insert_text("X");
        assert_eq!(app.source.line_text(0), "X# Title");
        std::fs::remove_file(file).ok();
    }
}
