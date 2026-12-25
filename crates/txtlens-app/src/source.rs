//! GUI 数据层。
//!
//! 真实文件走 `CoreSource`：内部持有 `txtlens_core::Document`（mmap +
//! 行索引 + GB18030/UTF-16 解码 + 字节级搜索全归 core），本层只转发。
//! `EmptySource` 为无文件时的空状态占位。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use txtlens_core::{Document, RefreshOutcome};

/// 文本位置：(0 基行号, 字符列)。列按 Unicode 标量计数，与 core 契约一致。
pub type Pos = (usize, usize);

/// 一处搜索命中：行 + 字符列（指向命中首字符），供跳转定位与高亮。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    pub line: usize,
    pub col: usize,
}

/// 复制选区时允许的最大行数，防止误选全文件把内存打爆。
const MAX_COPY_LINES: usize = 200_000;

pub trait TextSource: Send {
    fn line_count(&self) -> usize;
    /// 0 基行号取文本；越界返回空串。
    fn line_text(&self, line: usize) -> String;
    /// 行字节数（超长行判定）；未知返回 0。
    fn line_byte_len(&self, _line: usize) -> usize {
        0
    }
    /// 只解码行内字节窗口（超长行渲染，防整行分配）。
    fn line_text_range(&self, line: usize, rel_start: usize, max_bytes: usize) -> String {
        let _ = (rel_start, max_bytes);
        self.line_text(line)
    }
    fn encoding_name(&self) -> &str;
    fn title(&self) -> String;

    /// 真实文件路径（空状态为 None）；Markdown 自动识别按扩展名判断。
    fn file_path(&self) -> Option<&Path> {
        None
    }
    /// 路径的拥有版（内部可变路径的数据源覆写此方法）。
    fn file_path_owned(&self) -> Option<PathBuf> {
        self.file_path().map(|p| p.to_path_buf())
    }
    /// 当前内容字节数（原编码口径）；Markdown 预览大文件保护用。
    fn byte_len(&self) -> Option<u64> {
        None
    }
    /// 全文文本（含未保存修改）；仅 Markdown 预览在大小保护通过后调用，
    /// 调用方必须先做字节/行数上限判定，禁止对大文件调用。
    fn full_text(&self) -> String {
        let total = self.line_count();
        let mut out = String::new();
        for line in 0..total {
            if line > 0 {
                out.push('\n');
            }
            out.push_str(&self.line_text(line));
        }
        out
    }

    /// 在后台线程搜索，结果经 channel 送回，UI 线程不阻塞。
    /// `cancel` 置位后扫描尽快中止并送回 `None`；`progress` 为已扫描
    /// 百分比 0..=100（命中达上限提前结束时可能小于 100）。
    fn spawn_search(
        &self,
        needle: String,
        limit: usize,
        cancel: Arc<AtomicBool>,
        progress: Arc<AtomicU8>,
        sender: Sender<Option<Vec<Hit>>>,
    );

    // ---- 编辑（默认只读，空状态走默认实现）----
    /// 是否为空状态页（无打开文件）。
    fn is_empty_state(&self) -> bool {
        false
    }
    fn is_editable(&self) -> bool {
        false
    }
    fn is_dirty(&self) -> bool {
        false
    }
    /// 内容版本（编辑后变化），GUI 行布局缓存失效键。
    fn content_version(&self) -> u64 {
        0
    }
    fn insert_at(&self, _pos: Pos, _text: &str) -> io::Result<()> {
        Err(read_only_error())
    }
    fn delete_range(&self, _start: Pos, _end: Pos) -> io::Result<()> {
        Err(read_only_error())
    }
    fn save(&self) -> io::Result<()> {
        Err(read_only_error())
    }
    /// 另存为到指定路径并切换为该文件（新建空标签首次保存用）。
    fn save_as(&self, _path: &Path) -> io::Result<()> {
        Err(read_only_error())
    }
    /// 标签栏显示名：文件名；未命名用各自名称。
    fn tab_title(&self) -> String {
        match self.file_path() {
            Some(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string()),
            None => self.title(),
        }
    }
    fn undo(&self) -> bool {
        false
    }
    fn redo(&self) -> bool {
        false
    }

    /// 替换一处（单次 undo）。
    fn replace_range(&self, _start: Pos, _end: Pos, _text: &str) -> io::Result<()> {
        Err(read_only_error())
    }
    /// 后台全部替换：进度/取消/上限保护，结果经 channel 送回
    /// Ok(替换数) / Err(原因，含超上限与取消)。
    fn spawn_replace_all(
        &self,
        _needle: String,
        _replacement: String,
        _max: usize,
        _cancel: Arc<AtomicBool>,
        _progress: Arc<AtomicU8>,
        sender: Sender<Result<usize, String>>,
    ) {
        let _ = sender.send(Err(read_only_error().to_string()));
    }
    /// 拾取外部文件变化（日志尾随）；无文件/dirty 时 Unchanged。
    fn refresh_external(&self, _force_reload: bool) -> io::Result<RefreshOutcome> {
        Ok(RefreshOutcome::Unchanged)
    }

    /// 取选区文本（行间以 `\n` 连接）；行数超上限返回 None。
    fn text_range(&self, start: Pos, end: Pos) -> Option<String> {
        if end.0.saturating_sub(start.0) > MAX_COPY_LINES {
            return None;
        }
        let mut out = String::new();
        for line in start.0..=end.0 {
            if line > start.0 {
                out.push('\n');
            }
            let text = self.line_text(line);
            let from = if line == start.0 { start.1 } else { 0 };
            let to = if line == end.0 {
                end.1
            } else {
                text.chars().count()
            };
            out.extend(text.chars().skip(from).take(to.saturating_sub(from)));
        }
        Some(out)
    }
}

fn read_only_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "当前无打开的文件，打开文件后可编辑",
    )
}

/// 真实文件数据源：全部转发 txtlens-core。
/// `RwLock` 让后台搜索（读锁）与编辑/保存（写锁）互斥；编辑前调用方
/// 先置位搜索取消标志，搜索线程在下一分块检查点退出并释放读锁，
/// 写锁等待时间以一个 64KiB 分块为界，不会长时间阻塞 UI。
pub struct CoreSource {
    path: RwLock<PathBuf>,
    encoding: String,
    doc: Arc<RwLock<Document>>,
}

impl CoreSource {
    pub fn open(path: &Path) -> io::Result<Self> {
        let doc = Document::open(path)?;
        let encoding = doc.encoding_name().to_owned();
        Ok(Self {
            path: RwLock::new(path.to_path_buf()),
            encoding,
            doc: Arc::new(RwLock::new(doc)),
        })
    }

    fn read(&self) -> RwLockReadGuard<'_, Document> {
        self.doc.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> RwLockWriteGuard<'_, Document> {
        self.doc.write().unwrap_or_else(|e| e.into_inner())
    }
}

impl TextSource for CoreSource {
    fn line_count(&self) -> usize {
        self.read().line_count()
    }

    fn line_text(&self, line: usize) -> String {
        self.read().line_text(line).unwrap_or_default()
    }
    fn line_byte_len(&self, line: usize) -> usize {
        self.read().line_byte_len(line).unwrap_or(0)
    }
    fn line_text_range(&self, line: usize, rel_start: usize, max_bytes: usize) -> String {
        self.read()
            .line_text_range(line, rel_start, max_bytes)
            .unwrap_or_default()
    }

    fn encoding_name(&self) -> &str {
        &self.encoding
    }

    fn title(&self) -> String {
        format!("{} — TxtLens", self.tab_title())
    }

    fn file_path(&self) -> Option<&Path> {
        // 路径保存在 RwLock 里无法返回引用；调用方用 file_path_owned。
        None
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.read().byte_len() as u64)
    }

    fn spawn_search(
        &self,
        needle: String,
        limit: usize,
        cancel: Arc<AtomicBool>,
        progress: Arc<AtomicU8>,
        sender: Sender<Option<Vec<Hit>>>,
    ) {
        let doc = Arc::clone(&self.doc);
        std::thread::spawn(move || {
            let guard = doc.read().unwrap_or_else(|e| e.into_inner());
            let result = guard
                .search_cancellable(&needle, limit, &cancel, &|p| {
                    progress.store(p, Ordering::Relaxed);
                })
                .map(|hits| {
                    hits.into_iter()
                        .map(|hit| Hit {
                            line: hit.line,
                            col: guard.line_col_of_offset(hit.byte_offset).1,
                        })
                        .collect()
                });
            // Receiver 已被丢弃（用户换词/关文件）时发送失败，静默退出。
            let _ = sender.send(result);
        });
    }

    /// 是否为空状态页（无打开文件）。
    fn is_empty_state(&self) -> bool {
        false
    }
    fn is_editable(&self) -> bool {
        true
    }

    fn is_dirty(&self) -> bool {
        self.read().is_dirty()
    }

    fn content_version(&self) -> u64 {
        self.read().version()
    }

    fn insert_at(&self, pos: Pos, text: &str) -> io::Result<()> {
        let mut doc = self.write();
        // 空文件没有行，byte_offset 返回 None，直接插到 0。
        let offset = if doc.byte_len() == 0 && pos == (0, 0) {
            0
        } else {
            doc.byte_offset(pos.0, pos.1)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "插入位置越界"))?
        };
        doc.insert(offset, text)
    }

    fn delete_range(&self, start: Pos, end: Pos) -> io::Result<()> {
        if start == end {
            return Ok(());
        }
        let mut doc = self.write();
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "删除范围越界");
        let from = doc.byte_offset(start.0, start.1).ok_or_else(invalid)?;
        let to = doc.byte_offset(end.0, end.1).ok_or_else(invalid)?;
        doc.delete(from..to)
    }

    fn save(&self) -> io::Result<()> {
        self.write().save()
    }

    fn save_as(&self, path: &Path) -> io::Result<()> {
        self.read().save_as(path)?;
        // save_as 后 core 仍指向原文件；重新打开新路径接管编辑，
        // 保证后续保存写新文件、dirty 口径正确。
        let doc = Document::open(path)?;
        *self.write() = doc;
        *self.path.write().unwrap_or_else(|e| e.into_inner()) = path.to_path_buf();
        Ok(())
    }

    fn file_path_owned(&self) -> Option<PathBuf> {
        Some(self.path.read().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn tab_title(&self) -> String {
        let path = self.path.read().unwrap_or_else(|e| e.into_inner());
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string())
    }

    fn replace_range(&self, start: Pos, end: Pos, text: &str) -> io::Result<()> {
        let mut doc = self.write();
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "替换范围越界");
        let from = doc.byte_offset(start.0, start.1).ok_or_else(invalid)?;
        let to = doc.byte_offset(end.0, end.1).ok_or_else(invalid)?;
        doc.replace_range(from..to, text)
    }

    fn spawn_replace_all(
        &self,
        needle: String,
        replacement: String,
        max: usize,
        cancel: Arc<AtomicBool>,
        progress: Arc<AtomicU8>,
        sender: Sender<Result<usize, String>>,
    ) {
        let doc = Arc::clone(&self.doc);
        std::thread::spawn(move || {
            let mut guard = doc.write().unwrap_or_else(|e| e.into_inner());
            let result = guard
                .replace_all(&needle, &replacement, max, &cancel, &|p| {
                    progress.store(p, Ordering::Relaxed);
                })
                .map_err(|e| e.to_string())
                .and_then(|n| n.ok_or_else(|| "已取消全部替换".to_owned()));
            let _ = sender.send(result);
        });
    }

    fn refresh_external(&self, force_reload: bool) -> io::Result<RefreshOutcome> {
        self.write().refresh_from_disk(force_reload)
    }

    fn undo(&self) -> bool {
        self.write().undo()
    }

    fn redo(&self) -> bool {
        self.write().redo()
    }
}

/// 新建空标签的数据源：内存行模型，可编辑，首次保存走另存为。
/// 只承载用户新建的小文档；大文件仍走 CoreSource（mmap）。
pub struct MemorySource {
    name: String,
    state: RwLock<MemState>,
}

struct MemState {
    version: u64,
    lines: Vec<String>,
    path: Option<PathBuf>,
    saved_text: String,
    undo_stack: Vec<Vec<String>>,
    redo_stack: Vec<Vec<String>>,
}

impl MemorySource {
    pub fn new_untitled(n: usize) -> Self {
        Self {
            name: format!("未命名 {n}"),
            state: RwLock::new(MemState {
                version: 0,
                lines: vec![String::new()],
                path: None,
                saved_text: String::new(),
                undo_stack: Vec::new(),
                redo_stack: Vec::new(),
            }),
        }
    }

    fn text_of(lines: &[String]) -> String {
        lines.join("\n")
    }
}

impl TextSource for MemorySource {
    fn line_count(&self) -> usize {
        self.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .lines
            .len()
    }

    fn line_text(&self, line: usize) -> String {
        self.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .lines
            .get(line)
            .cloned()
            .unwrap_or_default()
    }

    fn encoding_name(&self) -> &str {
        "UTF-8"
    }

    fn title(&self) -> String {
        format!("{} — TxtLens", self.tab_title())
    }

    fn tab_title(&self) -> String {
        let st = self.state.read().unwrap_or_else(|e| e.into_inner());
        match &st.path {
            Some(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string()),
            None => self.name.clone(),
        }
    }

    fn file_path_owned(&self) -> Option<PathBuf> {
        self.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .path
            .clone()
    }

    fn byte_len(&self) -> Option<u64> {
        let st = self.state.read().unwrap_or_else(|e| e.into_inner());
        Some(Self::text_of(&st.lines).len() as u64)
    }

    fn spawn_search(
        &self,
        needle: String,
        limit: usize,
        cancel: Arc<AtomicBool>,
        progress: Arc<AtomicU8>,
        sender: Sender<Option<Vec<Hit>>>,
    ) {
        let lines = self
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .lines
            .clone();
        std::thread::spawn(move || {
            let mut hits = Vec::new();
            if !needle.is_empty() {
                for (line, text) in lines.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = sender.send(None);
                        return;
                    }
                    for (byte_idx, _) in text.match_indices(&needle) {
                        hits.push(Hit {
                            line,
                            col: text[..byte_idx].chars().count(),
                        });
                        if hits.len() >= limit {
                            break;
                        }
                    }
                    if hits.len() >= limit {
                        break;
                    }
                }
            }
            progress.store(100, Ordering::Relaxed);
            let _ = sender.send(Some(hits));
        });
    }

    /// 是否为空状态页（无打开文件）。
    fn is_empty_state(&self) -> bool {
        false
    }
    fn is_editable(&self) -> bool {
        true
    }

    fn is_dirty(&self) -> bool {
        let st = self.state.read().unwrap_or_else(|e| e.into_inner());
        Self::text_of(&st.lines) != st.saved_text
    }

    fn content_version(&self) -> u64 {
        self.state.read().unwrap_or_else(|e| e.into_inner()).version
    }

    fn insert_at(&self, pos: Pos, text: &str) -> io::Result<()> {
        let mut st = self.state.write().unwrap_or_else(|e| e.into_inner());
        if pos.0 >= st.lines.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "插入位置越界"));
        }
        let snapshot = st.lines.clone();
        st.undo_stack.push(snapshot);
        st.redo_stack.clear();
        st.version += 1;
        let line = st.lines[pos.0].clone();
        let byte_col = line
            .char_indices()
            .nth(pos.1)
            .map(|(b, _)| b)
            .unwrap_or(line.len());
        let mut merged = String::new();
        merged.push_str(&line[..byte_col]);
        merged.push_str(text);
        merged.push_str(&line[byte_col..]);
        let new_lines: Vec<String> = merged.split('\n').map(|s| s.to_owned()).collect();
        st.lines.splice(pos.0..=pos.0, new_lines);
        Ok(())
    }

    fn delete_range(&self, start: Pos, end: Pos) -> io::Result<()> {
        if start == end {
            return Ok(());
        }
        let mut st = self.state.write().unwrap_or_else(|e| e.into_inner());
        if start.0 >= st.lines.len() || end.0 >= st.lines.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "删除范围越界"));
        }
        let snapshot = st.lines.clone();
        st.undo_stack.push(snapshot);
        st.redo_stack.clear();
        st.version += 1;
        let head: String = st.lines[start.0].chars().take(start.1).collect();
        let tail: String = st.lines[end.0].chars().skip(end.1).collect();
        st.lines.splice(start.0..=end.0, [format!("{head}{tail}")]);
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        let path = self
            .file_path_owned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "未命名文档需先另存为"))?;
        self.save_as(&path)
    }

    fn save_as(&self, path: &Path) -> io::Result<()> {
        let text = {
            let st = self.state.read().unwrap_or_else(|e| e.into_inner());
            Self::text_of(&st.lines)
        };
        std::fs::write(path, &text)?;
        let mut st = self.state.write().unwrap_or_else(|e| e.into_inner());
        st.path = Some(path.to_path_buf());
        st.saved_text = text;
        Ok(())
    }

    fn replace_range(&self, start: Pos, end: Pos, text: &str) -> io::Result<()> {
        // delete+insert 合并为一次快照：直接拼行模型。
        let mut st = self.state.write().unwrap_or_else(|e| e.into_inner());
        if start.0 >= st.lines.len() || end.0 >= st.lines.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "替换范围越界"));
        }
        let snapshot = st.lines.clone();
        st.undo_stack.push(snapshot);
        st.redo_stack.clear();
        st.version += 1;
        let head: String = st.lines[start.0].chars().take(start.1).collect();
        let tail: String = st.lines[end.0].chars().skip(end.1).collect();
        let merged = format!("{head}{text}{tail}");
        let new_lines: Vec<String> = merged.split('\n').map(|s| s.to_owned()).collect();
        st.lines.splice(start.0..=end.0, new_lines);
        Ok(())
    }

    fn spawn_replace_all(
        &self,
        needle: String,
        replacement: String,
        max: usize,
        cancel: Arc<AtomicBool>,
        progress: Arc<AtomicU8>,
        sender: Sender<Result<usize, String>>,
    ) {
        // 内存小文档同步完成即可（仍走 channel 统一 UI 流程）。
        let result = (|| -> Result<usize, String> {
            if needle.is_empty() {
                return Ok(0);
            }
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消全部替换".to_owned());
            }
            let mut st = self.state.write().unwrap_or_else(|e| e.into_inner());
            let count: usize = st.lines.iter().map(|l| l.matches(&needle).count()).sum();
            if count > max {
                return Err("命中数超过全部替换上限，已取消（文档未修改）".to_owned());
            }
            if count == 0 {
                progress.store(100, Ordering::Relaxed);
                return Ok(0);
            }
            let snapshot = st.lines.clone();
            st.undo_stack.push(snapshot);
            st.redo_stack.clear();
            st.version += 1;
            for line in st.lines.iter_mut() {
                *line = line.replace(&needle, &replacement);
            }
            progress.store(100, Ordering::Relaxed);
            Ok(count)
        })();
        let _ = sender.send(result);
    }

    fn undo(&self) -> bool {
        let mut st = self.state.write().unwrap_or_else(|e| e.into_inner());
        match st.undo_stack.pop() {
            Some(prev) => {
                let cur = std::mem::replace(&mut st.lines, prev);
                st.redo_stack.push(cur);
                st.version += 1;
                true
            }
            None => false,
        }
    }

    fn redo(&self) -> bool {
        let mut st = self.state.write().unwrap_or_else(|e| e.into_inner());
        match st.redo_stack.pop() {
            Some(next) => {
                let cur = std::mem::replace(&mut st.lines, next);
                st.undo_stack.push(cur);
                st.version += 1;
                true
            }
            None => false,
        }
    }
}

/// 空状态数据源：无打开文件时占位，0 行、只读，UI 显示空状态页。
pub struct EmptySource;

impl TextSource for EmptySource {
    fn line_count(&self) -> usize {
        0
    }

    fn line_text(&self, _line: usize) -> String {
        String::new()
    }

    fn encoding_name(&self) -> &str {
        "UTF-8"
    }

    fn title(&self) -> String {
        "TxtLens".to_owned()
    }

    fn tab_title(&self) -> String {
        "TxtLens".to_owned()
    }

    fn is_empty_state(&self) -> bool {
        true
    }

    fn spawn_search(
        &self,
        _needle: String,
        _limit: usize,
        _cancel: Arc<AtomicBool>,
        progress: Arc<AtomicU8>,
        sender: Sender<Option<Vec<Hit>>>,
    ) {
        progress.store(100, Ordering::Relaxed);
        let _ = sender.send(Some(Vec::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;
    use std::sync::mpsc;

    fn search_sync(src: &CoreSource, needle: &str) -> Vec<Hit> {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let progress = Arc::new(std::sync::atomic::AtomicU8::new(0));
        src.spawn_search(needle.to_owned(), 10, cancel, progress.clone(), tx);
        let hits = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .expect("未取消应有结果");
        assert_eq!(progress.load(std::sync::atomic::Ordering::Relaxed), 100);
        hits
    }

    fn temp_file(name: &str, content: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("txtlens-app-test-{name}"));
        let mut f = File::create(&path).unwrap();
        f.write_all(content).unwrap();
        path
    }

    #[test]
    fn empty_source_is_empty_state() {
        let src = EmptySource;
        assert!(src.is_empty_state());
        assert_eq!(src.line_count(), 0);
        assert_eq!(src.title(), "TxtLens");
        assert!(!src.is_editable());
        assert!(src.insert_at((0, 0), "x").is_err());
    }

    #[test]
    fn core_source_utf8_crlf_and_no_trailing_newline() {
        let path = temp_file(
            "core-crlf.txt",
            "第一行\r\n第二行\n最后一行无换行".as_bytes(),
        );
        let src = CoreSource::open(&path).unwrap();
        assert_eq!(src.line_count(), 3);
        assert_eq!(src.line_text(0), "第一行");
        assert_eq!(src.line_text(1), "第二行");
        assert_eq!(src.line_text(2), "最后一行无换行");
        assert_eq!(src.encoding_name(), "UTF-8");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn core_source_gbk_decodes_via_core() {
        // GBK 编码的「第一行中文\n第二行 ERROR 出错\n」。
        let gbk: &[u8] = b"\xb5\xda\xd2\xbb\xd0\xd0\xd6\xd0\xce\xc4\n\xb5\xda\xb6\xfe\xd0\xd0 ERROR \xb3\xf6\xb4\xed\n";
        let path = temp_file("core-gbk.txt", gbk);
        let src = CoreSource::open(&path).unwrap();
        assert_eq!(src.encoding_name(), "GB18030");
        assert_eq!(src.line_count(), 2);
        assert_eq!(src.line_text(0), "第一行中文");
        assert_eq!(src.line_text(1), "第二行 ERROR 出错");
        assert_eq!(search_sync(&src, "ERROR"), vec![Hit { line: 1, col: 4 }]);
        // 中文关键词也走 core 字节级搜索（按 GB18030 编码匹配）。
        assert_eq!(search_sync(&src, "出错"), vec![Hit { line: 1, col: 10 }]);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn core_source_empty_and_open_failure() {
        let path = temp_file("core-empty.txt", b"");
        assert_eq!(CoreSource::open(&path).unwrap().line_count(), 0);
        std::fs::remove_file(&path).ok();

        let missing = std::env::temp_dir().join("txtlens-app-test-does-not-exist.txt");
        assert!(CoreSource::open(&missing).is_err());
    }

    #[test]
    fn core_source_async_search_delivers_hits() {
        let path = temp_file(
            "core-search.txt",
            "alpha\nbeta ERROR\ngamma ERROR\n".as_bytes(),
        );
        let src = CoreSource::open(&path).unwrap();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let progress = Arc::new(std::sync::atomic::AtomicU8::new(0));
        src.spawn_search("ERROR".to_owned(), 10, cancel, progress, tx);
        let hits = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("后台搜索应在 5 秒内返回")
            .expect("未取消应有结果");
        assert_eq!(hits, vec![Hit { line: 1, col: 5 }, Hit { line: 2, col: 6 }]);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn core_source_edit_save_undo_redo() {
        let path = temp_file("core-edit.txt", "第一行\n第二行\n".as_bytes());
        let src = CoreSource::open(&path).unwrap();
        assert!(src.is_editable());
        assert!(!src.is_dirty());
        // 行 0 列 3 插入，跨行删除，撤销/重做
        src.insert_at((0, 3), "插入").unwrap();
        assert_eq!(src.line_text(0), "第一行插入");
        assert!(src.is_dirty());
        src.delete_range((0, 3), (1, 1)).unwrap();
        assert_eq!(src.line_count(), 1);
        assert_eq!(src.line_text(0), "第一行二行");
        assert!(src.undo());
        assert_eq!(src.line_count(), 2);
        assert!(src.redo());
        assert_eq!(src.line_count(), 1);
        // 保存后落盘、dirty 清除、undo 历史清空（core 语义）
        src.save().unwrap();
        assert!(!src.is_dirty());
        assert!(!src.undo());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "第一行二行\n");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn core_source_insert_into_empty_file() {
        let path = temp_file("core-edit-empty.txt", b"");
        let src = CoreSource::open(&path).unwrap();
        src.insert_at((0, 0), "你好\n世界").unwrap();
        assert_eq!(src.line_count(), 2);
        assert_eq!(src.line_text(1), "世界");
        src.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "你好\n世界");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn text_range_extracts_selection() {
        let path = temp_file("core-range.txt", "abcdef\n中文测试\nxyz".as_bytes());
        let src = CoreSource::open(&path).unwrap();
        assert_eq!(src.text_range((0, 2), (1, 2)).unwrap(), "cdef\n中文");
        assert_eq!(src.text_range((2, 0), (2, 3)).unwrap(), "xyz");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn memory_source_edit_save_as() {
        let src = MemorySource::new_untitled(1);
        assert!(src.is_editable());
        assert!(!src.is_dirty());
        assert_eq!(src.tab_title(), "未命名 1");
        src.insert_at((0, 0), "你好\n世界").unwrap();
        assert_eq!(src.line_count(), 2);
        assert!(src.is_dirty());
        assert!(src.undo());
        assert_eq!(src.line_text(0), "");
        assert!(src.redo());
        let path = temp_file("memory-save-as.txt", b"");
        src.save_as(&path).unwrap();
        assert!(!src.is_dirty());
        assert_eq!(src.file_path_owned(), Some(path.clone()));
        assert_eq!(src.tab_title(), "txtlens-app-test-memory-save-as.txt");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "你好\n世界");
        std::fs::remove_file(path).ok();
    }
}
