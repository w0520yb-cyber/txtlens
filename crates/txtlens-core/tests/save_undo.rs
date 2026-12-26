use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use txtlens_core::Document;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("txtlens-save-test-{}-{}", std::process::id(), n));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn temp_file_in(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn dir_entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn save_in_place_and_continue_editing() {
    let dir = temp_dir();
    let path = temp_file_in(&dir, "note.txt", b"hello world\nsecond\n");
    let mut doc = Document::open(&path).unwrap();
    doc.insert(5, " big").unwrap();
    assert!(doc.is_dirty());
    doc.save().unwrap();
    assert!(!doc.is_dirty());
    assert_eq!(fs::read(&path).unwrap(), b"hello big world\nsecond\n");
    assert_eq!(doc.line_text(0).as_deref(), Some("hello big world"));
    // No temp file left behind.
    assert_eq!(dir_entries(&dir), vec!["note.txt".to_string()]);

    // Continue editing after save and save again.
    doc.delete(0..6).unwrap();
    assert!(doc.is_dirty());
    doc.save().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"big world\nsecond\n");
    assert_eq!(doc.line_count(), 2);
    assert_eq!(dir_entries(&dir), vec!["note.txt".to_string()]);
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn save_empty_and_delete_all() {
    let dir = temp_dir();
    let path = temp_file_in(&dir, "empty.txt", b"");
    let mut doc = Document::open(&path).unwrap();
    doc.insert(0, "第一行\n").unwrap();
    doc.save().unwrap();
    assert_eq!(fs::read(&path).unwrap(), "第一行\n".as_bytes());
    assert_eq!(doc.line_count(), 1);

    let len = doc.byte_len();
    doc.delete(0..len).unwrap();
    doc.save().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"");
    assert_eq!(doc.line_count(), 0);
    assert!(!doc.is_dirty());
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn save_gbk_keeps_encoding() {
    let dir = temp_dir();
    // "中文\n" in GBK
    let path = temp_file_in(&dir, "gbk.txt", &[0xD6, 0xD0, 0xCE, 0xC4, b'\n']);
    let mut doc = Document::open(&path).unwrap();
    doc.insert(4, "日志").unwrap();
    doc.save().unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        vec![0xD6, 0xD0, 0xCE, 0xC4, 0xC8, 0xD5, 0xD6, 0xBE, b'\n']
    );
    assert_eq!(doc.encoding_name(), "GB18030");
    assert_eq!(doc.line_text(0).as_deref(), Some("中文日志"));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

// Windows 不能删除/替换仍被 mmap 的文件，无法用「文件被换成目录」
// 模拟 rename 失败；该失败路径在 Unix 上覆盖。
#[cfg(not(windows))]
#[test]
fn save_failure_keeps_document_and_cleans_temp() {
    let dir = temp_dir();
    let path = temp_file_in(&dir, "note.txt", b"original\n");
    let mut doc = Document::open(&path).unwrap();
    doc.insert(0, "edited ").unwrap();

    // Replace the file with a directory: rename onto it must fail, and the
    // document must stay usable with its edits intact.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(doc.save().is_err());
    assert!(path.is_dir());
    assert!(doc.is_dirty());
    assert_eq!(doc.line_text(0).as_deref(), Some("edited original"));
    // Only the directory remains; no temp file leaked.
    assert_eq!(dir_entries(&dir), vec!["note.txt".to_string()]);
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn undo_redo_round_trip() {
    let dir = temp_dir();
    let path = temp_file_in(&dir, "note.txt", b"hello world\n");
    let mut doc = Document::open(&path).unwrap();
    assert!(!doc.can_undo());
    assert!(!doc.undo());

    doc.insert(5, " big").unwrap();
    doc.delete(0..6).unwrap();
    assert_eq!(doc.line_text(0).as_deref(), Some("big world"));
    assert!(doc.can_undo());

    assert!(doc.undo());
    assert_eq!(doc.line_text(0).as_deref(), Some("hello big world"));
    assert!(doc.undo());
    assert_eq!(doc.line_text(0).as_deref(), Some("hello world"));
    assert!(!doc.can_undo());
    assert!(!doc.undo());

    assert!(doc.can_redo());
    assert!(doc.redo());
    assert_eq!(doc.line_text(0).as_deref(), Some("hello big world"));
    assert!(doc.redo());
    assert_eq!(doc.line_text(0).as_deref(), Some("big world"));
    assert!(!doc.can_redo());
    assert!(!doc.redo());
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn new_edit_clears_redo() {
    let dir = temp_dir();
    let path = temp_file_in(&dir, "note.txt", b"abc\n");
    let mut doc = Document::open(&path).unwrap();
    doc.insert(3, "d").unwrap();
    assert!(doc.undo());
    assert!(doc.can_redo());
    doc.insert(3, "X").unwrap();
    assert!(!doc.can_redo());
    assert!(!doc.redo());
    assert_eq!(doc.line_text(0).as_deref(), Some("abcX"));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn dirty_tracks_save_point() {
    let dir = temp_dir();
    let path = temp_file_in(&dir, "note.txt", b"abc\n");
    let mut doc = Document::open(&path).unwrap();
    assert!(!doc.is_dirty());

    doc.insert(3, "d").unwrap();
    assert!(doc.is_dirty());
    // Undo back to the opened/saved state: clean again.
    assert!(doc.undo());
    assert!(!doc.is_dirty());
    // Redo away from save point: dirty.
    assert!(doc.redo());
    assert!(doc.is_dirty());
    // Save: clean. History is cleared by save (documented tradeoff).
    doc.save().unwrap();
    assert!(!doc.is_dirty());
    assert!(!doc.can_undo());

    // Branching after undo must not be mistaken for the saved state.
    doc.insert(4, "e").unwrap();
    assert!(doc.is_dirty());
    assert!(doc.undo());
    assert!(!doc.is_dirty());
    doc.insert(4, "Z").unwrap();
    assert!(doc.is_dirty());
    assert_eq!(doc.line_text(0).as_deref(), Some("abcdZ"));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sparse_index_line_access_and_search() {
    let dir = temp_dir();
    let mut content = String::new();
    for i in 0..5000 {
        content.push_str(&format!("line {i}\n"));
    }
    let path = temp_file_in(&dir, "many.txt", content.as_bytes());
    let mut doc = Document::open(&path).unwrap();
    assert_eq!(doc.line_count(), 5000);
    for n in [0usize, 1, 1023, 1024, 1025, 2048, 4999] {
        assert_eq!(
            doc.line_text(n).as_deref(),
            Some(format!("line {n}").as_str()),
            "line {n}"
        );
    }
    assert_eq!(doc.line_text(5000), None);
    let hits = doc.search("line 4999", 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 4999);

    // Edit shifts lines across checkpoint boundaries.
    doc.insert(0, "header\n").unwrap();
    assert_eq!(doc.line_count(), 5001);
    assert_eq!(doc.line_text(0).as_deref(), Some("header"));
    assert_eq!(doc.line_text(1024).as_deref(), Some("line 1023"));
    assert_eq!(doc.line_text(5000).as_deref(), Some("line 4999"));
    assert!(doc.undo());
    assert_eq!(doc.line_text(1024).as_deref(), Some("line 1024"));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}
