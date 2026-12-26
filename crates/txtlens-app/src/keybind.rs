//! 快捷键绑定表：动作 -> 组合键，可自定义并持久化到 settings.json。
//! `command` 修饰键跨平台：Windows/Linux 为 Ctrl，macOS 为 Cmd（egui
//! `Modifiers::command` 已做此映射），序列化统一写 `Ctrl`，macOS 显示 `Cmd`。

use std::collections::HashMap;

use eframe::egui::{Key, Modifiers};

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
        const fn cmd(key: Key) -> Binding {
            Binding {
                command: true,
                shift: false,
                alt: false,
                key,
            }
        }
        const fn cmd_shift(key: Key) -> Binding {
            Binding {
                command: true,
                shift: true,
                alt: false,
                key,
            }
        }
        match self {
            Action::NewTab => vec![cmd(Key::N)],
            Action::Open => vec![cmd(Key::O)],
            Action::Save => vec![cmd(Key::S)],
            Action::CloseTab => vec![cmd(Key::W)],
            Action::Undo => vec![cmd(Key::Z)],
            Action::Redo => vec![cmd(Key::Y), cmd_shift(Key::Z)],
            Action::SelectAll => vec![cmd(Key::A)],
            Action::Find => vec![cmd(Key::F)],
            Action::Replace => vec![cmd(Key::H)],
            Action::ToggleMarkdown => vec![cmd_shift(Key::V)],
            Action::ToggleTail => vec![cmd_shift(Key::T)],
            Action::ZoomIn => vec![cmd(Key::Plus), cmd(Key::Equals)],
            Action::ZoomOut => vec![cmd(Key::Minus)],
            Action::ZoomReset => vec![cmd(Key::Num0)],
            Action::NextTab => vec![cmd(Key::Tab)],
            Action::PrevTab => vec![cmd_shift(Key::Tab)],
            Action::DocStart => vec![cmd(Key::Home), cmd_shift(Key::Home)],
            Action::DocEnd => vec![cmd(Key::End), cmd_shift(Key::End)],
        }
    }
}

/// 一个组合键。`command` = Ctrl（Win/Linux）/ Cmd（macOS）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Binding {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Binding {
    pub fn from_event(key: Key, modifiers: Modifiers) -> Binding {
        Binding {
            command: modifiers.command,
            shift: modifiers.shift,
            alt: modifiers.alt,
            key,
        }
    }

    /// 是否可作为自定义绑定：必须带 Ctrl/Cmd 或 Alt，或为功能键，
    /// 否则会劫持正常打字。
    pub fn is_bindable(&self) -> bool {
        self.command
            || self.alt
            || matches!(
                self.key,
                Key::F1
                    | Key::F2
                    | Key::F3
                    | Key::F4
                    | Key::F5
                    | Key::F6
                    | Key::F7
                    | Key::F8
                    | Key::F9
                    | Key::F10
                    | Key::F11
                    | Key::F12
            )
    }

    /// 序列化形式，如 `Ctrl+Shift+V`（平台无关，macOS 加载后显示 Cmd）。
    pub fn to_storage(self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.command {
            parts.push("Ctrl".to_owned());
        }
        if self.alt {
            parts.push("Alt".to_owned());
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        parts.push(key_name(self.key).to_owned());
        parts.join("+")
    }

    /// 界面显示形式：macOS 上 command 显示为 Cmd。
    pub fn display(&self) -> String {
        let stored = self.to_storage();
        if cfg!(target_os = "macos") {
            stored.replacen("Ctrl", "Cmd", 1)
        } else {
            stored
        }
    }

    pub fn parse(text: &str) -> Option<Binding> {
        let mut binding = Binding {
            command: false,
            shift: false,
            alt: false,
            key: Key::Escape,
        };
        let mut seen_key = false;
        for part in text.split('+') {
            match part.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" | "meta" | "super" => {
                    binding.command = true;
                }
                "shift" => binding.shift = true,
                "alt" | "option" => binding.alt = true,
                name => {
                    if seen_key {
                        return None;
                    }
                    binding.key = key_from_name(name)?;
                    seen_key = true;
                }
            }
        }
        seen_key.then_some(binding)
    }
}

fn key_name(key: Key) -> &'static str {
    match key {
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::Num0 => "0",
        Key::Num1 => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        Key::Plus => "Plus",
        Key::Equals => "=",
        Key::Minus => "-",
        Key::Tab => "Tab",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::ArrowUp => "Up",
        Key::ArrowDown => "Down",
        Key::ArrowLeft => "Left",
        Key::ArrowRight => "Right",
        Key::Enter => "Enter",
        Key::Escape => "Escape",
        Key::Space => "Space",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        Key::Insert => "Insert",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::Semicolon => ";",
        Key::Quote => "'",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Backtick => "`",
        _ => "?",
    }
}

fn key_from_name(name: &str) -> Option<Key> {
    Some(match name {
        "a" => Key::A,
        "b" => Key::B,
        "c" => Key::C,
        "d" => Key::D,
        "e" => Key::E,
        "f" => Key::F,
        "g" => Key::G,
        "h" => Key::H,
        "i" => Key::I,
        "j" => Key::J,
        "k" => Key::K,
        "l" => Key::L,
        "m" => Key::M,
        "n" => Key::N,
        "o" => Key::O,
        "p" => Key::P,
        "q" => Key::Q,
        "r" => Key::R,
        "s" => Key::S,
        "t" => Key::T,
        "u" => Key::U,
        "v" => Key::V,
        "w" => Key::W,
        "x" => Key::X,
        "y" => Key::Y,
        "z" => Key::Z,
        "0" => Key::Num0,
        "1" => Key::Num1,
        "2" => Key::Num2,
        "3" => Key::Num3,
        "4" => Key::Num4,
        "5" => Key::Num5,
        "6" => Key::Num6,
        "7" => Key::Num7,
        "8" => Key::Num8,
        "9" => Key::Num9,
        "plus" => Key::Plus,
        "=" => Key::Equals,
        "-" | "minus" => Key::Minus,
        "tab" => Key::Tab,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "up" => Key::ArrowUp,
        "down" => Key::ArrowDown,
        "left" => Key::ArrowLeft,
        "right" => Key::ArrowRight,
        "enter" => Key::Enter,
        "escape" | "esc" => Key::Escape,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "insert" => Key::Insert,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        "," => Key::Comma,
        "." => Key::Period,
        "/" => Key::Slash,
        "\\" => Key::Backslash,
        ";" => Key::Semicolon,
        "'" => Key::Quote,
        "[" => Key::OpenBracket,
        "]" => Key::CloseBracket,
        "`" => Key::Backtick,
        _ => return None,
    })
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
    pub fn action_for(&self, binding: Binding) -> Option<Action> {
        Action::ALL
            .iter()
            .copied()
            .find(|a| self.bindings(*a).contains(&binding))
    }

    /// 冲突检测：该组合键已被哪个其它动作占用。
    pub fn conflict(&self, action: Action, binding: Binding) -> Option<Action> {
        Action::ALL
            .iter()
            .copied()
            .filter(|a| *a != action)
            .find(|a| self.bindings(*a).contains(&binding))
    }

    /// 设置动作的主绑定。`steal` 为 true 时从冲突动作上摘除该组合键
    /// （覆盖）；false 时遇冲突返回 Err(冲突动作) 且不修改。
    pub fn set_binding(
        &mut self,
        action: Action,
        binding: Binding,
        steal: bool,
    ) -> Result<(), Action> {
        if let Some(other) = self.conflict(action, binding) {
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

    pub fn reset_defaults(&mut self) {
        *self = Self::default();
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
        ] {
            let b = Binding::parse(text).unwrap();
            assert_eq!(b.to_storage(), text);
        }
        // Cmd 与 Ctrl 等价（跨平台同一绑定）。
        assert_eq!(Binding::parse("Cmd+O"), Binding::parse("Ctrl+O"));
        assert!(Binding::parse("Ctrl+").is_none());
        assert!(Binding::parse("Ctrl+Foo").is_none());
        assert!(Binding::parse("").is_none());
    }

    #[test]
    fn defaults_lookup_and_no_self_conflict() {
        let kb = Keybindings::default();
        assert_eq!(
            kb.action_for(Binding::parse("Ctrl+F").unwrap()),
            Some(Action::Find)
        );
        assert_eq!(
            kb.action_for(Binding::parse("Ctrl+Shift+Z").unwrap()),
            Some(Action::Redo)
        );
        // 默认表内部无冲突。
        for action in Action::ALL {
            for b in kb.bindings(*action) {
                assert_eq!(kb.conflict(*action, *b), None, "{action:?} {b:?}");
            }
        }
    }

    #[test]
    fn conflict_detect_and_steal() {
        let mut kb = Keybindings::default();
        let ctrl_f = Binding::parse("Ctrl+F").unwrap();
        // 把查找的键给保存：不覆盖则报错且不改。
        assert_eq!(
            kb.set_binding(Action::Save, ctrl_f, false),
            Err(Action::Find)
        );
        // macOS 显示 Cmd、其余显示 Ctrl（与 GPUI 版同一约定）。
        assert_eq!(
            kb.primary_display(Action::Save),
            Binding::parse("Ctrl+S").unwrap().display()
        );
        // 覆盖：保存拿到 Ctrl+F，查找被解绑。
        kb.set_binding(Action::Save, ctrl_f, true).unwrap();
        assert_eq!(kb.action_for(ctrl_f), Some(Action::Save));
        assert!(kb.bindings(Action::Find).is_empty());
        // 恢复默认。
        kb.reset_defaults();
        assert_eq!(kb.action_for(ctrl_f), Some(Action::Find));
    }

    #[test]
    fn bindable_requires_modifier_or_function_key() {
        assert!(!Binding::parse("A").unwrap().is_bindable());
        assert!(!Binding::parse("Shift+A").unwrap().is_bindable());
        assert!(Binding::parse("Ctrl+A").unwrap().is_bindable());
        assert!(Binding::parse("Alt+A").unwrap().is_bindable());
        assert!(Binding::parse("F5").unwrap().is_bindable());
    }
}
