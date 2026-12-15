//! Telling numpad keys from the top row.
//!
//! egui reports Numpad 1 and the top-row 1 as the same key. Blender puts the
//! views on the numpad and select modes on the top row, so on Windows a
//! keyboard hook on the app's own thread notes, for each digit, `.`, `+` and
//! `-`, whether its last press came from the numpad. The hook sees each key
//! before egui does, so the note matches the event egui hands over next.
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

/// Start watching the keyboard (Windows; elsewhere this does nothing). Call
/// it on the thread that runs the window.
pub fn install() {
    #[cfg(windows)]
    win::install();
}

#[cfg(windows)]
mod win {
    use super::note;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CallNextHookEx, SetWindowsHookExW, WH_KEYBOARD};

    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // Bit 31 of lparam is clear when the key goes down.
        if code >= 0 && (lparam >> 31) & 1 == 0 {
            match wparam as u32 {
                vk @ 0x60..=0x69 => note(vk - 0x60, true), // VK_NUMPAD0..9
                vk @ 0x30..=0x39 => note(vk - 0x30, false), // top-row digits
                0x6E => note(10, true),                     // VK_DECIMAL
                0xBE => note(10, false),                    // VK_OEM_PERIOD
                0x6B => note(11, true),                     // VK_ADD
                0xBB => note(11, false),                    // VK_OEM_PLUS
                0x6D => note(12, true),                     // VK_SUBTRACT
                0xBD => note(12, false),                    // VK_OEM_MINUS
                _ => {}
            }
        }
        // SAFETY: passing the hook's own arguments on, as Windows asks.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
    }

    pub fn install() {
        // SAFETY: a thread-local keyboard hook with a plain function; it lives
        // as long as the thread (the app) does.
        unsafe {
            SetWindowsHookExW(WH_KEYBOARD, Some(hook), std::ptr::null_mut(), GetCurrentThreadId());
        }
    }
}
