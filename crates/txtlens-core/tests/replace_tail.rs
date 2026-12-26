use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use txtlens_core::{Document, RefreshOutcome};

fn temp(name: &str, content: &[u8]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("txtlens-core-test-{name}"));
    std::fs::write(&path, content).unwrap();
    path
}

fn append(path: &PathBuf, content: &[u8]) {
    let mut f = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    f.write_all(content).unwrap();
}

#[test]
fn replace_all_single_undo_and_count() {
    let path = temp("replace-all.txt", b"ERROR a\nok ERROR\nERRORERROR\n");
    let mut doc = Document::open(&path).unwrap();
    let n = doc
        .replace_all("ERROR", "WARN", 100, &AtomicBool::new(false), &|_| {})
        .unwrap();
    assert_eq!(n, Some(4));
    assert_eq!(doc.line_text(0).unwrap(), "WARN a");
    assert_eq!(doc.line_text(2).unwrap(), "WARNWARN");
    assert!(doc.is_dirty());
    // 一次 undo 全部还原。
    assert!(doc.undo());
    assert_eq!(doc.line_text(0).unwrap(), "ERROR a");
    assert!(!doc.is_dirty());
    assert!(doc.redo());
    assert_eq!(doc.line_text(1).unwrap(), "ok WARN");
    std::fs::remove_file(path).ok();
}

#[test]
fn replace_all_limit_and_cancel_leave_doc_untouched() {
    let path = temp("replace-limit.txt", b"x x x x x\n");
    let mut doc = Document::open(&path).unwrap();
    let err = doc.replace_all("x", "y", 3, &AtomicBool::new(false), &|_| {});
    assert!(err.is_err());
    assert_eq!(doc.line_text(0).unwrap(), "x x x x x");
    assert!(!doc.is_dirty());
    let cancelled = doc
        .replace_all("x", "y", 100, &AtomicBool::new(true), &|_| {})
        .unwrap();
    assert_eq!(cancelled, None);
    assert!(!doc.is_dirty());
    // 替换串含查找串不无限循环。
    let n = doc
        .replace_all("x", "xx", 100, &AtomicBool::new(false), &|_| {})
        .unwrap();
    assert_eq!(n, Some(5));
    assert_eq!(doc.line_text(0).unwrap(), "xx xx xx xx xx");
    std::fs::remove_file(path).ok();
}

#[test]
fn replace_range_single_edit() {
    let path = temp("replace-range.txt", "你好世界\n".as_bytes());
    let mut doc = Document::open(&path).unwrap();
    let from = doc.byte_offset(0, 2).unwrap();
    let to = doc.byte_offset(0, 4).unwrap();
    doc.replace_range(from..to, "TxtLens").unwrap();
    assert_eq!(doc.line_text(0).unwrap(), "你好TxtLens");
    assert!(doc.undo());
    assert_eq!(doc.line_text(0).unwrap(), "你好世界");
    std::fs::remove_file(path).ok();
}

#[test]
fn refresh_appended_incremental_index() {
    // 旧文件无尾换行：追加续写同一行 + 新行。
    let path = temp("tail-append.log", b"line1\nline2-part");
    let mut doc = Document::open(&path).unwrap();
    assert_eq!(doc.line_count(), 2);
    assert_eq!(
        doc.refresh_from_disk(false).unwrap(),
        RefreshOutcome::Unchanged
    );
    append(&path, b"-rest\nline3\nline4");
    match doc.refresh_from_disk(false).unwrap() {
        RefreshOutcome::Appended { added_bytes } => assert!(added_bytes > 0),
        other => panic!("expected Appended, got {other:?}"),
    }
    assert_eq!(doc.line_count(), 4);
    assert_eq!(doc.line_text(1).unwrap(), "line2-part-rest");
    assert_eq!(doc.line_text(3).unwrap(), "line4");
    assert!(!doc.is_dirty());
    std::fs::remove_file(path).ok();
}

#[test]
fn refresh_appended_after_trailing_newline_and_many_lines() {
    let mut content = String::new();
    for i in 0..3000 {
        content.push_str(&format!("row{i}\n"));
    }
    let path = temp("tail-many.log", content.as_bytes());
    let mut doc = Document::open(&path).unwrap();
    assert_eq!(doc.line_count(), 3000);
    let mut more = String::new();
    for i in 3000..5500 {
        more.push_str(&format!("row{i}\n"));
    }
    append(&path, more.as_bytes());
    assert!(matches!(
        doc.refresh_from_disk(false).unwrap(),
        RefreshOutcome::Appended { .. }
    ));
    assert_eq!(doc.line_count(), 5500);
    assert_eq!(doc.line_text(3000).unwrap(), "row3000");
    assert_eq!(doc.line_text(5499).unwrap(), "row5499");
    // 跨检查点定位正确。
    assert_eq!(doc.line_text(4096).unwrap(), "row4096");
    std::fs::remove_file(path).ok();
}

#[test]
fn refresh_truncate_and_rotate_reload_dirty_untouched() {
    let path = temp("tail-rotate.log", b"aaaa\nbbbb\ncccc\n");
    let mut doc = Document::open(&path).unwrap();
    // Windows 不能截断仍被 mmap 的文件，截断/轮转重载只在 Unix 模拟；
    // 下面的 dirty 不覆盖在所有平台都测。
    #[cfg(not(windows))]
    {
        // 截断 -> 重载。
        std::fs::write(&path, b"only\n").unwrap();
        assert_eq!(
            doc.refresh_from_disk(false).unwrap(),
            RefreshOutcome::Reloaded
        );
        assert_eq!(doc.line_count(), 1);
        assert_eq!(doc.line_text(0).unwrap(), "only");
        // 轮转成更大的不同文件：尾样本不一致 -> 重载而非误追加。
        std::fs::write(&path, b"completely different and longer content\nsecond\n").unwrap();
        assert_eq!(
            doc.refresh_from_disk(false).unwrap(),
            RefreshOutcome::Reloaded
        );
        assert_eq!(
            doc.line_text(0).unwrap(),
            "completely different and longer content"
        );
    }
    // dirty 时绝不覆盖。
    doc.insert(doc.byte_len(), "EDIT").unwrap();
    append(&path, b"more\n");
    assert_eq!(
        doc.refresh_from_disk(false).unwrap(),
        RefreshOutcome::Unchanged
    );
    assert!(doc.is_dirty());
    std::fs::remove_file(path).ok();
}
