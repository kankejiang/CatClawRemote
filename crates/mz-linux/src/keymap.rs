//! 主控端 `minifb::Key` → X11 keysym 映射（被控端再按自己的键盘映射转成 keycode）。

use minifb::Key;

/// 将 minifb 按键映射为 X11 keysym；不支持的按键返回 `None`。
pub fn key_to_keysym(key: Key) -> Option<u32> {
    let idx = key as u8;
    // Key0..Key9 = 0..9 → '0'..'9'
    if idx <= 9 {
        return Some(0x30 + idx as u32);
    }
    // A..Z = 10..35 → 'a'..'z'
    if (10..=35).contains(&idx) {
        return Some(0x61 + (idx - 10) as u32);
    }
    Some(match key {
        Key::F1 => 0xffbe,
        Key::F2 => 0xffbf,
        Key::F3 => 0xffc0,
        Key::F4 => 0xffc1,
        Key::F5 => 0xffc2,
        Key::F6 => 0xffc3,
        Key::F7 => 0xffc4,
        Key::F8 => 0xffc5,
        Key::F9 => 0xffc6,
        Key::F10 => 0xffc7,
        Key::F11 => 0xffc8,
        Key::F12 => 0xffc9,
        Key::F13 => 0xffca,
        Key::F14 => 0xffcb,
        Key::F15 => 0xffcc,
        Key::Down => 0xff54,
        Key::Left => 0xff51,
        Key::Right => 0xff53,
        Key::Up => 0xff52,
        Key::Apostrophe => 0x0027,
        Key::Backquote => 0x0060,
        Key::Backslash => 0x005c,
        Key::Comma => 0x002c,
        Key::Equal => 0x003d,
        Key::LeftBracket => 0x005b,
        Key::Minus => 0x002d,
        Key::Period => 0x002e,
        Key::RightBracket => 0x005d,
        Key::Semicolon => 0x003b,
        Key::Slash => 0x002f,
        Key::Backspace => 0xff08,
        Key::Delete => 0xffff,
        Key::End => 0xff57,
        Key::Enter => 0xff0d,
        Key::Escape => 0xff1b,
        Key::Home => 0xff50,
        Key::Insert => 0xff63,
        Key::Menu => 0xff67,
        Key::PageDown => 0xff56,
        Key::PageUp => 0xff55,
        Key::Pause => 0xff13,
        Key::Space => 0x0020,
        Key::Tab => 0xff09,
        Key::NumLock => 0xff7f,
        Key::CapsLock => 0xffe5,
        Key::ScrollLock => 0xff14,
        Key::LeftShift => 0xffe1,
        Key::RightShift => 0xffe2,
        Key::LeftCtrl => 0xffe3,
        Key::RightCtrl => 0xffe4,
        Key::NumPad0 => 0xffb0,
        Key::NumPad1 => 0xffb1,
        Key::NumPad2 => 0xffb2,
        Key::NumPad3 => 0xffb3,
        Key::NumPad4 => 0xffb4,
        Key::NumPad5 => 0xffb5,
        Key::NumPad6 => 0xffb6,
        Key::NumPad7 => 0xffb7,
        Key::NumPad8 => 0xffb8,
        Key::NumPad9 => 0xffb9,
        Key::NumPadDot => 0xffae,
        Key::NumPadSlash => 0xffaf,
        Key::NumPadAsterisk => 0xffaa,
        Key::NumPadMinus => 0xffad,
        Key::NumPadPlus => 0xffab,
        Key::NumPadEnter => 0xff8d,
        Key::LeftAlt => 0xffe9,
        Key::RightAlt => 0xffea,
        Key::LeftSuper => 0xffeb,
        Key::RightSuper => 0xffec,
        // 数字/字母在前面按判别值处理；Unknown/Count 及未列出的按键忽略。
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_letters_digits_and_specials() {
        assert_eq!(key_to_keysym(Key::A), Some(0x61));
        assert_eq!(key_to_keysym(Key::Z), Some(0x7a));
        assert_eq!(key_to_keysym(Key::Key0), Some(0x30));
        assert_eq!(key_to_keysym(Key::Key9), Some(0x39));
        assert_eq!(key_to_keysym(Key::Enter), Some(0xff0d));
        assert_eq!(key_to_keysym(Key::Escape), Some(0xff1b));
        assert_eq!(key_to_keysym(Key::LeftCtrl), Some(0xffe3));
        assert_eq!(key_to_keysym(Key::F12), Some(0xffc9));
        assert_eq!(key_to_keysym(Key::NumPad5), Some(0xffb5));
    }

    #[test]
    fn unknown_and_count_are_ignored() {
        assert_eq!(key_to_keysym(Key::Unknown), None);
        assert_eq!(key_to_keysym(Key::Count), None);
    }
}
