use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use txtlens_core::Document;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_file(bytes: &[u8]) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "txtlens-position-test-{}-{}.txt",
        std::process::id(),
        n
    ));
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn byte_offset_utf8_and_clamp() {
    // "中文日志\r\n第二行x" — line 0 is 12 bytes + CRLF, line 1 starts at 14.
    let path = temp_file("中文日志\r\n第二行x".as_bytes());
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.byte_offset(0, 0), Some(0));
    assert_eq!(doc.byte_offset(0, 2), Some(6));
    assert_eq!(doc.byte_offset(0, 4), Some(12));
    // Clamped to line end, excluding the CRLF terminator.
    assert_eq!(doc.byte_offset(0, 99), Some(12));
    assert_eq!(doc.byte_offset(1, 0), Some(14));
    assert_eq!(doc.byte_offset(1, 3), Some(23));
    assert_eq!(doc.byte_offset(1, 99), Some(24));
    assert_eq!(doc.byte_offset(2, 0), None);
    // Round trip.
    assert_eq!(doc.line_col_of_offset(6), (0, 2));
    assert_eq!(doc.line_col_of_offset(14), (1, 0));
    assert_eq!(doc.line_col_of_offset(23), (1, 3));
    // Inside the CRLF terminator clamps to the line's char count.
    assert_eq!(doc.line_col_of_offset(13), (0, 4));
    // Past EOF clamps to the end of the last line.
    assert_eq!(doc.line_col_of_offset(9999), (1, 4));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn byte_offset_gbk_roundtrip() {
    // "中文日志\n第二行x" in GBK: 4 chars * 2 bytes, \n, 3 chars * 2 bytes + 'x'.
    let bytes: &[u8] = &[
        0xD6, 0xD0, 0xCE, 0xC4, 0xC8, 0xD5, 0xD6, 0xBE, b'\n', 0xB5, 0xDA, 0xB6, 0xFE, 0xD0, 0xD0,
        b'x',
    ];
    let path = temp_file(bytes);
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.encoding_name(), "GB18030");
    assert_eq!(doc.byte_offset(0, 2), Some(4));
    assert_eq!(doc.byte_offset(0, 99), Some(8));
    assert_eq!(doc.byte_offset(1, 0), Some(9));
    assert_eq!(doc.byte_offset(1, 3), Some(15));
    assert_eq!(doc.byte_offset(1, 99), Some(16));
    assert_eq!(doc.line_col_of_offset(4), (0, 2));
    // Mid-character offset rounds down to that character's column.
    assert_eq!(doc.line_col_of_offset(5), (0, 2));
    assert_eq!(doc.line_col_of_offset(9), (1, 0));
    assert_eq!(doc.line_col_of_offset(16), (1, 4));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn byte_offset_utf16le_bom_roundtrip() {
    // BOM + "中文\nab" in UTF-16LE: 2 + 4 + 2 + 4 = 12 bytes.
    let mut bytes = vec![0xFF, 0xFE];
    for unit in "中文\nab".encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let path = temp_file(&bytes);
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.encoding_name(), "UTF-16LE");
    // Column 0 of line 0 is after the BOM, matching line_text.
    assert_eq!(doc.byte_offset(0, 0), Some(2));
    assert_eq!(doc.byte_offset(0, 1), Some(4));
    assert_eq!(doc.byte_offset(0, 99), Some(6));
    assert_eq!(doc.byte_offset(1, 0), Some(8));
    assert_eq!(doc.byte_offset(1, 99), Some(12));
    // Offsets inside the BOM or mid-code-unit round down.
    assert_eq!(doc.line_col_of_offset(0), (0, 0));
    assert_eq!(doc.line_col_of_offset(3), (0, 0));
    assert_eq!(doc.line_col_of_offset(4), (0, 1));
    assert_eq!(doc.line_col_of_offset(8), (1, 0));
    assert_eq!(doc.line_col_of_offset(12), (1, 2));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn byte_offset_utf8_bom_and_empty_doc() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice("中文".as_bytes());
    let path = temp_file(&bytes);
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.byte_offset(0, 0), Some(3));
    assert_eq!(doc.byte_offset(0, 1), Some(6));
    assert_eq!(doc.line_col_of_offset(0), (0, 0));
    assert_eq!(doc.line_col_of_offset(3), (0, 0));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();

    let path = temp_file(b"");
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.byte_offset(0, 0), None);
    assert_eq!(doc.line_col_of_offset(0), (0, 0));
    assert_eq!(doc.line_col_of_offset(100), (0, 0));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn byte_offset_reflects_edits() {
    let path = temp_file("第一行\n第二行".as_bytes());
    let mut doc = Document::open(&path).unwrap();
    doc.insert(0, "新").unwrap();
    // Line 0 is now "新第一行" (4 chars, 12 bytes), line 1 starts at 13.
    assert_eq!(doc.byte_offset(0, 1), Some(3));
    assert_eq!(doc.byte_offset(1, 0), Some(13));
    assert_eq!(doc.line_col_of_offset(13), (1, 0));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

fn big_log() -> Vec<u8> {
    // ~3000 lines, > 64 KiB so search scans several chunks.
    let mut text = String::new();
    for i in 0..3000 {
        text.push_str(&format!("2026-12-24 INFO line {i} 订单状态正常 padding\n"));
    }
    text.push_str("2026-12-24 ERROR 出错了\n");
    text.into_bytes()
}

#[test]
fn search_cancellable_matches_search_and_reports_progress() {
    let path = temp_file(&big_log());
    let doc = Document::open(&path).unwrap();
    let cancel = AtomicBool::new(false);
    let progress_log = RefCell::new(Vec::new());
    let hits = doc
        .search_cancellable("订单状态", 50, &cancel, &|pct| {
            progress_log.borrow_mut().push(pct);
        })
        .expect("not cancelled");
    assert_eq!(hits, doc.search("订单状态", 50));
    assert_eq!(hits.len(), 50);

    // Full scan (limit not hit) ends at 100, monotonic non-decreasing.
    progress_log.borrow_mut().clear();
    let hits = doc
        .search_cancellable("ERROR", 10, &cancel, &|pct| {
            progress_log.borrow_mut().push(pct);
        })
        .expect("not cancelled");
    assert_eq!(hits.len(), 1);
    let log = progress_log.borrow();
    assert_eq!(log.last(), Some(&100));
    assert!(log.windows(2).all(|w| w[0] <= w[1]), "progress: {log:?}");
    assert!(log.iter().all(|&p| p <= 100));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn search_cancellable_returns_none_when_cancelled() {
    let path = temp_file(&big_log());
    let doc = Document::open(&path).unwrap();

    // Cancelled before starting.
    let cancel = AtomicBool::new(true);
    assert_eq!(doc.search_cancellable("ERROR", 10, &cancel, &|_| {}), None);

    // Cancelled from inside the progress callback mid-scan.
    let cancel = AtomicBool::new(false);
    let result = doc.search_cancellable("不存在的词", 10, &cancel, &|pct| {
        if pct > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(result, None);
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}
