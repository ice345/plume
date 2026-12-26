//! GPUI 鍵盤事件 → libghostty 鍵盤編碼。
//!
//! 只有「非文字」的鍵（方向鍵、Enter、功能鍵…）和帶 Ctrl / Alt 的組合在這裡編碼；
//! 一般文字（含輸入法確認的文字）走 GPUI 的輸入處理器，以免重複送出。

use gpui::Keystroke;
use plume_vt::libghostty_vt::key::{Key, Mods};

pub fn named_key(name: &str) -> Option<Key> {
    Some(match name {
        "enter" => Key::Enter,
        "backspace" => Key::Backspace,
        "tab" => Key::Tab,
        "escape" => Key::Escape,
        "space" => Key::Space,
        "up" => Key::ArrowUp,
        "down" => Key::ArrowDown,
        "left" => Key::ArrowLeft,
        "right" => Key::ArrowRight,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "delete" => Key::Delete,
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
        _ => return None,
    })
}

pub fn char_key(c: char) -> Key {
    match c.to_ascii_lowercase() {
        'a' => Key::A,
        'b' => Key::B,
        'c' => Key::C,
        'd' => Key::D,
        'e' => Key::E,
        'f' => Key::F,
        'g' => Key::G,
        'h' => Key::H,
        'i' => Key::I,
        'j' => Key::J,
        'k' => Key::K,
        'l' => Key::L,
        'm' => Key::M,
        'n' => Key::N,
        'o' => Key::O,
        'p' => Key::P,
        'q' => Key::Q,
        'r' => Key::R,
        's' => Key::S,
        't' => Key::T,
        'u' => Key::U,
        'v' => Key::V,
        'w' => Key::W,
        'x' => Key::X,
        'y' => Key::Y,
        'z' => Key::Z,
        '0' => Key::Digit0,
        '1' => Key::Digit1,
        '2' => Key::Digit2,
        '3' => Key::Digit3,
        '4' => Key::Digit4,
        '5' => Key::Digit5,
        '6' => Key::Digit6,
        '7' => Key::Digit7,
        '8' => Key::Digit8,
        '9' => Key::Digit9,
        '-' => Key::Minus,
        '=' => Key::Equal,
        '[' => Key::BracketLeft,
        ']' => Key::BracketRight,
        '\\' => Key::Backslash,
        ';' => Key::Semicolon,
        '\'' => Key::Quote,
        ',' => Key::Comma,
        '.' => Key::Period,
        '/' => Key::Slash,
        '`' => Key::Backquote,
        _ => Key::Unidentified,
    }
}

pub fn mods(k: &Keystroke) -> Mods {
    mods_of(&k.modifiers)
}

pub fn mods_of(modifiers: &gpui::Modifiers) -> Mods {
    let mut m = Mods::empty();
    if modifiers.shift {
        m |= Mods::SHIFT;
    }
    if modifiers.control {
        m |= Mods::CTRL;
    }
    if modifiers.alt {
        m |= Mods::ALT;
    }
    if modifiers.platform {
        m |= Mods::SUPER;
    }
    m
}

/// 這個按鍵是否由終端直接編碼（而不是交給輸入處理器當文字）。
/// `option_as_alt` 關著時，⌥ 加文字鍵是打特殊字元（ø、é、@…），不是 Alt。
pub fn terminal_handles(k: &Keystroke, option_as_alt: bool) -> bool {
    if k.modifiers.platform {
        return false; // ⌘ 組合留給應用程式
    }
    named_key(&k.key).is_some() || k.modifiers.control || (k.modifiers.alt && option_as_alt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(keys: &'static str) -> Keystroke {
        Keystroke::parse(keys).unwrap()
    }

    #[test]
    fn option_types_characters_when_it_is_not_alt() {
        assert!(terminal_handles(&press("alt-b"), true));
        assert!(!terminal_handles(&press("alt-b"), false));
        // 方向鍵、Enter 之類沒有字元可打：照樣帶著 Alt 送出（⌥← 跳一個字）。
        assert!(terminal_handles(&press("alt-left"), false));
        assert!(terminal_handles(&press("ctrl-alt-b"), false));
        assert!(!terminal_handles(&press("a"), true));
        assert!(!terminal_handles(&press("cmd-alt-b"), true));
    }
}
