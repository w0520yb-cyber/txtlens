use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use txtlens_core::{Document, SaveEncoding};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("txtlens-enc-test-{}-{}", std::process::id(), n));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn temp_file_in(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

// "中文日志\n第二行\n" 的 GBK 字节。
const GBK_TEXT: &[u8] = b"\xd6\xd0\xce\xc4\xc8\xd5\xd6\xbe\n\xb5\xda\xb6\xfe\xd0\xd0\n";

#[test]
fn gbk_to_utf8_save_as() {
    let dir = temp_dir();
    let path = temp_file_in(&dir, "in.log", GBK_TEXT);
    let doc = Document::open(&path).unwrap();
    assert_eq!(doc.encoding_name(), "GB18030");
    let out = dir.join("out.log");
    doc.save_as_with_encoding(&out, SaveEncoding::Utf8).unwrap();
    assert_eq!(fs::read(&out).unwrap(), "中文日志\n第二行\n".as_bytes());
    // 原文件不动。
    assert_eq!(fs::read(&path).unwrap(), GBK_TEXT);
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn utf8_to_gb18030_and_utf16le() {
    let dir = temp_dir();
    let path = temp_file_in(&dir, "in.txt", "中文日志\n".as_bytes());
    let doc = Document::open(&path).unwrap();

    let out_gb = dir.join("out-gb.txt");
    doc.save_as_with_encoding(&out_gb, SaveEncoding::Gb18030)
        .unwrap();
    assert_eq!(
        fs::read(&out_gb).unwrap(),
        b"\xd6\xd0\xce\xc4\xc8\xd5\xd6\xbe\n"
    );

    let out_16 = dir.join("out-16.txt");
    doc.save_as_with_encoding(&out_16, SaveEncoding::Utf16Le)
        .unwrap();
    let bytes = fs::read(&out_16).unwrap();
    assert_eq!(&bytes[..2], &[0xFF, 0xFE], "UTF-16LE 应带 BOM");
    let reopened = Document::open(&out_16).unwrap();
    assert_eq!(reopened.encoding_name(), "UTF-16LE");
    assert_eq!(reopened.line_text(0).as_deref(), Some("中文日志"));
    drop(reopened);
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn utf16le_to_utf8_strips_bom_and_keeps_edits() {
    let dir = temp_dir();
    let mut bytes = vec![0xFF, 0xFE];
    for u in "你好 world\n".encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let path = temp_file_in(&dir, "in.txt", &bytes);
    let mut doc = Document::open(&path).unwrap();
    assert_eq!(doc.encoding_name(), "UTF-16LE");
    // 编辑后再转码：插入位置是原编码字节偏移，0 处插 ">>"。
    doc.insert(2, ">>").unwrap();
    let out = dir.join("out.txt");
    doc.save_as_with_encoding(&out, SaveEncoding::Utf8).unwrap();
    assert_eq!(fs::read(&out).unwrap(), ">>你好 world\n".as_bytes());
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn same_encoding_preserves_bytes_exactly() {
    let dir = temp_dir();
    // UTF-8 BOM 文件另存为 UTF-8 应原样保留 BOM。
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice("标题\n".as_bytes());
    let path = temp_file_in(&dir, "in.txt", &bytes);
    let doc = Document::open(&path).unwrap();
    let out = dir.join("out.txt");
    doc.save_as_with_encoding(&out, SaveEncoding::Utf8).unwrap();
    assert_eq!(fs::read(&out).unwrap(), bytes);
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn convert_refuses_original_path() {
    let dir = temp_dir();
    let path = temp_file_in(&dir, "in.log", GBK_TEXT);
    let doc = Document::open(&path).unwrap();
    assert!(doc
        .save_as_with_encoding(&path, SaveEncoding::Utf8)
        .is_err());
    assert_eq!(fs::read(&path).unwrap(), GBK_TEXT);
    drop(doc);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn save_encoding_names() {
    assert_eq!(SaveEncoding::Utf8.name(), "UTF-8");
    assert_eq!(SaveEncoding::Gb18030.name(), "GB18030");
    assert_eq!(SaveEncoding::Utf16Le.name(), "UTF-16LE");
}
