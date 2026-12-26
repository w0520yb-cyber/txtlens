use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use txtlens_core::Document;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_file(bytes: &[u8]) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "txtlens-core-test-{}-{}.txt",
        std::process::id(),
        n
    ));
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn empty_file() {
    let path = temp_file(b"");
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.file_size(), 0);
    assert_eq!(doc.line_count(), 0);
    assert_eq!(doc.line_text(0), None);
    assert!(doc.search("x", 10).is_empty());
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn crlf_and_no_trailing_newline() {
    let path = temp_file(b"alpha\r\nbeta\r\ngamma");
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.encoding_name(), "UTF-8");
    assert_eq!(doc.line_count(), 3);
    assert_eq!(doc.line_text(0).as_deref(), Some("alpha"));
    assert_eq!(doc.line_text(1).as_deref(), Some("beta"));
    assert_eq!(doc.line_text(2).as_deref(), Some("gamma"));
    assert_eq!(doc.line_text(3), None);
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn trailing_newline_does_not_add_line() {
    let path = temp_file("第一行\n第二行\n".as_bytes());
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.line_count(), 2);
    assert_eq!(doc.line_text(1).as_deref(), Some("第二行"));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn gbk_chinese_decodes_as_gb18030() {
    // "中文日志 ERROR 出错了\n第二行" in GBK
    let mut bytes = vec![
        0xD6, 0xD0, 0xCE, 0xC4, 0xC8, 0xD5, 0xD6, 0xBE, b' ', b'E', b'R', b'R', b'O', b'R', b' ',
        0xB3, 0xF6, 0xB4, 0xED, 0xC1, 0xCB, b'\n', 0xB5, 0xDA, 0xB6, 0xFE, 0xD0, 0xD0,
    ];
    let path = temp_file(&bytes);
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.encoding_name(), "GB18030");
    assert_eq!(doc.line_count(), 2);
    assert_eq!(doc.line_text(0).as_deref(), Some("中文日志 ERROR 出错了"));
    assert_eq!(doc.line_text(1).as_deref(), Some("第二行"));
    let hits = doc.search("出错", 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 0);
    bytes.clear();
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn utf16le_bom() {
    let text = "你好\r\nworld";
    let mut bytes = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let path = temp_file(&bytes);
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.encoding_name(), "UTF-16LE");
    assert_eq!(doc.line_count(), 2);
    assert_eq!(doc.line_text(0).as_deref(), Some("你好"));
    assert_eq!(doc.line_text(1).as_deref(), Some("world"));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn search_hits_and_limit() {
    let path = temp_file(b"ERROR one\nok\nERROR two ERROR\nlast ERROR");
    let doc = Document::open(&path).unwrap();
    let hits = doc.search("ERROR", 10);
    assert_eq!(hits.len(), 4);
    assert_eq!((hits[0].line, hits[0].byte_offset), (0, 0));
    assert_eq!(hits[1].line, 2);
    assert_eq!(hits[3].line, 3);
    // byte_offset must point at the needle in the original bytes
    let raw = fs::read(&path).unwrap();
    for h in &hits {
        assert_eq!(&raw[h.byte_offset..h.byte_offset + 5], b"ERROR");
    }
    assert_eq!(doc.search("ERROR", 2).len(), 2);
    assert!(doc.search("", 10).is_empty());
    assert!(doc.search("ERROR", 0).is_empty());
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn edit_insert_delete_save_as_keeps_original() {
    let path = temp_file(b"hello world\nsecond line\n");
    let mut doc = Document::open(&path).unwrap();
    doc.insert(5, " big").unwrap();
    assert_eq!(doc.line_text(0).as_deref(), Some("hello big world"));
    // delete "second " (starts after first line: "hello big world\n" = 16 bytes)
    doc.delete(16..23).unwrap();
    assert_eq!(doc.line_text(1).as_deref(), Some("line"));
    assert_eq!(doc.line_count(), 2);
    assert!(doc.is_dirty());

    let out = temp_file(b"placeholder");
    doc.save_as(&out).unwrap();
    assert_eq!(fs::read(&out).unwrap(), b"hello big world\nline\n");
    // original untouched
    assert_eq!(fs::read(&path).unwrap(), b"hello world\nsecond line\n");
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
    fs::remove_file(out).unwrap();
}

#[test]
fn edit_gbk_save_keeps_encoding() {
    // "中文\n" in GBK
    let path = temp_file(&[0xD6, 0xD0, 0xCE, 0xC4, b'\n']);
    let mut doc = Document::open(&path).unwrap();
    assert_eq!(doc.encoding_name(), "GB18030");
    doc.insert(4, "日志").unwrap();
    let out = temp_file(b"x");
    doc.save_as(&out).unwrap();
    // 中文日志\n in GBK
    assert_eq!(
        fs::read(&out).unwrap(),
        vec![0xD6, 0xD0, 0xCE, 0xC4, 0xC8, 0xD5, 0xD6, 0xBE, b'\n']
    );
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
    fs::remove_file(out).unwrap();
}

#[test]
fn edit_out_of_bounds_errors() {
    let path = temp_file(b"abc");
    let mut doc = Document::open(&path).unwrap();
    assert!(doc.insert(99, "x").is_err());
    assert!(doc.delete(2..99).is_err());
    let (start, end) = (3usize, 1usize);
    assert!(doc.delete(start..end).is_err());
    // append at end is allowed
    doc.insert(3, "d").unwrap();
    assert_eq!(doc.line_text(0).as_deref(), Some("abcd"));
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}

#[test]
fn search_after_edit() {
    let path = temp_file(b"foo\nbar\n");
    let mut doc = Document::open(&path).unwrap();
    doc.insert(0, "ERROR first\n").unwrap();
    let hits = doc.search("ERROR", 10);
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].line, hits[0].byte_offset), (0, 0));
    assert_eq!(doc.line_count(), 3);
    // Windows 不能删除仍被 mmap 的文件，先释放 Document。
    drop(doc);
    fs::remove_file(path).unwrap();
}
