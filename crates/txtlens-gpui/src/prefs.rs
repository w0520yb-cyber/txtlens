//! 用户偏好持久化（GPUI 版）：settings.json（深色/字号/行号/快捷键
//! 绑定）与 recent.json（最近文件，上限 20）。都在配置目录
//! TxtLens/ 下，与 egui 版同一路径、同一 JSON 格式，两版互读。
//! JSON 手写扁平解析（逻辑复用 egui 版 prefs/update 的小工具，
//! 本 crate 无 update 模块，故自带一份），不引入 serde。
//!
//! 与 egui 版的两处读入增强（写出格式不变）：绑定数组按 JSON
//! 字符串逐个解析（egui 版按逗号切分，读不出 `Ctrl+,` 这类含
//! 逗号的绑定）；反斜杠绑定兼容 JSON 转义形态。

use std::path::PathBuf;

use crate::keybind::{Action, Binding, Keybindings};

pub const RECENT_LIMIT: usize = 20;

#[derive(Clone, Debug)]
pub struct Settings {
    /// None = 跟随系统（从未手动切换过）。
    pub dark: Option<bool>,
    pub font_size: f32,
    pub show_line_numbers: bool,
    pub keybindings: Keybindings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: None,
            font_size: 14.5,
            show_line_numbers: true,
            keybindings: Keybindings::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentEntry {
    pub path: PathBuf,
    pub opened_unix: u64,
}

/// 平台配置目录（与 egui 版 update::config_dir 同一逻辑）：
/// Windows %APPDATA%，macOS ~/Library/Application Support，
/// 其余 $XDG_CONFIG_HOME 或 ~/.config。
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return Some(PathBuf::from(xdg));
            }
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
    }
}

fn prefs_path(file: &str) -> Option<PathBuf> {
    Some(config_dir()?.join("TxtLens").join(file))
}

fn read_prefs(file: &str) -> Option<String> {
    std::fs::read_to_string(prefs_path(file)?).ok()
}

fn write_prefs(file: &str, text: &str) {
    let Some(path) = prefs_path(file) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, text);
}

// ---- 手写 JSON 小工具（复用 egui 版 update.rs 逻辑）----

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// 解析 JSON 字符串体（不含起始引号），返回解码后的字符串与
/// 消费的字节数（含结束引号）。
fn parse_json_string(s: &str) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut chars = s.char_indices();
    loop {
        let (i, c) = chars.next()?;
        match c {
            '"' => return Some((out, i + 1)),
            '\\' => match chars.next()?.1 {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' => out.push('\u{0008}'),
                'f' => out.push('\u{000C}'),
                'u' => {
                    let hi = read_hex4(&mut chars)?;
                    if (0xD800..0xDC00).contains(&hi) {
                        // 高代理：期待紧跟 \uDC00-\uDFFF 低代理。
                        if chars.next().map(|(_, c)| c) == Some('\\')
                            && chars.next().map(|(_, c)| c) == Some('u')
                        {
                            let lo = read_hex4(&mut chars)?;
                            let c =
                                0x10000 + ((hi - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
                        } else {
                            out.push('\u{FFFD}');
                        }
                    } else {
                        out.push(char::from_u32(hi).unwrap_or('\u{FFFD}'));
                    }
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
}

fn read_hex4(chars: &mut std::str::CharIndices<'_>) -> Option<u32> {
    let mut val = 0u32;
    for _ in 0..4 {
        val = val * 16 + chars.next()?.1.to_digit(16)?;
    }
    Some(val)
}

fn json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut search_from = 0;
    loop {
        let at = json[search_from..].find(&needle)? + search_from;
        let rest = json[at + needle.len()..].trim_start();
        if let Some(rest) = rest.strip_prefix(':') {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix('"') {
                return parse_json_string(rest).map(|(s, _)| s);
            }
            return None;
        }
        search_from = at + needle.len();
    }
}

fn json_u64_field(json: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\"");
    let at = json.find(&needle)? + needle.len();
    let rest = json[at..].trim_start().strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn json_bool_field(json: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    let at = json.find(&needle)? + needle.len();
    let rest = json[at..].trim_start().strip_prefix(':')?.trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn json_f32_field(json: &str, key: &str) -> Option<f32> {
    let needle = format!("\"{key}\"");
    let at = json.find(&needle)? + needle.len();
    let rest = json[at..].trim_start().strip_prefix(':')?.trim_start();
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    num.parse().ok()
}

// ---- settings.json ----

pub fn settings_to_json(s: &Settings) -> String {
    let dark = match s.dark {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    };
    let mut kb = String::new();
    for (i, (action, bindings)) in s.keybindings.overrides().iter().enumerate() {
        if i > 0 {
            kb.push(',');
        }
        let list: Vec<String> = bindings
            .iter()
            .map(|b| format!("\"{}\"", json_escape(&b.to_storage())))
            .collect();
        kb.push_str(&format!("\"{}\":[{}]", action.id(), list.join(",")));
    }
    format!(
        "{{\"dark\":{dark},\"font_size\":{},\"show_line_numbers\":{},\"keybindings\":{{{kb}}}}}",
        s.font_size, s.show_line_numbers
    )
}

/// 提取 `"keybindings":{...}` 对象体（括号配平，跳过字符串内括号）。
fn keybindings_object(json: &str) -> Option<&str> {
    let at = json.find("\"keybindings\"")?;
    let start = json[at..].find('{')? + at;
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    for (i, c) in json[start..].char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&json[start..=start + i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// 解析 `"action":["Ctrl+O",...]` 的字符串数组。逐个按 JSON
/// 字符串解码（绑定本身含逗号/反斜杠也能读）；任一绑定解析
/// 失败则整表放弃（保持默认），与 egui 版行为一致。空数组
/// 返回 Some(空) = 该动作已解绑。
fn binding_list(object: &str, action: Action) -> Option<Vec<Binding>> {
    let needle = format!("\"{}\"", action.id());
    let at = object.find(&needle)? + needle.len();
    let mut rest = object[at..].trim_start().strip_prefix(':')?.trim_start();
    rest = rest.strip_prefix('[')?;
    let mut out = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix(']') {
            let _ = after;
            return Some(out);
        }
        let body = rest.strip_prefix('"')?;
        let (text, consumed) = parse_json_string(body)?;
        out.push(Binding::parse(&text)?);
        rest = body[consumed..].trim_start();
        if let Some(after) = rest.strip_prefix(',') {
            rest = after;
        } else if rest.starts_with(']') {
            return Some(out);
        } else {
            return None;
        }
    }
}

pub fn settings_from_json(json: &str) -> Settings {
    let mut s = Settings {
        dark: json_bool_field(json, "dark"),
        ..Settings::default()
    };
    if let Some(size) = json_f32_field(json, "font_size") {
        if size.is_finite() && size > 0.0 {
            s.font_size = size;
        }
    }
    if let Some(show) = json_bool_field(json, "show_line_numbers") {
        s.show_line_numbers = show;
    }
    if let Some(object) = keybindings_object(json) {
        for action in Action::ALL {
            if let Some(bindings) = binding_list(object, *action) {
                s.keybindings.apply_override(*action, bindings);
            }
        }
    }
    s
}

pub fn load_settings() -> Settings {
    read_prefs("settings.json")
        .map(|text| settings_from_json(&text))
        .unwrap_or_default()
}

pub fn save_settings(s: &Settings) {
    write_prefs("settings.json", &settings_to_json(s));
}

// ---- recent.json ----

pub fn recent_to_json(entries: &[RecentEntry]) -> String {
    let items: Vec<String> = entries
        .iter()
        .map(|e| {
            format!(
                "{{\"path\":\"{}\",\"opened_unix\":{}}}",
                json_escape(&e.path.to_string_lossy()),
                e.opened_unix
            )
        })
        .collect();
    format!("{{\"recent\":[{}]}}", items.join(","))
}

pub fn recent_from_json(json: &str) -> Vec<RecentEntry> {
    // 逐个对象提取 path/opened_unix（我们自己写的扁平结构）。
    let mut out = Vec::new();
    let mut rest = json;
    while let Some(at) = rest.find("\"path\"") {
        let slice = &rest[at..];
        let Some(path) = json_string_field(slice, "path") else {
            break;
        };
        let opened = json_u64_field(slice, "opened_unix").unwrap_or(0);
        out.push(RecentEntry {
            path: PathBuf::from(path),
            opened_unix: opened,
        });
        // 前进到本条 path 值之后，避免重复命中。
        let advance = slice.find("\"opened_unix\"").unwrap_or(slice.len());
        rest = &slice[advance.min(slice.len())..];
        if out.len() >= RECENT_LIMIT {
            break;
        }
    }
    out
}

/// 记录一次打开：去重（同路径移到最前）、上限 20、最新在前。
pub fn push_recent(entries: &mut Vec<RecentEntry>, path: PathBuf, opened_unix: u64) {
    entries.retain(|e| e.path != path);
    entries.insert(0, RecentEntry { path, opened_unix });
    entries.truncate(RECENT_LIMIT);
}

pub fn load_recent() -> Vec<RecentEntry> {
    read_prefs("recent.json")
        .map(|text| recent_from_json(&text))
        .unwrap_or_default()
}

pub fn save_recent(entries: &[RecentEntry]) {
    write_prefs("recent.json", &recent_to_json(entries));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keybind::Action;

    #[test]
    fn settings_roundtrip_with_keybindings() {
        let mut s = Settings {
            dark: Some(true),
            font_size: 16.0,
            show_line_numbers: false,
            keybindings: Keybindings::default(),
        };
        s.keybindings
            .set_binding(Action::Find, Binding::parse("Ctrl+Shift+F").unwrap(), true)
            .unwrap();
        let json = settings_to_json(&s);
        // 与 egui 版写出的格式逐字一致（互读前提）。
        assert_eq!(
            json,
            "{\"dark\":true,\"font_size\":16,\"show_line_numbers\":false,\
             \"keybindings\":{\"find\":[\"Ctrl+Shift+F\"]}}"
        );
        let back = settings_from_json(&json);
        assert_eq!(back.dark, Some(true));
        assert_eq!(back.font_size, 16.0);
        assert!(!back.show_line_numbers);
        assert_eq!(
            back.keybindings.bindings(Action::Find),
            [Binding::parse("Ctrl+Shift+F").unwrap()].as_slice()
        );
        // 未改动的动作保持默认。
        assert_eq!(
            back.keybindings.bindings(Action::Open),
            [Binding::parse("Ctrl+O").unwrap()].as_slice()
        );
    }

    #[test]
    fn settings_reads_egui_written_json() {
        // egui 版写出的样本：多绑定、空数组（解绑）、Plus 键。
        let json = "{\"dark\":null,\"font_size\":14.5,\"show_line_numbers\":true,\
                    \"keybindings\":{\"redo\":[\"Ctrl+Y\",\"Ctrl+Shift+Z\"],\
                    \"find\":[],\"zoom_in\":[\"Ctrl+Plus\"]}}";
        let s = settings_from_json(json);
        assert_eq!(s.dark, None);
        assert_eq!(s.font_size, 14.5);
        assert!(s.show_line_numbers);
        assert_eq!(s.keybindings.bindings(Action::Redo).len(), 2);
        assert!(s.keybindings.bindings(Action::Find).is_empty());
        assert_eq!(
            s.keybindings.action_for(&Binding::parse("Ctrl++").unwrap()),
            Some(Action::ZoomIn)
        );
        // 含逗号/反斜杠的绑定也能读回（写出格式与 egui 相同）。
        let mut s2 = Settings::default();
        s2.keybindings
            .set_binding(Action::Find, Binding::parse("Ctrl+,").unwrap(), true)
            .unwrap();
        let back = settings_from_json(&settings_to_json(&s2));
        assert_eq!(
            back.keybindings.bindings(Action::Find),
            [Binding::parse("Ctrl+,").unwrap()].as_slice()
        );
    }

    #[test]
    fn settings_defaults_on_garbage() {
        let s = settings_from_json("not json");
        assert_eq!(s.dark, None);
        assert_eq!(s.font_size, 14.5);
        assert!(s.show_line_numbers);
        assert!(s.keybindings.overrides().is_empty());
        // 非法字号不采纳。
        assert_eq!(settings_from_json("{\"font_size\":-3}").font_size, 14.5);
    }

    #[test]
    fn recent_dedup_limit_and_roundtrip() {
        let mut entries = Vec::new();
        for i in 0..25 {
            push_recent(&mut entries, PathBuf::from(format!("/tmp/f{i}.log")), i);
        }
        assert_eq!(entries.len(), RECENT_LIMIT);
        assert_eq!(entries[0].path, PathBuf::from("/tmp/f24.log"));
        // 重开旧文件移到最前不重复。
        push_recent(&mut entries, PathBuf::from("/tmp/f10.log"), 999);
        assert_eq!(entries.len(), RECENT_LIMIT);
        assert_eq!(entries[0].path, PathBuf::from("/tmp/f10.log"));
        assert_eq!(entries[0].opened_unix, 999);
        assert_eq!(
            entries
                .iter()
                .filter(|e| e.path.ends_with("f10.log"))
                .count(),
            1
        );
        // 往返。
        assert_eq!(recent_from_json(&recent_to_json(&entries)), entries);
    }

    #[test]
    fn recent_windows_path_escaping() {
        // Windows 路径反斜杠转义往返，且写出的是 JSON 转义形态。
        let win = vec![RecentEntry {
            path: PathBuf::from(r"C:\Users\a\日志.log"),
            opened_unix: 42,
        }];
        let json = recent_to_json(&win);
        assert_eq!(
            json,
            "{\"recent\":[{\"path\":\"C:\\\\Users\\\\a\\\\日志.log\",\"opened_unix\":42}]}"
        );
        assert_eq!(recent_from_json(&json), win);
        // 引号与空格路径。
        let quoted = vec![RecentEntry {
            path: PathBuf::from(r#"C:\my "logs"\a b.log"#),
            opened_unix: 7,
        }];
        assert_eq!(recent_from_json(&recent_to_json(&quoted)), quoted);
        assert!(recent_from_json("garbage").is_empty());
    }
}
