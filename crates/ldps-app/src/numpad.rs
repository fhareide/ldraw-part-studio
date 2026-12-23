//! Telling numpad keys from the top row.
//!
//! egui reports Numpad 1 and the top-row 1 as the same key. Blender puts the
//! views on the numpad and select modes on the top row, so on Windows the app
//! looks at its own window messages before winit hands them on, and notes, for
//! each digit, `.`, `+` and `-`, whether its last press came from the numpad.
//! It sees each key before egui does, so the note matches the event egui hands
//! over next. (Not a keyboard hook: virus scanners take one for a key logger.)
//! Elsewhere nothing is noted, and the "Emulate numpad" setting is the way to
//! get the view keys.

use eframe::egui::Key;
use std::sync::atomic::{AtomicU16, Ordering};

/// Bit k: the last press of key k was on the numpad (0-9 the digits, 10 `.`,
/// 11 `+`, 12 `-`).
static FROM_NUMPAD: AtomicU16 = AtomicU16::new(0);

fn slot(key: Key) -> Option<u32> {
    use Key as K;
    let digits = [K::Num0, K::Num1, K::Num2, K::Num3, K::Num4, K::Num5, K::Num6, K::Num7, K::Num8, K::Num9];
    if let Some(k) = digits.iter().position(|&d| d == key) {
        return Some(k as u32);
    }
    match key {
        K::Period => Some(10),
        K::Plus => Some(11),
        K::Minus => Some(12),
        _ => None,
    }
}

/// The last press of `key` came from the numpad.
pub fn is_numpad(key: Key) -> bool {
    slot(key).is_some_and(|k| FROM_NUMPAD.load(Ordering::Relaxed) & (1 << k) != 0)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn note(k: u32, numpad: bool) {
    if numpad {
        FROM_NUMPAD.fetch_or(1 << k, Ordering::Relaxed);
    } else {
        FROM_NUMPAD.fetch_and(!(1 << k), Ordering::Relaxed);
    }
}

/// Which key a Windows virtual-key code is, and whether it is on the numpad.
#[cfg_attr(not(windows), allow(dead_code))]
fn of_virtual_key(vk: u32) -> Option<(u32, bool)> {
    Some(match vk {
        0x60..=0x69 => (vk - 0x60, true),  // VK_NUMPAD0..9
        0x30..=0x39 => (vk - 0x30, false), // top-row digits
        0x6E => (10, true),                // VK_DECIMAL
        0xBE => (10, false),               // VK_OEM_PERIOD
        0x6B => (11, true),                // VK_ADD
        0xBB => (11, false),               // VK_OEM_PLUS
        0x6D => (12, true),                // VK_SUBTRACT
        0xBD => (12, false),               // VK_OEM_MINUS
        _ => return None,
    })
}

/// Note the keys pressed in the app's window (Windows; elsewhere this does nothing).
pub fn watch(options: &mut eframe::NativeOptions) {
    #[cfg(windows)]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, WM_KEYDOWN, WM_SYSKEYDOWN};
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_msg_hook(|msg| {
                // SAFETY: winit hands over the message it just took from the queue.
                let msg = unsafe { &*msg.cast::<MSG>() };
                if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
                    && let Some((k, numpad)) = of_virtual_key(msg.wParam as u32)
                {
                    note(k, numpad);
                }
                false // winit handles it as always
            });
        }));
    }
    #[cfg(not(windows))]
    let _ = options;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numpad_and_top_row_are_told_apart() {
        for (numpad, top, key) in [(0x61, 0x31, Key::Num1), (0x6E, 0xBE, Key::Period), (0x6B, 0xBB, Key::Plus), (0x6D, 0xBD, Key::Minus)] {
            for (vk, on_numpad) in [(numpad, true), (top, false)] {
                let (k, n) = of_virtual_key(vk).unwrap();
                assert_eq!((Some(k), n), (slot(key), on_numpad));
                note(k, n);
                assert_eq!(is_numpad(key), on_numpad);
            }
        }
        assert_eq!(of_virtual_key(0x41), None); // A
    }
}
