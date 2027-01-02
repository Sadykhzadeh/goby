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

/// The picker's keys are the digits 0 to 9 and then Esc. Each is taken with every mix of Ctrl,
/// Shift and Alt, as a player walking or crouching holds them down: its ids start at `PICKER`,
/// eight to a key, and the last three bits of one are the `MOD_*` flags held.
const PICKER: usize = 16;
const ESCAPE: usize = 10;
const MIXES: usize = 8;

/// (id, modifiers, virtual key) of everything the picker takes.
fn picker_keys() -> impl Iterator<Item = (usize, u32, u32)> {
    (0..=ESCAPE).flat_map(|k| {
        let key = if k == ESCAPE { VK_ESCAPE.0 as u32 } else { '0' as u32 + k as u32 };
        (0..MIXES).map(move |held| (PICKER + k * MIXES + held, held as u32, key))
    })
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

/// The digits and Esc, so that the game does not see them while the picker is up. A mix another
/// program holds is left to it.
pub fn register_picker(hwnd: HWND) {
    for (id, held, key) in picker_keys() {
        unsafe {
            let _ = RegisterHotKey(Some(hwnd), id as i32, HOT_KEY_MODIFIERS(held) | MOD_NOREPEAT, key);
        }
    }
}

pub fn unregister_picker(hwnd: HWND) {
    for (id, ..) in picker_keys() {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), id as i32);
        }
    }
}

/// The action of a `WM_HOTKEY` with this id.
pub fn action(id: usize) -> Option<Action> {
    if let Some(at) = id.checked_sub(PICKER) {
        return match at / MIXES {
            ESCAPE => Some(Action::Dismiss),
            k if k < ESCAPE => Some(Action::Digit(k as u8)),
            _ => None,
        };
    }
    KEYS.get(id.checked_sub(1)?).map(|(a, _)| *a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::MOD_SHIFT;

    #[test]
    fn every_registered_id_has_an_action() {
        assert_eq!(action(0), None);
        assert_eq!(action(1), Some(Action::Toggle));
        assert_eq!(action(2), Some(Action::Next));
        assert_eq!(action(3), Some(Action::Previous));
        assert_eq!(action(4), Some(Action::Picker));
        assert_eq!(action(5), Some(Action::Random));
        assert_eq!(action(6), None);
        let picker: Vec<_> = picker_keys().collect();
        assert_eq!(picker.len(), 11 * 8);
        for (id, held, key) in &picker {
            let want = match *key {
                0x1B => Action::Dismiss,
                digit => Action::Digit((digit - 0x30) as u8),
            };
            assert_eq!(action(*id), Some(want), "id {id}");
            assert_eq!(*held as usize, (id - PICKER) % 8);
            assert!(*id > KEYS.len(), "ids of their own");
        }
        // Each digit and Esc with nothing held, and with Ctrl, Shift and Alt in every mix.
        let mixes = |key: u32| picker.iter().filter(|p| p.2 == key).map(|p| p.1).collect::<Vec<_>>();
        for key in (0x30..=0x39).chain([0x1B]) {
            assert_eq!(mixes(key), [0, 1, 2, 3, 4, 5, 6, 7], "{key:#x}");
        }
        assert_eq!(MOD_ALT.0 | MOD_CONTROL.0 | MOD_SHIFT.0, 7);
        assert_eq!(action(PICKER + 11 * 8), None);
    }
}
