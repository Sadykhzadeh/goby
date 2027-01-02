//! Keys that reach Goby while a game has the focus: switch the effect, step through voices,
//! play sounds. The digits and Esc are taken only while the sound picker is open.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VIRTUAL_KEY, VK_ESCAPE,
    VK_G, VK_NEXT, VK_PRIOR, VK_R, VK_S,
};

use crate::host::Hotkey as Action;

const KEYS: [(Action, VIRTUAL_KEY); 5] = [
    (Action::Toggle, VK_G),
    (Action::Next, VK_NEXT),
    (Action::Previous, VK_PRIOR),
    (Action::Picker, VK_S),
    (Action::Random, VK_R),
];

/// The id of the picker's digit 0; 1 to 9 follow it, then Esc.
const DIGIT: usize = 16;
const ESCAPE: usize = DIGIT + 10;

fn picker_keys() -> impl Iterator<Item = (usize, u32)> {
    let digits = (0..10).map(|d| (DIGIT + d, '0' as u32 + d as u32));
    digits.chain([(ESCAPE, VK_ESCAPE.0 as u32)])
}

fn modifiers() -> HOT_KEY_MODIFIERS {
    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT
}

/// Ctrl+Alt with G, Page Down, Page Up, S and R. False if another program holds
/// any of them; the others still work.
pub fn register(hwnd: HWND) -> bool {
    let mut all = true;
    for (id, (_, key)) in KEYS.iter().enumerate() {
        all &= unsafe { RegisterHotKey(Some(hwnd), id as i32 + 1, modifiers(), key.0 as u32) }.is_ok();
    }
    all
}

pub fn unregister(hwnd: HWND) {
    for id in 1..=KEYS.len() {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), id as i32);
        }
    }
}

/// The digits and Esc on their own, so that the game does not see them while the picker is up.
pub fn register_picker(hwnd: HWND) {
    for (id, key) in picker_keys() {
        unsafe {
            let _ = RegisterHotKey(Some(hwnd), id as i32, MOD_NOREPEAT, key);
        }
    }
}

pub fn unregister_picker(hwnd: HWND) {
    for (id, _) in picker_keys() {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), id as i32);
        }
    }
}

/// The action of a `WM_HOTKEY` with this id.
pub fn action(id: usize) -> Option<Action> {
    match id {
        ESCAPE => return Some(Action::Dismiss),
        DIGIT..ESCAPE => return Some(Action::Digit((id - DIGIT) as u8)),
        _ => {}
    }
    KEYS.get(id.checked_sub(1)?).map(|(a, _)| *a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registered_id_has_an_action() {
        assert_eq!(action(0), None);
        assert_eq!(action(1), Some(Action::Toggle));
        assert_eq!(action(2), Some(Action::Next));
        assert_eq!(action(3), Some(Action::Previous));
        assert_eq!(action(4), Some(Action::Picker));
        assert_eq!(action(5), Some(Action::Random));
        assert_eq!(action(6), None);
        let picker: Vec<_> = picker_keys().map(|(id, key)| (action(id).unwrap(), key)).collect();
        assert_eq!(picker[0], (Action::Digit(0), 0x30));
        assert_eq!(picker[9], (Action::Digit(9), 0x39));
        assert_eq!(picker[10], (Action::Dismiss, 0x1B));
        assert!(picker_keys().all(|(id, _)| id > KEYS.len()), "ids of their own");
    }
}
