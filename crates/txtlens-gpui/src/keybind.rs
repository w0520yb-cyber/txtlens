//! 快捷键绑定表（GPUI 版）：动作 -> 组合键，可自定义并持久化到
//! settings.json。与 egui 版 `txtlens-app/src/keybind.rs` 动作/id/标签/
//! 分组/默认绑定/序列化格式完全一致，两版可互读同一份 settings.json。
//!
//! 与 egui 版的差异只在键的表示：egui 用 `egui::Key` 枚举，这里用
//! 小写键名字符串（`"o"`、`"f5"`、`"home"`、`"="`、`"-"`、`"0"`、
//! `"+"`、`"tab"`、`"pageup"` 等），与 GPUI `Keystroke.key` 的命名
//! 对齐，事件侧经 [`binding_from_gpui`] 规范化后即可查表。
//!
//! `ctrl` 字段是跨平台 command 修饰键：Windows/Linux 为 Ctrl，
//! macOS 为 Cmd。序列化统一写 `Ctrl`，macOS 显示 `Cmd`。调用方从
//! GPUI 事件取修饰键时，macOS 应传 `modifiers.platform`、
//! Windows/Linux 传 `modifiers.control` 到 `ctrl` 参数。

use std::collections::HashMap;

/// 可绑定动作。分组顺序即快捷键一览弹窗的展示顺序。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    NewTab,
    Open,
    Save,
    CloseTab,
    Undo,
    Redo,
    SelectAll,
    Find,
    Replace,
    ToggleMarkdown,
    ToggleTail,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    NextTab,
    PrevTab,
    DocStart,
    DocEnd,
}

impl Action {
    pub const ALL: &'static [Action] = &[
        Action::NewTab,
        Action::Open,
        Action::Save,
        Action::CloseTab,
        Action::Undo,
        Action::Redo,
        Action::SelectAll,
        Action::Find,
        Action::Replace,
        Action::ToggleMarkdown,
        Action::ToggleTail,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomReset,
        Action::NextTab,
        Action::PrevTab,
        Action::DocStart,
        Action::DocEnd,
    ];

    /// settings.json 中的稳定键名。
    pub fn id(self) -> &'static str {
        match self {
            Action::NewTab => "new_tab",
            Action::Open => "open",
            Action::Save => "save",
            Action::CloseTab => "close_tab",
            Action::Undo => "undo",
            Action::Redo => "redo",
            Action::SelectAll => "select_all",
            Action::Find => "find",
            Action::Replace => "replace",
            Action::ToggleMarkdown => "toggle_markdown",
            Action::ToggleTail => "toggle_tail",
            Action::ZoomIn => "zoom_in",
            Action::ZoomOut => "zoom_out",
            Action::ZoomReset => "zoom_reset",
            Action::NextTab => "next_tab",
            Action::PrevTab => "prev_tab",
            Action::DocStart => "doc_start",
            Action::DocEnd => "doc_end",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::NewTab => "新建标签",
            Action::Open => "打开文件",
            Action::Save => "保存",
            Action::CloseTab => "关闭标签",
            Action::Undo => "撤销",
            Action::Redo => "重做",
            Action::SelectAll => "全选",
            Action::Find => "查找",
            Action::Replace => "查找替换",
            Action::ToggleMarkdown => "Markdown 预览切换",
            Action::ToggleTail => "日志尾随开关",
            Action::ZoomIn => "放大字号",
            Action::ZoomOut => "缩小字号",
            Action::ZoomReset => "恢复字号",
            Action::NextTab => "下一个标签",
            Action::PrevTab => "上一个标签",
            Action::DocStart => "到文档开头",
            Action::DocEnd => "到文档末尾",
        }
    }

    pub fn group(self) -> &'static str {
        match self {
            Action::NewTab | Action::Open | Action::Save | Action::CloseTab => "文件",
            Action::Undo | Action::Redo | Action::SelectAll => "编辑",
            Action::Find | Action::Replace => "查找",
            Action::ToggleMarkdown
            | Action::ToggleTail
            | Action::ZoomIn
            | Action::ZoomOut
            | Action::ZoomReset => "视图",
            Action::NextTab | Action::PrevTab | Action::DocStart | Action::DocEnd => "标签与导航",
        }
    }

    fn defaults(self) -> Vec<Binding> {
        fn cmd(key: &str) -> Binding {
            Binding {
                ctrl: true,
                shift: false,
                alt: false,
                key: key.to_owned(),
            }
        }
        fn cmd_shift(key: &str) -> Binding {
            Binding {
                ctrl: true,
                shift: true,
                alt: false,
                key: key.to_owned(),
            }
        }
        match self {
            Action::NewTab => vec![cmd("n")],
            Action::Open => vec![cmd("o")],
            Action::Save => vec![cmd("s")],
            Action::CloseTab => vec![cmd("w")],
            Action::Undo => vec![cmd("z")],
            Action::Redo => vec![cmd("y"), cmd_shift("z")],
            Action::SelectAll => vec![cmd("a")],
            Action::Find => vec![cmd("f")],
            Action::Replace => vec![cmd("h")],
            Action::ToggleMarkdown => vec![cmd_shift("v")],
            Action::ToggleTail => vec![cmd_shift("t")],
            // egui 版为 Plus / Equals 两键；这里 "+" 即 Plus。
            Action::ZoomIn => vec![cmd("+"), cmd("=")],
            Action::ZoomOut => vec![cmd("-")],
            Action::ZoomReset => vec![cmd("0")],
            Action::NextTab => vec![cmd("tab")],
            Action::PrevTab => vec![cmd_shift("tab")],
            Action::DocStart => vec![cmd("home"), cmd_shift("home")],
            Action::DocEnd => vec![cmd("end"), cmd_shift("end")],
        }
    }
}

/// 一个组合键。`ctrl` = Ctrl（Win/Linux）/ Cmd（macOS）；`key` 为
/// 小写规范键名（见模块文档）。建议经 [`Binding::new`]、
/// [`Binding::parse`] 或 [`binding_from_gpui`] 构造以保证规范化；
/// 直接填字段时 `key` 必须是规范名，否则查表不会命中。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Binding {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: String,
}

impl Binding {
    /// 以任意别名/大小写键名构造并规范化；键名不认识返回 None。
    /// 注意与 [`binding_from_gpui`] 的区别：这里不做事件侧的
    /// 「Shift+= 即 +」归一，`new(true, true, false, "+")` 保留
    /// shift，与 egui 版 Ctrl+Shift+Plus 的存储往返一致。
    pub fn new(ctrl: bool, shift: bool, alt: bool, key: &str) -> Option<Binding> {
        Some(Binding {
            ctrl,
            shift,
            alt,
            key: normalize_key(key)?,
        })
    }

    /// 是否可作为自定义绑定：必须带 Ctrl/Cmd 或 Alt，或为功能键，
    /// 否则会劫持正常打字。
    pub fn is_bindable(&self) -> bool {
        self.ctrl || self.alt || is_function_key(&self.key)
    }

    /// 序列化形式，如 `Ctrl+Shift+V`（与 egui 版逐字一致：字母大写、
    /// `+` 写 `Plus`、`pageup` 写 `PageUp` 等；平台无关，
    /// macOS 加载后显示 Cmd）。
    pub fn to_storage(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        parts.push(storage_key_name(&self.key));
        parts.join("+")
    }

    /// 界面显示形式：macOS 上 ctrl 显示为 Cmd，其余同序列化形式。
    pub fn display(&self) -> String {
        let stored = self.to_storage();
        if cfg!(target_os = "macos") {
            stored.replacen("Ctrl", "Cmd", 1)
        } else {
            stored
        }
    }

    /// 解析序列化形式（大小写不敏感，`Cmd`/`Meta`/`Super` 与
    /// `Ctrl` 等价）。`Ctrl++` 与裸 `+` 也接受（键为 `+`），
    /// 但 `Ctrl+`（无键）返回 None，与 egui 版一致。
    pub fn parse(text: &str) -> Option<Binding> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        // 键本身是 "+" 时文本以 "++" 结尾（或就是单个 "+"），
        // 先剥掉键部分，剩余按修饰键解析，避免 split 产生空段。
        let (mods_text, plus_key) = if text == "+" {
            ("", true)
        } else if let Some(head) = text.strip_suffix("++") {
            (head, true)
        } else {
            (text, false)
        };
        let mut binding = Binding {
            ctrl: false,
            shift: false,
            alt: false,
            key: String::new(),
        };
        let mut seen_key = false;
        if !mods_text.is_empty() {
            for part in mods_text.split('+') {
                match part.trim().to_ascii_lowercase().as_str() {
                    "ctrl" | "control" | "cmd" | "command" | "meta" | "super" => {
                        binding.ctrl = true;
                    }
                    "shift" => binding.shift = true,
                    "alt" | "option" => binding.alt = true,
                    name => {
                        if seen_key || plus_key {
                            return None;
                        }
                        binding.key = normalize_key(name)?;
                        seen_key = true;
                    }
                }
            }
        }
        if plus_key {
            binding.key = "+".to_owned();
            seen_key = true;
        }
        seen_key.then_some(binding)
    }
}

/// GPUI 事件键名 -> Binding。`key` 为 `Keystroke.key`（形如 `"o"`、
/// `"home"`、`"pageup"`、`"="`、`"-"`、`"shift"`）；`ctrl` 在
/// macOS 传 Cmd（platform）、Win/Linux 传 Ctrl。
///
/// 规范化规则：
/// - 修饰键本身（shift/control/alt/platform/cmd/meta/super/function/
///   capslock 等）、空串与不认识的键名返回 None（调用方应忽略，
///   不要当作一次按键绑定/触发）；
/// - 大写字母转小写，shift 标志原样保留；
/// - 别名归一：esc->escape、return->enter、pgup->pageup、
///   arrowup->up、del->delete、ins->insert、空格->space 等；
/// - Shift 产生的符号归一到基础键并保留 shift（如 `{`->`[`+shift、
///   `!`->`1`+shift），唯 `+` 例外：`+` 本身即 egui 的 Plus 键，
///   故 `key="+"`（无论 shift 是否置位）与 `key="="`+shift 都归一
///   为 `key="+"`、shift=false，使主键盘 Ctrl+Shift+=、小键盘
///   Ctrl++ 与默认放大绑定 Ctrl+Plus 命中同一绑定；
/// - 功能键只认 f1..f12（与 egui 版可绑定/可存储范围一致，
///   f13 以上返回 None）。
pub fn binding_from_gpui(key: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Binding> {
    if key == " " {
        return Some(Binding {
            ctrl,
            shift,
            alt,
            key: "space".to_owned(),
        });
    }
    let lower = key.trim().to_ascii_lowercase();
    // 修饰键本身不是一次可绑定的按键。
    if matches!(
        lower.as_str(),
        "" | "shift"
            | "control"
            | "ctrl"
            | "alt"
            | "platform"
            | "cmd"
            | "command"
            | "meta"
            | "super"
            | "win"
            | "windows"
            | "function"
            | "fn"
            | "capslock"
            | "caps_lock"
            | "numlock"
            | "scrolllock"
    ) {
        return None;
    }
    // Shift+= 即 +（见上）：两种上报形式（"="带 shift / "+"）收敛。
    if lower == "+" || (lower == "=" && shift) {
        return Some(Binding {
            ctrl,
            shift: false,
            alt,
            key: "+".to_owned(),
        });
    }
    // Shift 符号 -> 基础键 + shift。
    let (base, implied_shift) = match lower.as_str() {
        "!" => ("1", true),
        "@" => ("2", true),
        "#" => ("3", true),
        "$" => ("4", true),
        "%" => ("5", true),
        "^" => ("6", true),
        "&" => ("7", true),
        "*" => ("8", true),
        "(" => ("9", true),
        ")" => ("0", true),
        "_" => ("-", true),
        "{" => ("[", true),
        "}" => ("]", true),
        "|" => ("\\", true),
        ":" => (";", true),
        "\"" => ("'", true),
        "<" => (",", true),
        ">" => (".", true),
        "?" => ("/", true),
        "~" => ("`", true),
        _ => (lower.as_str(), false),
    };
    Some(Binding {
        ctrl,
        shift: shift || implied_shift,
        alt,
        key: normalize_key(base)?,
    })
}

fn is_function_key(key: &str) -> bool {
    matches!(
        key,
        "f1" | "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f11" | "f12"
    )
}

/// 任意别名/大小写键名 -> 小写规范键名；不认识返回 None。
/// 接受 egui 序列化名（Plus/PageUp/Up…，大小写不敏感）与 GPUI
/// 键名（pageup/up…），两版存储与事件在此汇合。
fn normalize_key(name: &str) -> Option<String> {
    if name == " " {
        return Some("space".to_owned());
    }
    let lower = name.trim().to_ascii_lowercase();
    let canonical = match lower.as_str() {
        // 字母与数字原样（已小写）。
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
            return Some(lower);
        }
        "plus" | "+" => "+",
        "minus" | "-" => "-",
        "equals" | "equal" | "=" => "=",
        "tab" => "tab",
        "home" => "home",
        "end" => "end",
        "pageup" | "page_up" | "page-up" | "pgup" => "pageup",
        "pagedown" | "page_down" | "page-down" | "pgdn" | "pgdown" => "pagedown",
        "up" | "arrowup" | "arrow_up" => "up",
        "down" | "arrowdown" | "arrow_down" => "down",
        "left" | "arrowleft" | "arrow_left" => "left",
        "right" | "arrowright" | "arrow_right" => "right",
        "enter" | "return" => "enter",
        "escape" | "esc" => "escape",
        "space" | "spacebar" => "space",
        "backspace" => "backspace",
        "delete" | "del" => "delete",
        "insert" | "ins" => "insert",
        "comma" | "," => ",",
        "period" | "dot" | "." => ".",
        "slash" | "/" => "/",
        // "\\" 为单个反斜杠键；"\\\\"（两个）是 settings.json 里
        // JSON 转义后未解码的形态，egui 版读不出，这里兼容读入。
        "backslash" | "\\" | "\\\\" => "\\",
        "semicolon" | ";" => ";",
        "quote" | "apostrophe" | "'" => "'",
        "openbracket" | "leftbracket" | "[" => "[",
        "closebracket" | "rightbracket" | "]" => "]",
        "backtick" | "grave" | "`" => "`",
        s if is_function_key(s) => return Some(lower),
        // egui 内部数字键名（存储里不会出现，容错接受）。
        "num0" => "0",
        "num1" => "1",
        "num2" => "2",
        "num3" => "3",
        "num4" => "4",
        "num5" => "5",
        "num6" => "6",
        "num7" => "7",
        "num8" => "8",
        "num9" => "9",
        _ => return None,
    };
    Some(canonical.to_owned())
}

/// 规范键名 -> egui 版序列化名。规范名之外的键（不应出现）原样
/// 返回，保证 to_storage 不 panic。
fn storage_key_name(key: &str) -> &str {
    match key {
        "+" => "Plus",
        "tab" => "Tab",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "enter" => "Enter",
        "escape" => "Escape",
        "space" => "Space",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "insert" => "Insert",
        "f1" => "F1",
        "f2" => "F2",
        "f3" => "F3",
        "f4" => "F4",
        "f5" => "F5",
        "f6" => "F6",
        "f7" => "F7",
        "f8" => "F8",
        "f9" => "F9",
        "f10" => "F10",
        "f11" => "F11",
        "f12" => "F12",
        // 单字母大写；数字与标点（= - , . / \ ; ' [ ] `）原样。
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_lowercase() => {
            // 借用无法返回临时大写串，字母逐个映射。
            match s {
                "a" => "A",
                "b" => "B",
                "c" => "C",
                "d" => "D",
                "e" => "E",
                "f" => "F",
                "g" => "G",
                "h" => "H",
                "i" => "I",
                "j" => "J",
                "k" => "K",
                "l" => "L",
                "m" => "M",
                "n" => "N",
                "o" => "O",
                "p" => "P",
                "q" => "Q",
                "r" => "R",
                "s" => "S",
                "t" => "T",
                "u" => "U",
                "v" => "V",
                "w" => "W",
                "x" => "X",
                "y" => "Y",
                "z" => "Z",
                _ => s,
            }
        }
        s => s,
    }
}

/// 绑定表：每个动作一组组合键（可为空 = 已解绑）。
#[derive(Clone, Debug)]
pub struct Keybindings {
    map: HashMap<Action, Vec<Binding>>,
}

impl Default for Keybindings {
    fn default() -> Self {
        let mut map = HashMap::new();
        for action in Action::ALL {
            map.insert(*action, action.defaults());
        }
        Self { map }
    }
}

impl Keybindings {
    pub fn bindings(&self, action: Action) -> &[Binding] {
        self.map.get(&action).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// 主绑定显示文案（菜单右侧提示）；无绑定为空串。
    pub fn primary_display(&self, action: Action) -> String {
        self.bindings(action)
            .first()
            .map(|b| b.display())
            .unwrap_or_default()
    }

    /// 按组合键查动作（快捷键处理入口，不再硬编码）。
    pub fn action_for(&self, binding: &Binding) -> Option<Action> {
        Action::ALL
            .iter()
            .copied()
            .find(|a| self.bindings(*a).contains(binding))
    }

    /// GPUI 事件直查动作：先 [`binding_from_gpui`] 规范化再查表；
    /// 修饰键本身/未知键返回 None。
    pub fn action_for_gpui(&self, key: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Action> {
        self.action_for(&binding_from_gpui(key, ctrl, shift, alt)?)
    }

    /// 冲突检测：该组合键已被哪个其它动作占用。
    pub fn conflict(&self, action: Action, binding: &Binding) -> Option<Action> {
        Action::ALL
            .iter()
            .copied()
            .filter(|a| *a != action)
            .find(|a| self.bindings(*a).contains(binding))
    }

    /// 设置动作的主绑定。`steal` 为 true 时从冲突动作上摘除该组合键
    /// （覆盖）；false 时遇冲突返回 Err(冲突动作) 且不修改。
    pub fn set_binding(
        &mut self,
        action: Action,
        binding: Binding,
        steal: bool,
    ) -> Result<(), Action> {
        if let Some(other) = self.conflict(action, &binding) {
            if !steal {
                return Err(other);
            }
            if let Some(list) = self.map.get_mut(&other) {
                list.retain(|b| *b != binding);
            }
        }
        self.map.insert(action, vec![binding]);
        Ok(())
    }

    /// 恢复全部默认绑定。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// 同 [`Keybindings::reset`]（与 egui 版同名，方便两版代码对照）。
    pub fn reset_defaults(&mut self) {
        self.reset();
    }

    /// 仅序列化与默认不同的动作（settings.json 紧凑）。
    pub fn overrides(&self) -> Vec<(Action, Vec<Binding>)> {
        Action::ALL
            .iter()
            .copied()
            .filter(|a| self.bindings(*a) != a.defaults().as_slice())
            .map(|a| (a, self.bindings(a).to_vec()))
            .collect()
    }

    pub fn apply_override(&mut self, action: Action, bindings: Vec<Binding>) {
        self.map.insert(action, bindings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_parse_roundtrip() {
        for text in [
            "Ctrl+O",
            "Ctrl+Shift+V",
            "Ctrl+Alt+F5",
            "Ctrl+Tab",
            "Ctrl+0",
            "Ctrl+-",
            "Ctrl+=",
            "Ctrl+Plus",
            "Ctrl+Shift+Plus",
            "Ctrl+Home",
            "Ctrl+PageUp",
            "Alt+Up",
            "Ctrl+\\",
        ] {
            let b = Binding::parse(text).unwrap();
            assert_eq!(b.to_storage(), text, "{text}");
            // 往返后绑定相等。
            assert_eq!(Binding::parse(&b.to_storage()), Some(b));
        }
        // Cmd 与 Ctrl 等价（跨平台同一绑定）。
        assert_eq!(Binding::parse("Cmd+O"), Binding::parse("Ctrl+O"));
        assert_eq!(Binding::parse("ctrl+o"), Binding::parse("Ctrl+O"));
        // "+" 键的两种写法。
        assert_eq!(Binding::parse("Ctrl++"), Binding::parse("Ctrl+Plus"));
        assert_eq!(Binding::parse("+").unwrap().key, "+");
        assert!(Binding::parse("Ctrl+").is_none());
        assert!(Binding::parse("Ctrl+Foo").is_none());
        assert!(Binding::parse("").is_none());
        assert!(Binding::parse("Ctrl+O+P").is_none());
    }

    #[test]
    fn defaults_lookup_and_no_self_conflict() {
        let kb = Keybindings::default();
        assert_eq!(
            kb.action_for(&Binding::parse("Ctrl+F").unwrap()),
            Some(Action::Find)
        );
        assert_eq!(
            kb.action_for(&Binding::parse("Ctrl+Shift+Z").unwrap()),
            Some(Action::Redo)
        );
        assert_eq!(kb.primary_display(Action::Open), {
            if cfg!(target_os = "macos") {
                "Cmd+O"
            } else {
                "Ctrl+O"
            }
        });
        // 默认表内部无冲突。
        for action in Action::ALL {
            for b in kb.bindings(*action) {
                assert_eq!(kb.conflict(*action, b), None, "{action:?} {b:?}");
            }
        }
        // 默认表无 override。
        assert!(kb.overrides().is_empty());
    }

    #[test]
    fn conflict_detect_and_steal() {
        let mut kb = Keybindings::default();
        let ctrl_f = Binding::parse("Ctrl+F").unwrap();
        // 把查找的键给保存：不覆盖则报错且不改。
        assert_eq!(
            kb.set_binding(Action::Save, ctrl_f.clone(), false),
            Err(Action::Find)
        );
        assert_eq!(
            kb.primary_display(Action::Save),
            Binding::parse("Ctrl+S").unwrap().display()
        );
        // 覆盖：保存拿到 Ctrl+F，查找被解绑。
        kb.set_binding(Action::Save, ctrl_f.clone(), true).unwrap();
        assert_eq!(kb.action_for(&ctrl_f), Some(Action::Save));
        assert!(kb.bindings(Action::Find).is_empty());
        // overrides 只含被改的两个动作。
        let overridden: Vec<Action> = kb.overrides().iter().map(|(a, _)| *a).collect();
        assert_eq!(overridden, vec![Action::Save, Action::Find]);
        // 恢复默认。
        kb.reset();
        assert_eq!(kb.action_for(&ctrl_f), Some(Action::Find));
        assert!(kb.overrides().is_empty());
    }

    #[test]
    fn bindable_requires_modifier_or_function_key() {
        assert!(!Binding::parse("A").unwrap().is_bindable());
        assert!(!Binding::parse("Shift+A").unwrap().is_bindable());
        assert!(Binding::parse("Ctrl+A").unwrap().is_bindable());
        assert!(Binding::parse("Alt+A").unwrap().is_bindable());
        assert!(Binding::parse("F5").unwrap().is_bindable());
        assert!(!Binding::parse("Home").unwrap().is_bindable());
    }

    #[test]
    fn gpui_key_mapping() {
        let kb = Keybindings::default();
        // 常规键与默认绑定命中。
        assert_eq!(
            kb.action_for_gpui("o", true, false, false),
            Some(Action::Open)
        );
        assert_eq!(
            kb.action_for_gpui("f", true, false, false),
            Some(Action::Find)
        );
        assert_eq!(
            kb.action_for_gpui("tab", true, true, false),
            Some(Action::PrevTab)
        );
        assert_eq!(
            kb.action_for_gpui("home", true, false, false),
            Some(Action::DocStart)
        );
        assert_eq!(
            kb.action_for_gpui("0", true, false, false),
            Some(Action::ZoomReset)
        );
        assert_eq!(
            kb.action_for_gpui("-", true, false, false),
            Some(Action::ZoomOut)
        );
        // 放大：Ctrl+=、Ctrl+Shift+=（两种上报）都命中。
        assert_eq!(
            kb.action_for_gpui("=", true, false, false),
            Some(Action::ZoomIn)
        );
        assert_eq!(
            kb.action_for_gpui("=", true, true, false),
            Some(Action::ZoomIn)
        );
        assert_eq!(
            kb.action_for_gpui("+", true, true, false),
            Some(Action::ZoomIn)
        );
        assert_eq!(
            kb.action_for_gpui("+", true, false, false),
            Some(Action::ZoomIn)
        );
        // 修饰键本身与未知键不产生绑定。
        for key in ["shift", "control", "alt", "platform", "cmd", "function", ""] {
            assert_eq!(binding_from_gpui(key, true, false, false), None, "{key}");
        }
        assert_eq!(binding_from_gpui("f13", false, false, false), None);
        assert_eq!(binding_from_gpui("media-play", false, false, false), None);
        // 大写字母与别名规范化。
        assert_eq!(
            binding_from_gpui("O", true, true, false),
            Binding::parse("Ctrl+Shift+O")
        );
        assert_eq!(
            binding_from_gpui("pageup", false, false, false)
                .unwrap()
                .key,
            "pageup"
        );
        assert_eq!(
            binding_from_gpui("esc", false, false, false).unwrap().key,
            "escape"
        );
        assert_eq!(
            binding_from_gpui(" ", false, false, false).unwrap().key,
            "space"
        );
        // Shift 符号归一到基础键并保留 shift。
        assert_eq!(
            binding_from_gpui("{", true, false, false),
            Binding::parse("Ctrl+Shift+[")
        );
        assert_eq!(
            binding_from_gpui("!", false, false, true),
            Binding::parse("Alt+Shift+1")
        );
        // 事件绑定可存储且与 egui 格式一致。
        assert_eq!(
            binding_from_gpui("f5", true, false, true)
                .unwrap()
                .to_storage(),
            "Ctrl+Alt+F5"
        );
    }
}
