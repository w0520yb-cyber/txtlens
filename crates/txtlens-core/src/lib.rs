//! TxtLens core engine: open huge text files without loading them into memory.
//!
//! Design (see `docs/SPEC.md`):
//! - The original file is memory-mapped (`memmap2`); it is never read into a
//!   single `String`/`Vec` and never fully decoded.
//! - A line index (byte offset of each line start) is built by scanning for
//!   newline bytes with `memchr`. Only the lines a caller asks for are decoded.
//! - Edits live in a piece table over the mapped original plus an append-only
//!   "add" buffer, so a multi-GB file stays editable without copying it.
//! - `save_as` streams pieces to another file; `save` atomically replaces
//!   the original via a same-directory temp file (unmapping first, which
//!   Windows requires) and keeps the document editable afterwards.
//! - Undo/redo snapshot the piece list per edit; `is_dirty` compares the
//!   current state id with the last saved one, so undoing back to the save
//!   point reads clean. Saving clears the undo history (snapshots reference
//!   the pre-save mapping).
//! - The line index is sparse: one checkpoint every 1024 lines, so a
//!   100M-line file needs ~1.6 MB of index instead of ~800 MB. Locating a
//!   line scans forward at most 1024 lines from its checkpoint.
//!
//! Positions (`insert`, `delete`, `SearchHit::byte_offset`) are byte offsets
//! into the current (possibly edited) document content, in the document's
//! original encoding. For UTF-16 documents positions must be even (aligned
//! to a code unit).

use encoding_rs::{Encoding, GB18030, UTF_16BE, UTF_16LE, UTF_8};
use memmap2::Mmap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// One literal-search match. `line` is 0-based; `byte_offset` is the offset
/// of the match start in the current document content (original encoding).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchHit {
    pub line: usize,
    pub byte_offset: usize,
}

/// Target encoding for [`Document::save_as_with_encoding`] (编码转换另存为).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveEncoding {
    Utf8,
    Gb18030,
    Utf16Le,
}

impl SaveEncoding {
    pub fn name(&self) -> &'static str {
        match self {
            SaveEncoding::Utf8 => "UTF-8",
            SaveEncoding::Gb18030 => "GB18030",
            SaveEncoding::Utf16Le => "UTF-16LE",
        }
    }
}

/// Result of [`Document::refresh_from_disk`] (log tailing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// File unchanged (or document has unsaved edits: never clobbered).
    Unchanged,
    /// File grew; only the appended region was indexed.
    Appended { added_bytes: usize },
    /// File shrank / rotated / was rewritten; fully reloaded from disk.
    Reloaded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Original,
    Add,
}

#[derive(Debug, Clone, Copy)]
struct Piece {
    source: Source,
    start: usize,
    len: usize,
}

/// Lines between sparse-index checkpoints.
const CHECKPOINT_EVERY: usize = 1024;

#[derive(Debug, Clone, Copy)]
struct Checkpoint {
    line: usize,
    start: usize,
}

/// One undoable edit: piece-list snapshots before/after, tagged with unique
/// state ids so dirty tracking survives undo/redo branching.
struct HistoryEntry {
    before_id: u64,
    after_id: u64,
    before_pieces: Vec<Piece>,
    before_len: usize,
    after_pieces: Vec<Piece>,
    after_len: usize,
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// A text document backed by a memory-mapped file plus a piece-table edit
/// overlay. See the crate docs for the model.
pub struct Document {
    path: PathBuf,
    mmap: Option<Mmap>,
    file_size: u64,
    encoding: &'static Encoding,
    encoding_name: &'static str,
    pieces: Vec<Piece>,
    add_buffer: Vec<u8>,
    byte_len: usize,
    checkpoints: Vec<Checkpoint>,
    line_count_total: usize,
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    state_id: u64,
    saved_state_id: u64,
    next_state_id: u64,
    /// Last up-to-4KiB of file content as of open/last refresh; rotation
    /// guard for tailing (reading the live mmap at refresh time would
    /// see same-inode rewrites and match itself).
    tail_fingerprint: Vec<u8>,
}

impl Document {
    /// Open `path` via mmap and build the line index. The file content is
    /// not copied into memory; the OS pages it in on demand.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Document> {
        let path = path.as_ref().to_path_buf();
        let file = File::open(&path)?;
        let file_size = file.metadata()?.len();
        let mmap = if file_size == 0 {
            None
        } else {
            // SAFETY: we only read through the mapping and never mutate the
            // file while it is mapped. `save_as` refuses to write to the
            // original path. If another process truncates the file while we
            // hold the mapping, reads may fault — the same caveat every
            // mmap-based editor accepts.
            Some(unsafe { Mmap::map(&file)? })
        };
        let sample: &[u8] = match &mmap {
            Some(m) => &m[..m.len().min(8192)],
            None => &[],
        };
        let (encoding, encoding_name) = detect_encoding(sample);
        let byte_len = file_size as usize;
        let pieces = if byte_len == 0 {
            Vec::new()
        } else {
            vec![Piece {
                source: Source::Original,
                start: 0,
                len: byte_len,
            }]
        };
        let mut doc = Document {
            path,
            mmap,
            file_size,
            encoding,
            encoding_name,
            pieces,
            add_buffer: Vec::new(),
            byte_len,
            checkpoints: Vec::new(),
            line_count_total: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            state_id: 0,
            saved_state_id: 0,
            next_state_id: 1,
            tail_fingerprint: Vec::new(),
        };
        doc.tail_fingerprint = doc.current_tail_fingerprint();
        doc.rebuild_line_index();
        Ok(doc)
    }

    /// Size of the original file on disk, in bytes.
    pub fn file_size(&self) -> u64 {
        self.file_size
    }

    /// Current content length in bytes (original encoding), after edits.
    pub fn byte_len(&self) -> usize {
        self.byte_len
    }

    /// Detected encoding: `"UTF-8"`, `"GB18030"`, `"UTF-16LE"` or `"UTF-16BE"`.
    pub fn encoding_name(&self) -> &str {
        self.encoding_name
    }

    /// Number of lines. An empty file has 0 lines; a trailing newline does
    /// not create an extra empty line (`"a\n"` is 1 line, `"a\n\n"` is 2).
    pub fn line_count(&self) -> usize {
        self.line_count_total
    }

    /// Whether the current content differs from the last saved (or opened)
    /// state. Undoing back to the save point makes this `false` again.
    pub fn is_dirty(&self) -> bool {
        self.state_id != self.saved_state_id
    }

    /// 内容版本：每次编辑/撤销/重做后变化（撤销回旧状态时回到旧值），
    /// GUI 用作行布局缓存失效键。
    pub fn version(&self) -> u64 {
        self.state_id
    }

    /// Whether there is an edit to undo. Saving clears the history.
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Whether there is an undone edit to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Undo the last edit. Returns `false` when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.undo_stack.pop() else {
            return false;
        };
        self.pieces = entry.before_pieces.clone();
        self.byte_len = entry.before_len;
        self.state_id = entry.before_id;
        self.redo_stack.push(entry);
        self.rebuild_line_index();
        true
    }

    /// Redo the last undone edit. Returns `false` when there is nothing to
    /// redo. Any new edit clears the redo stack.
    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.redo_stack.pop() else {
            return false;
        };
        self.pieces = entry.after_pieces.clone();
        self.byte_len = entry.after_len;
        self.state_id = entry.after_id;
        self.undo_stack.push(entry);
        self.rebuild_line_index();
        true
    }

    fn record_edit(&mut self, before_pieces: Vec<Piece>, before_len: usize) {
        let after_id = self.next_state_id;
        self.next_state_id += 1;
        self.undo_stack.push(HistoryEntry {
            before_id: self.state_id,
            after_id,
            before_pieces,
            before_len,
            after_pieces: self.pieces.clone(),
            after_len: self.byte_len,
        });
        self.redo_stack.clear();
        self.state_id = after_id;
    }

    /// Decode one line (0-based) without its line terminator (`\n` or
    /// `\r\n`). Returns `None` if `line` is out of range. Only this line's
    /// bytes are decoded.
    pub fn line_text(&self, line: usize) -> Option<String> {
        let (start, end) = self.line_bounds(line)?;
        let mut bytes = self.read_range(start..end);
        strip_line_terminator(
            &mut bytes,
            self.is_utf16(),
            self.encoding_name == "UTF-16BE",
        );
        let text = self.encoding.decode(&bytes).0.into_owned();
        if line == 0 {
            Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
        } else {
            Some(text)
        }
    }

    /// Line length in bytes (original encoding, incl. terminator).
    pub fn line_byte_len(&self, line: usize) -> Option<usize> {
        let (start, end) = self.line_bounds(line)?;
        Some(end - start)
    }

    /// Decode only a byte sub-range of a line (relative to line start).
    /// For super-long lines the GUI renders a window without decoding
    /// the whole line into memory every frame.
    pub fn line_text_range(
        &self,
        line: usize,
        rel_start: usize,
        max_bytes: usize,
    ) -> Option<String> {
        let (start, end) = self.line_bounds(line)?;
        let from = (start + rel_start).min(end);
        let to = (from + max_bytes).min(end);
        let mut bytes = self.read_range(from..to);
        strip_line_terminator(
            &mut bytes,
            self.is_utf16(),
            self.encoding_name == "UTF-16BE",
        );
        Some(self.encoding.decode(&bytes).0.into_owned())
    }

    /// Byte offset of (`line`, `char_col`) in the current content, in the
    /// document's original encoding. `line` and `char_col` are 0-based;
    /// `char_col` counts Unicode scalar values, matching the text
    /// [`Document::line_text`] returns (so column 0 of line 0 is after a
    /// BOM when one is present). A `char_col` past the end of the line is
    /// clamped to the line end, excluding the line terminator. Returns
    /// `None` if `line` does not exist. Only that line's bytes are scanned.
    pub fn byte_offset(&self, line: usize, char_col: usize) -> Option<usize> {
        let (start, end) = self.line_bounds(line)?;
        let mut bytes = self.read_range(start..end);
        strip_line_terminator(
            &mut bytes,
            self.is_utf16(),
            self.encoding_name == "UTF-16BE",
        );
        let bom = if line == 0 { self.bom_len(&bytes) } else { 0 };
        let mut pos = bom;
        for _ in 0..char_col {
            if pos >= bytes.len() {
                break;
            }
            pos += self.first_char_byte_len(&bytes[pos..]);
        }
        Some(start + pos.min(bytes.len()))
    }

    /// Inverse of [`Document::byte_offset`]: the (line, char column) of a
    /// byte offset in the current content. The offset is clamped to the
    /// document; an offset inside the BOM, inside a multi-byte character,
    /// or inside a line terminator rounds down to that character's column
    /// (terminator offsets clamp to the line's char count). An empty
    /// document yields `(0, 0)`.
    pub fn line_col_of_offset(&self, offset: usize) -> (usize, usize) {
        if self.byte_len == 0 || self.line_count_total == 0 {
            return (0, 0);
        }
        let offset = offset.min(self.byte_len);
        let line = self.line_of_offset(offset);
        let Some((start, end)) = self.line_bounds(line) else {
            return (line, 0);
        };
        let mut bytes = self.read_range(start..end);
        strip_line_terminator(
            &mut bytes,
            self.is_utf16(),
            self.encoding_name == "UTF-16BE",
        );
        let bom = if line == 0 { self.bom_len(&bytes) } else { 0 };
        let rel = offset.saturating_sub(start);
        if rel <= bom {
            return (line, 0);
        }
        let mut pos = bom;
        let mut col = 0usize;
        while pos < bytes.len() {
            let len = self.first_char_byte_len(&bytes[pos..]);
            if rel < pos + len {
                break; // inside this character: round down to its column
            }
            pos += len;
            col += 1;
        }
        (line, col)
    }

    /// Length of a leading BOM in `bytes` under this document's encoding,
    /// or 0. `line_text` strips the BOM character, so position APIs skip
    /// the same bytes to stay consistent with the visible text.
    fn bom_len(&self, bytes: &[u8]) -> usize {
        let bom: &[u8] = match self.encoding_name {
            "UTF-8" => &[0xEF, 0xBB, 0xBF],
            "UTF-16LE" => &[0xFF, 0xFE],
            "UTF-16BE" => &[0xFE, 0xFF],
            _ => return 0,
        };
        if bytes.starts_with(bom) {
            bom.len()
        } else {
            0
        }
    }

    /// Byte length of the first character in `bytes` (non-empty) under this
    /// document's encoding, measured on the original bytes so invalid
    /// sequences count as one replacement character of their raw length
    /// (1 byte, or one UTF-16 code unit).
    fn first_char_byte_len(&self, bytes: &[u8]) -> usize {
        let len = match self.encoding_name {
            "UTF-8" => {
                let b = bytes[0];
                let want = if b < 0x80 {
                    1
                } else if (0xC2..=0xDF).contains(&b) {
                    2
                } else if (0xE0..=0xEF).contains(&b) {
                    3
                } else if (0xF0..=0xF4).contains(&b) {
                    4
                } else {
                    1
                };
                if want > 1
                    && (bytes.len() < want
                        || bytes[1..want].iter().any(|c| !(0x80..=0xBF).contains(c)))
                {
                    1
                } else {
                    want
                }
            }
            "GB18030" => {
                let b = bytes[0];
                if !(0x81..=0xFE).contains(&b) || bytes.len() < 2 {
                    1
                } else if (0x30..=0x39).contains(&bytes[1]) {
                    // Four-byte form: 81-FE 30-39 81-FE 30-39.
                    if bytes.len() >= 4
                        && (0x81..=0xFE).contains(&bytes[2])
                        && (0x30..=0x39).contains(&bytes[3])
                    {
                        4
                    } else {
                        1
                    }
                } else if (0x40..=0xFE).contains(&bytes[1]) && bytes[1] != 0x7F {
                    2
                } else {
                    1
                }
            }
            "UTF-16LE" | "UTF-16BE" => {
                if bytes.len() < 4 {
                    return bytes.len().min(2);
                }
                let unit = |i: usize| -> u16 {
                    if self.encoding_name == "UTF-16BE" {
                        u16::from_be_bytes([bytes[i], bytes[i + 1]])
                    } else {
                        u16::from_le_bytes([bytes[i], bytes[i + 1]])
                    }
                };
                if (0xD800..=0xDBFF).contains(&unit(0)) && (0xDC00..=0xDFFF).contains(&unit(2)) {
                    4 // surrogate pair = one scalar
                } else {
                    2
                }
            }
            _ => {
                // Exotic chardetng guess: decode and re-encode one char.
                let text = self.encoding.decode(bytes).0;
                match text.chars().next() {
                    Some(c) => {
                        let mut buf = [0u8; 4];
                        self.encode_text(c.encode_utf8(&mut buf)).len()
                    }
                    None => 1,
                }
            }
        };
        len.clamp(1, bytes.len())
    }

    /// Literal search for `needle`, returning at most `limit` hits in
    /// document order. The needle is encoded into the document encoding and
    /// matched against the raw bytes in chunks (`memchr`'s `memmem`), so the
    /// file is never decoded wholesale. An empty needle or `limit == 0`
    /// returns no hits.
    pub fn search(&self, needle: &str, limit: usize) -> Vec<SearchHit> {
        self.search_cancellable(needle, limit, &AtomicBool::new(false), &|_| {})
            .unwrap_or_default()
    }

    /// [`Document::search`] with cooperative cancellation and progress.
    ///
    /// Returns `None` as soon as `cancel` is observed set (checked before
    /// starting and between 64 KiB scan chunks; partial hits are
    /// discarded). `progress` is called with the percentage of document
    /// bytes scanned so far (0..=100, monotonic non-decreasing, called
    /// only when the percentage changes); a scan that runs to completion
    /// ends with 100, while stopping early at `limit` reports only the
    /// proportion actually scanned. When not cancelled, the hits are
    /// exactly what [`Document::search`] returns.
    pub fn search_cancellable(
        &self,
        needle: &str,
        limit: usize,
        cancel: &AtomicBool,
        progress: &dyn Fn(u8),
    ) -> Option<Vec<SearchHit>> {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let needle = self.encode_text(needle);
        if needle.is_empty() || limit == 0 || self.byte_len == 0 {
            progress(100);
            return Some(Vec::new());
        }
        let finder = memchr::memmem::Finder::new(&needle);
        let mut hits = Vec::new();
        let mut scanned = 0usize;
        let mut last_pct = u8::MAX;
        // Streaming window: piece slices are fed in chunks with an overlap
        // of needle.len()-1 so matches crossing chunk/piece boundaries are
        // found exactly once (a hit is accepted only when its end first
        // becomes visible).
        let mut window: Vec<u8> = Vec::new();
        let mut window_start = 0usize; // logical offset of window[0]
        let mut covered_end = 0usize; // logical offset already fully searched
        'outer: for piece in &self.pieces {
            let bytes = self.piece_bytes(piece);
            for chunk in bytes.chunks(64 * 1024) {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                window.extend_from_slice(chunk);
                let window_end = window_start + window.len();
                for rel in finder.find_iter(&window) {
                    let offset = window_start + rel;
                    if offset + needle.len() <= covered_end {
                        continue; // already reported in an earlier window
                    }
                    hits.push(SearchHit {
                        line: self.line_of_offset(offset),
                        byte_offset: offset,
                    });
                    if hits.len() >= limit {
                        break 'outer;
                    }
                }
                covered_end = window_end;
                let keep = (needle.len() - 1).min(window.len());
                let drain = window.len() - keep;
                window.drain(..drain);
                window_start += drain;
                scanned += chunk.len();
                let pct = (scanned * 100 / self.byte_len).min(100) as u8;
                if pct != last_pct {
                    last_pct = pct;
                    progress(pct);
                }
            }
        }
        Some(hits)
    }

    /// Insert `text` (encoded into the document encoding) at byte position
    /// `byte_pos` in the current content. Appending at `byte_len()` is
    /// allowed. Characters the encoding cannot represent are written as
    /// numeric character references by `encoding_rs` (GB18030 covers all of
    /// Unicode, so this only matters in theory).
    pub fn insert(&mut self, byte_pos: usize, text: &str) -> io::Result<()> {
        self.check_position(byte_pos)?;
        let encoded = self.encode_text(text);
        if encoded.is_empty() {
            return Ok(());
        }
        let before_pieces = self.pieces.clone();
        let before_len = self.byte_len;
        let add_start = self.add_buffer.len();
        self.add_buffer.extend_from_slice(&encoded);
        let idx = self.split_at(byte_pos);
        self.pieces.insert(
            idx,
            Piece {
                source: Source::Add,
                start: add_start,
                len: encoded.len(),
            },
        );
        self.byte_len += encoded.len();
        self.record_edit(before_pieces, before_len);
        self.rebuild_line_index();
        Ok(())
    }

    /// Delete the byte range `range` from the current content.
    pub fn delete(&mut self, range: Range<usize>) -> io::Result<()> {
        if range.start > range.end {
            return Err(invalid("delete range start is after its end"));
        }
        self.check_position(range.start)?;
        self.check_position(range.end)?;
        if range.is_empty() {
            return Ok(());
        }
        let before_pieces = self.pieces.clone();
        let before_len = self.byte_len;
        let start_idx = self.split_at(range.start);
        let end_idx = self.split_at(range.end);
        self.pieces.drain(start_idx..end_idx);
        self.byte_len -= range.end - range.start;
        self.record_edit(before_pieces, before_len);
        self.rebuild_line_index();
        Ok(())
    }

    /// Replace byte range with `text` as a single undoable edit.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str) -> io::Result<()> {
        if range.start > range.end {
            return Err(invalid("replace range start is after its end"));
        }
        self.check_position(range.start)?;
        self.check_position(range.end)?;
        let encoded = self.encode_text(text);
        if range.is_empty() && encoded.is_empty() {
            return Ok(());
        }
        let before_pieces = self.pieces.clone();
        let before_len = self.byte_len;
        let start_idx = self.split_at(range.start);
        let end_idx = self.split_at(range.end);
        self.pieces.drain(start_idx..end_idx);
        if !encoded.is_empty() {
            let add_start = self.add_buffer.len();
            self.add_buffer.extend_from_slice(&encoded);
            self.pieces.insert(
                start_idx,
                Piece {
                    source: Source::Add,
                    start: add_start,
                    len: encoded.len(),
                },
            );
        }
        self.byte_len = self.byte_len - (range.end - range.start) + encoded.len();
        self.record_edit(before_pieces, before_len);
        self.rebuild_line_index();
        Ok(())
    }

    /// Replace every non-overlapping occurrence of `needle` with
    /// `replacement` as ONE undoable edit (piece list rebuilt once,
    /// line index rebuilt once — never per-hit).
    ///
    /// Returns `Ok(Some(n))` with the replacement count, `Ok(None)` if
    /// cancelled before applying (document untouched), and `Err` if the
    /// hit count would exceed `max_replacements` (document untouched).
    /// `progress` reports the search-scan percentage like
    /// [`Document::search_cancellable`].
    pub fn replace_all(
        &mut self,
        needle: &str,
        replacement: &str,
        max_replacements: usize,
        cancel: &AtomicBool,
        progress: &dyn Fn(u8),
    ) -> io::Result<Option<usize>> {
        if needle.is_empty() || max_replacements == 0 {
            return Ok(Some(0));
        }
        let needle_bytes = self.encode_text(needle);
        if needle_bytes.is_empty() {
            return Ok(Some(0));
        }
        let Some(hits) = self.search_cancellable(needle, max_replacements + 1, cancel, progress)
        else {
            return Ok(None);
        };
        if hits.len() > max_replacements {
            return Err(invalid("命中数超过全部替换上限，已取消（文档未修改）"));
        }
        if hits.is_empty() {
            return Ok(Some(0));
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let encoded = self.encode_text(replacement);
        let before_pieces = self.pieces.clone();
        let before_len = self.byte_len;
        let add_start = self.add_buffer.len();
        if !encoded.is_empty() {
            self.add_buffer.extend_from_slice(&encoded);
        }
        // Rebuild pieces: kept segments between hits + replacement pieces
        // (all referencing the same add-buffer range).
        let old_pieces = std::mem::take(&mut self.pieces);
        let mut new_pieces: Vec<Piece> = Vec::with_capacity(hits.len() * 2 + 1);
        let mut cursor = 0usize; // logical offset kept up to
        let push_kept = |from: usize, to: usize, pieces: &mut Vec<Piece>| {
            if from >= to {
                return;
            }
            let mut pos = 0usize;
            for piece in &old_pieces {
                let piece_end = pos + piece.len;
                if piece_end > from && pos < to {
                    let f = from.max(pos) - pos;
                    let t = to.min(piece_end) - pos;
                    pieces.push(Piece {
                        source: piece.source,
                        start: piece.start + f,
                        len: t - f,
                    });
                }
                pos = piece_end;
                if pos >= to {
                    break;
                }
            }
        };
        for hit in &hits {
            push_kept(cursor, hit.byte_offset, &mut new_pieces);
            if !encoded.is_empty() {
                new_pieces.push(Piece {
                    source: Source::Add,
                    start: add_start,
                    len: encoded.len(),
                });
            }
            cursor = hit.byte_offset + needle_bytes.len();
        }
        push_kept(cursor, before_len, &mut new_pieces);
        self.pieces = new_pieces;
        self.byte_len = before_len - hits.len() * needle_bytes.len() + hits.len() * encoded.len();
        self.record_edit(before_pieces, before_len);
        self.rebuild_line_index();
        Ok(Some(hits.len()))
    }

    /// Pick up external changes to the file (log tailing). Never touches
    /// a dirty document. Growth is indexed incrementally (only the
    /// appended region is scanned; a tail-sample check guards against
    /// rotation to a larger different file). Shrinkage, same-size
    /// rewrite (`force_reload`, caller saw mtime change) or a failed
    /// tail check reloads fully. Content version always advances on
    /// change so GUI caches invalidate.
    pub fn refresh_from_disk(&mut self, force_reload: bool) -> io::Result<RefreshOutcome> {
        if self.is_dirty() {
            return Ok(RefreshOutcome::Unchanged);
        }
        let new_size = std::fs::metadata(&self.path)?.len();
        if new_size == self.file_size && !force_reload {
            return Ok(RefreshOutcome::Unchanged);
        }
        let clean_single = self.pieces.len() <= 1
            && self
                .pieces
                .first()
                .is_none_or(|p| p.source == Source::Original && p.start == 0);
        if new_size > self.file_size && !force_reload && clean_single && self.byte_len > 0 {
            // Rotation guard: last up-to-4KiB of old content must still be
            // at the same offset in the grown file.
            let sample = self.tail_fingerprint.clone();
            let sample_len = sample.len();
            let old_len = self.byte_len;
            let old_count = self.line_count_total;
            let old_ends_newline = self.ends_with_newline();
            drop(self.mmap.take());
            let file = File::open(&self.path)?;
            let mapped = map_file(&file, new_size)?;
            let prefix_ok = match &mapped {
                Some(m) => {
                    m.len() >= old_len && &m[old_len - sample_len..old_len] == sample.as_slice()
                }
                None => false,
            };
            if prefix_ok {
                self.mmap = mapped;
                self.file_size = new_size;
                self.byte_len = new_size as usize;
                self.pieces = vec![Piece {
                    source: Source::Original,
                    start: 0,
                    len: self.byte_len,
                }];
                self.index_appended(old_len, old_count, old_ends_newline);
                self.tail_fingerprint = self.current_tail_fingerprint();
                self.bump_clean_version();
                return Ok(RefreshOutcome::Appended {
                    added_bytes: self.byte_len - old_len,
                });
            }
            // Rotated: fall through to full reload (mmap already dropped).
            return self.reload_from_disk();
        }
        self.reload_from_disk()
    }

    fn current_tail_fingerprint(&self) -> Vec<u8> {
        let len = self.byte_len.min(4096);
        if len == 0 {
            return Vec::new();
        }
        // Read from disk when possible so the fingerprint reflects the
        // file, not unsaved piece-table edits.
        if let Ok(mut f) = File::open(&self.path) {
            if f.seek(SeekFrom::Start((self.file_size as usize - len) as u64))
                .is_ok()
            {
                let mut buf = vec![0u8; len];
                if f.read_exact(&mut buf).is_ok() {
                    return buf;
                }
            }
        }
        self.read_range(self.byte_len - len..self.byte_len)
    }

    fn reload_from_disk(&mut self) -> io::Result<RefreshOutcome> {
        let next = self.next_state_id;
        let path = self.path.clone();
        drop(self.mmap.take());
        let mut fresh = Document::open(&path)?;
        // Keep version monotonic so GUI line caches never alias old content.
        fresh.state_id = next;
        fresh.saved_state_id = next;
        fresh.next_state_id = next + 1;
        *self = fresh;
        Ok(RefreshOutcome::Reloaded)
    }

    fn bump_clean_version(&mut self) {
        let id = self.next_state_id;
        self.next_state_id += 1;
        self.state_id = id;
        self.saved_state_id = id;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    fn ends_with_newline(&self) -> bool {
        if self.byte_len == 0 {
            return false;
        }
        if self.is_utf16() {
            if self.byte_len < 2 {
                return false;
            }
            let tail = self.read_range(self.byte_len - 2..self.byte_len);
            if self.encoding_name == "UTF-16BE" {
                tail == [0x00, 0x0A]
            } else {
                tail == [0x0A, 0x00]
            }
        } else {
            self.read_range(self.byte_len - 1..self.byte_len) == *b"\n"
        }
    }

    /// Incrementally extend checkpoints/line count over the appended
    /// region `[old_len, byte_len)`; mirrors `rebuild_line_index`
    /// semantics (trailing newline creates no extra line).
    fn index_appended(&mut self, old_len: usize, old_count: usize, old_ends_newline: bool) {
        let mut count = old_count;
        if old_ends_newline {
            // A new line begins exactly at old_len.
            if count > 0 && count.is_multiple_of(CHECKPOINT_EVERY) {
                self.checkpoints.push(Checkpoint {
                    line: count,
                    start: old_len,
                });
            }
            count += 1;
        }
        let bytes: &[u8] = match &self.mmap {
            Some(m) => &m[old_len..self.byte_len],
            None => &[],
        };
        let note_newline = |next: usize, count: &mut usize, checkpoints: &mut Vec<Checkpoint>| {
            if next < self.byte_len {
                if count.is_multiple_of(CHECKPOINT_EVERY) {
                    checkpoints.push(Checkpoint {
                        line: *count,
                        start: next,
                    });
                }
                *count += 1;
            }
        };
        if self.is_utf16() {
            let be = self.encoding_name == "UTF-16BE";
            let mut i = 0;
            while i + 2 <= bytes.len() {
                let unit = &bytes[i..i + 2];
                let is_newline = if be {
                    unit == [0x00, 0x0A]
                } else {
                    unit == [0x0A, 0x00]
                };
                if is_newline {
                    let next = old_len + i + 2;
                    note_newline(next, &mut count, &mut self.checkpoints);
                }
                i += 2;
            }
        } else {
            for rel in memchr::memchr_iter(b'\n', bytes) {
                let next = old_len + rel + 1;
                note_newline(next, &mut count, &mut self.checkpoints);
            }
        }
        self.line_count_total = count;
    }

    /// Stream the current content to `path` in the original encoding. The
    /// original file is not modified and the document stays associated with
    /// it (so `is_dirty` is unaffected); writing to the original path itself
    /// is refused — use [`Document::save`] for in-place save.
    pub fn save_as(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if let (Ok(target), Ok(original)) = (path.canonicalize(), self.path.canonicalize()) {
            if target == original {
                return Err(invalid(
                    "save_as target is the original file, which is memory-mapped",
                ));
            }
        }
        let file = File::create(path)?;
        let mut writer = BufWriter::with_capacity(256 * 1024, file);
        for piece in &self.pieces {
            writer.write_all(self.piece_bytes(piece))?;
        }
        writer.flush()
    }

    /// Like [`Document::save_as`], but transcode the content into `target`
    /// encoding while streaming (编码转换：如 GBK 日志另存为 UTF-8）。
    /// Decoding/encoding runs in 64 KiB chunks through a streaming decoder,
    /// so a multi-GB file is never fully decoded into memory. When `target`
    /// matches the document encoding the bytes are copied verbatim (BOM
    /// preserved). Converting strips a source BOM; UTF-16LE output gets a
    /// BOM, UTF-8/GB18030 output does not. Characters GB18030 cannot
    /// represent are written as numeric character references by
    /// `encoding_rs` (GB18030 covers all of Unicode, so this is rare).
    /// Writing to the original path is refused, as in `save_as`.
    pub fn save_as_with_encoding(
        &self,
        path: impl AsRef<Path>,
        target: SaveEncoding,
    ) -> io::Result<()> {
        if target.name() == self.encoding_name {
            return self.save_as(path);
        }
        let path = path.as_ref();
        if let (Ok(target_path), Ok(original)) = (path.canonicalize(), self.path.canonicalize()) {
            if target_path == original {
                return Err(invalid(
                    "save_as target is the original file, which is memory-mapped",
                ));
            }
        }
        let file = File::create(path)?;
        let mut writer = BufWriter::with_capacity(256 * 1024, file);
        if target == SaveEncoding::Utf16Le {
            writer.write_all(&[0xFF, 0xFE])?;
        }
        let mut decoder = self.encoding.new_decoder();
        let mut text = String::new();
        let encode_and_write = |writer: &mut BufWriter<File>, text: &str| -> io::Result<()> {
            match target {
                SaveEncoding::Utf8 => writer.write_all(text.as_bytes()),
                SaveEncoding::Gb18030 => writer.write_all(&GB18030.encode(text).0),
                // encoding_rs encodes UTF-16 as UTF-8 (WHATWG); do it by hand.
                SaveEncoding::Utf16Le => {
                    let mut buf = Vec::with_capacity(text.len() * 2);
                    for unit in text.encode_utf16() {
                        buf.extend_from_slice(&unit.to_le_bytes());
                    }
                    writer.write_all(&buf)
                }
            }
        };
        for piece in &self.pieces {
            for chunk in self.piece_bytes(piece).chunks(64 * 1024) {
                text.clear();
                // Reserve worst case so decode_to_string never reports
                // OutputFull; the buffer is reused across chunks.
                let need = decoder
                    .max_utf8_buffer_length(chunk.len())
                    .unwrap_or(chunk.len() * 3);
                text.reserve(need);
                let _ = decoder.decode_to_string(chunk, &mut text, false);
                encode_and_write(&mut writer, &text)?;
            }
        }
        text.clear();
        text.reserve(16);
        let _ = decoder.decode_to_string(&[], &mut text, true);
        encode_and_write(&mut writer, &text)?;
        writer.flush()
    }

    /// Save in place, atomically replacing the original file, and keep this
    /// document editable afterwards (no reopen needed by the caller).
    ///
    /// Steps: stream the current content to a temp file in the same
    /// directory and `sync_all` it, drop the memory mapping, rename the
    /// temp file over the original, then re-map the new file and reset the
    /// piece table to a single original piece. On Windows
    /// `std::fs::rename` replaces an existing destination file
    /// (MoveFileExW + MOVEFILE_REPLACE_EXISTING) but cannot replace a file
    /// that is memory-mapped or held open by another process without delete
    /// sharing — hence unmapping first. If another process holds the file,
    /// the rename fails, the original stays intact, the mapping is restored
    /// and the error is returned with edits preserved.
    ///
    /// Failure before the rename leaves the original file and this document
    /// untouched and removes the temp file. Saving clears undo/redo history
    /// (snapshots reference the pre-save mapping). File permissions are
    /// copied to the replacement; ownership/extended attributes are not.
    /// A clean document whose file still exists is a no-op.
    pub fn save(&mut self) -> io::Result<()> {
        if !self.is_dirty() && self.path.is_file() {
            return Ok(());
        }
        if self.path.is_dir() {
            return Err(invalid("save target path is a directory"));
        }
        let dir = match self.path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let (temp_path, temp_file) = create_temp_file(&dir)?;
        if let Err(e) = self.write_pieces_to(temp_file) {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }
        if let Ok(meta) = std::fs::metadata(&self.path) {
            let _ = std::fs::set_permissions(&temp_path, meta.permissions());
        }
        // Unmap before replacing: required on Windows, harmless elsewhere.
        drop(self.mmap.take());
        match std::fs::rename(&temp_path, &self.path) {
            Ok(()) => {
                self.saved_state_id = self.state_id;
                self.undo_stack.clear();
                self.redo_stack.clear();
                // Re-map the saved file. If this fails the content on disk
                // is correct but this document's view is stale; the caller
                // should reopen. (Not expected in practice.)
                let file = File::open(&self.path)?;
                self.file_size = file.metadata()?.len();
                self.mmap = map_file(&file, self.file_size)?;
                self.pieces = if self.byte_len == 0 {
                    Vec::new()
                } else {
                    vec![Piece {
                        source: Source::Original,
                        start: 0,
                        len: self.byte_len,
                    }]
                };
                self.add_buffer.clear();
                self.tail_fingerprint = self.current_tail_fingerprint();
                Ok(())
            }
            Err(e) => {
                let _ = std::fs::remove_file(&temp_path);
                // Original file is intact; restore the mapping so the
                // document (and its edits) stays usable.
                if let Ok(file) = File::open(&self.path) {
                    if let Ok(meta) = file.metadata() {
                        self.mmap = map_file(&file, meta.len()).ok().flatten();
                    }
                }
                Err(e)
            }
        }
    }

    fn write_pieces_to(&self, file: File) -> io::Result<()> {
        let mut writer = BufWriter::with_capacity(256 * 1024, file);
        for piece in &self.pieces {
            writer.write_all(self.piece_bytes(piece))?;
        }
        writer.flush()?;
        writer.into_inner()?.sync_all()
    }

    fn is_utf16(&self) -> bool {
        matches!(self.encoding_name, "UTF-16LE" | "UTF-16BE")
    }

    fn check_position(&self, pos: usize) -> io::Result<()> {
        if pos > self.byte_len {
            return Err(invalid("byte position is past the end of the document"));
        }
        if self.is_utf16() && pos & 1 != 0 {
            return Err(invalid(
                "byte position is not aligned to a UTF-16 code unit",
            ));
        }
        Ok(())
    }

    fn encode_text(&self, text: &str) -> Vec<u8> {
        match self.encoding_name {
            // encoding_rs deliberately encodes UTF-16 as UTF-8 (WHATWG), so
            // encode UTF-16 by hand to preserve the document encoding.
            "UTF-16LE" => text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect(),
            "UTF-16BE" => text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect(),
            _ => self.encoding.encode(text).0.into_owned(),
        }
    }

    fn piece_bytes(&self, piece: &Piece) -> &[u8] {
        match piece.source {
            Source::Original => match &self.mmap {
                Some(m) => &m[piece.start..piece.start + piece.len],
                None => &[],
            },
            Source::Add => &self.add_buffer[piece.start..piece.start + piece.len],
        }
    }

    fn read_range(&self, range: Range<usize>) -> Vec<u8> {
        let mut out = Vec::with_capacity(range.end - range.start);
        let mut pos = 0usize;
        for piece in &self.pieces {
            let piece_end = pos + piece.len;
            if piece_end > range.start && pos < range.end {
                let from = range.start.max(pos) - pos;
                let to = range.end.min(piece_end) - pos;
                out.extend_from_slice(&self.piece_bytes(piece)[from..to]);
            }
            pos = piece_end;
            if pos >= range.end {
                break;
            }
        }
        out
    }

    /// Split the piece list at logical position `pos`; returns the index of
    /// the first piece starting at or after `pos`.
    fn split_at(&mut self, pos: usize) -> usize {
        let mut acc = 0usize;
        for i in 0..self.pieces.len() {
            let piece = self.pieces[i];
            if pos == acc {
                return i;
            }
            if pos < acc + piece.len {
                let left_len = pos - acc;
                let left = Piece {
                    len: left_len,
                    ..piece
                };
                let right = Piece {
                    start: piece.start + left_len,
                    len: piece.len - left_len,
                    ..piece
                };
                self.pieces[i] = left;
                self.pieces.insert(i + 1, right);
                return i + 1;
            }
            acc += piece.len;
        }
        self.pieces.len()
    }

    /// Byte bounds `(start, end)` of `line`, end excluding nothing (it is
    /// the next line's start or EOF; terminator stripping happens in
    /// `line_text`). Scans forward from the line's checkpoint.
    fn line_bounds(&self, line: usize) -> Option<(usize, usize)> {
        if line >= self.line_count_total {
            return None;
        }
        let checkpoint = self.checkpoints[line / CHECKPOINT_EVERY];
        let skip = line - checkpoint.line;
        let want = skip + usize::from(line + 1 < self.line_count_total);
        let starts = self.collect_line_starts(checkpoint.start, want);
        let start = if skip == 0 {
            checkpoint.start
        } else {
            *starts.get(skip - 1)?
        };
        let end = if line + 1 < self.line_count_total {
            *starts.get(skip)?
        } else {
            self.byte_len
        };
        Some((start, end))
    }

    /// The next `want` line-start offsets strictly after `from`. A start at
    /// exactly EOF (trailing newline) is included; callers filter it out
    /// when it is not a real line.
    fn collect_line_starts(&self, from: usize, want: usize) -> Vec<usize> {
        let mut out = Vec::new();
        if want == 0 {
            return out;
        }
        let mut pos = 0usize;
        for piece in &self.pieces {
            let piece_end = pos + piece.len;
            if piece_end > from {
                let bytes = self.piece_bytes(piece);
                let offset_in_piece = from.saturating_sub(pos);
                if self.is_utf16() {
                    let be = self.encoding_name == "UTF-16BE";
                    let mut i = offset_in_piece;
                    while i + 2 <= bytes.len() {
                        let unit = &bytes[i..i + 2];
                        let is_newline = if be {
                            unit == [0x00, 0x0A]
                        } else {
                            unit == [0x0A, 0x00]
                        };
                        if is_newline {
                            out.push(pos + i + 2);
                            if out.len() >= want {
                                return out;
                            }
                        }
                        i += 2;
                    }
                } else {
                    for rel in memchr::memchr_iter(b'\n', &bytes[offset_in_piece..]) {
                        out.push(pos + offset_in_piece + rel + 1);
                        if out.len() >= want {
                            return out;
                        }
                    }
                }
            }
            pos = piece_end;
        }
        out
    }

    fn line_of_offset(&self, offset: usize) -> usize {
        if self.checkpoints.is_empty() {
            return 0;
        }
        let idx = self
            .checkpoints
            .partition_point(|c| c.start <= offset)
            .saturating_sub(1);
        let checkpoint = self.checkpoints[idx];
        // At most CHECKPOINT_EVERY starts lie between this checkpoint and
        // the next one, so this scan is bounded.
        let extra = self
            .collect_line_starts(checkpoint.start, CHECKPOINT_EVERY + 1)
            .into_iter()
            .filter(|&start| start <= offset && start < self.byte_len)
            .count();
        checkpoint.line + extra
    }

    fn rebuild_line_index(&mut self) {
        let mut checkpoints = Vec::new();
        self.line_count_total = 0;
        if self.byte_len == 0 {
            self.checkpoints = checkpoints;
            return;
        }
        checkpoints.push(Checkpoint { line: 0, start: 0 });
        let mut count = 1usize;
        let mut pos = 0usize;
        if self.is_utf16() {
            let be = self.encoding_name == "UTF-16BE";
            for piece in &self.pieces {
                let bytes = self.piece_bytes(piece);
                for i in 0..bytes.len() / 2 {
                    let unit = &bytes[i * 2..i * 2 + 2];
                    let is_newline = if be {
                        unit == [0x00, 0x0A]
                    } else {
                        unit == [0x0A, 0x00]
                    };
                    if is_newline {
                        let next = pos + i * 2 + 2;
                        if next < self.byte_len {
                            if count.is_multiple_of(CHECKPOINT_EVERY) {
                                checkpoints.push(Checkpoint {
                                    line: count,
                                    start: next,
                                });
                            }
                            count += 1;
                        }
                    }
                }
                pos += piece.len;
            }
        } else {
            for piece in &self.pieces {
                let bytes = self.piece_bytes(piece);
                for rel in memchr::memchr_iter(b'\n', bytes) {
                    let next = pos + rel + 1;
                    if next < self.byte_len {
                        if count.is_multiple_of(CHECKPOINT_EVERY) {
                            checkpoints.push(Checkpoint {
                                line: count,
                                start: next,
                            });
                        }
                        count += 1;
                    }
                }
                pos += piece.len;
            }
        }
        self.checkpoints = checkpoints;
        self.line_count_total = count;
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.to_string())
}

fn strip_line_terminator(bytes: &mut Vec<u8>, utf16: bool, big_endian: bool) {
    if utf16 {
        let (lf, cr): ([u8; 2], [u8; 2]) = if big_endian {
            ([0x00, 0x0A], [0x00, 0x0D])
        } else {
            ([0x0A, 0x00], [0x0D, 0x00])
        };
        if bytes.ends_with(&lf) {
            bytes.truncate(bytes.len() - 2);
            if bytes.ends_with(&cr) {
                bytes.truncate(bytes.len() - 2);
            }
        }
    } else if bytes.ends_with(b"\n") {
        bytes.truncate(bytes.len() - 1);
        if bytes.ends_with(b"\r") {
            bytes.truncate(bytes.len() - 1);
        }
    }
}

/// BOM first, then a UTF-16 zero-byte heuristic, then UTF-8 validity of the
/// sample; anything else is treated as GB18030 (the Chinese legacy encoding
/// this tool targets). Only the sample is inspected, never the whole file.
fn detect_encoding(sample: &[u8]) -> (&'static Encoding, &'static str) {
    if sample.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (UTF_8, "UTF-8");
    }
    if sample.starts_with(&[0xFF, 0xFE]) {
        return (UTF_16LE, "UTF-16LE");
    }
    if sample.starts_with(&[0xFE, 0xFF]) {
        return (UTF_16BE, "UTF-16BE");
    }
    if sample.len() >= 4 {
        let even = &sample[..sample.len() & !1];
        let zeros_even = even.iter().step_by(2).filter(|&&b| b == 0).count();
        let zeros_odd = even.iter().skip(1).step_by(2).filter(|&&b| b == 0).count();
        let pairs = even.len() / 2;
        if zeros_odd > pairs / 4 && zeros_even == 0 {
            return (UTF_16LE, "UTF-16LE");
        }
        if zeros_even > pairs / 4 && zeros_odd == 0 {
            return (UTF_16BE, "UTF-16BE");
        }
    }
    match std::str::from_utf8(sample) {
        Ok(_) => (UTF_8, "UTF-8"),
        Err(e) if e.error_len().is_none() => (UTF_8, "UTF-8"), // truncated tail
        Err(_) => {
            // Chinese-first: legacy Chinese text decodes cleanly as GB18030.
            // Only when it does not do we ask chardetng for a better guess.
            if !GB18030.decode(sample).2 {
                return (GB18030, "GB18030");
            }
            let mut detector = chardetng::EncodingDetector::new();
            detector.feed(sample, true);
            let guess = detector.guess(None, true);
            if guess == encoding_rs::GBK {
                (GB18030, "GB18030")
            } else {
                (guess, guess.name())
            }
        }
    }
}

fn map_file(file: &File, len: u64) -> io::Result<Option<Mmap>> {
    if len == 0 {
        return Ok(None);
    }
    // SAFETY: same contract as in `Document::open` — read-only mapping, the
    // file is not mutated through it, and it is dropped before replacement.
    Ok(Some(unsafe { Mmap::map(file)? }))
}

/// Create a uniquely named temp file in `dir` (same filesystem as the save
/// target, so the final rename is atomic). Never clobbers an existing file.
fn create_temp_file(dir: &Path) -> io::Result<(PathBuf, File)> {
    for _ in 0..100 {
        let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(".txtlens-save-{}-{}.tmp", std::process::id(), n));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a unique temp file for save",
    ))
}
