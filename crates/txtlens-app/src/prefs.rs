//! 用户偏好持久化：settings.json（深色/字号/行号/快捷键绑定）与
//! recent.json（最近文件，上限 20）。都在配置目录 TxtLens/ 下，
//! 与 update-state.json 同级。JSON 手写扁平解析（复用 update 的小工具），
//! 不引入 serde。

use std::path::PathBuf;

use crate::keybind::{Action, Binding, Keybindings};
use crate::update::{config_dir, json_bool_field, json_escape, json_string_field, json_u64_field};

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

/// 解析 `"action":["Ctrl+O",...]` 的字符串数组。
fn binding_list(object: &str, action: Action) -> Option<Vec<Binding>> {
    let needle = format!("\"{}\"", action.id());
    let at = object.find(&needle)? + needle.len();
    let rest = object[at..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('[')?;
    let end = rest.find(']')?;
    let mut out = Vec::new();
    for part in rest[..end].split(',') {
        let part = part.trim().trim_matches('"');
        if part.is_empty() {
            continue;
        }
        out.push(Binding::parse(part)?);
    }
    Some(out)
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
        let back = settings_from_json(&json);
        assert_eq!(back.dark, Some(true));
        assert_eq!(back.font_size, 16.0);
        assert!(!back.show_line_numbers);
        // 显示形式随平台：macOS 为 Cmd、其余为 Ctrl；序列化恒为 Ctrl。
        let cmd = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        assert_eq!(
            back.keybindings.primary_display(Action::Find),
            format!("{cmd}+Shift+F")
        );
        // 未改动的动作保持默认。
        assert_eq!(
            back.keybindings.primary_display(Action::Open),
            format!("{cmd}+O")
        );
    }

    #[test]
    fn settings_defaults_on_garbage() {
        let s = settings_from_json("not json");
        assert_eq!(s.dark, None);
        assert_eq!(s.font_size, 14.5);
        assert!(s.show_line_numbers);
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
        // Windows 路径反斜杠转义往返。
        let win = vec![RecentEntry {
            path: PathBuf::from(r"C:\Users\a\日志.log"),
            opened_unix: 42,
        }];
        assert_eq!(recent_from_json(&recent_to_json(&win)), win);
    }
}
