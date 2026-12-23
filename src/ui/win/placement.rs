//! Where the window opens: the place it was last hidden or closed at, if that is still
//! somewhere someone can reach it.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, SPI_GETWORKAREA, SW_HIDE, SW_SHOWMAXIMIZED, SetWindowPlacement, SystemParametersInfoW,
    WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
};

use super::Win;
use crate::reach::{fit, grab_area, reachable};
use crate::settings::Placement;

/// Window placements count from the primary monitor's work area, not from the screen's corner.
fn origin() -> (i32, i32) {
    let mut work = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), Default::default());
    }
    (work.left, work.top)
}

/// Where the window is now, from `GetWindowPlacement`: its normal rectangle even when it
/// is maximised or minimised.
fn current(hwnd: HWND) -> Option<Placement> {
    let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(hwnd, &mut wp).ok()? };
    let (ox, oy) = origin();
    let r = wp.rcNormalPosition;
    let maximized = wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 || wp.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0;
    Some(Placement { x: r.left + ox, y: r.top + oy, w: r.right - r.left, h: r.bottom - r.top, maximized })
}

/// Puts the still hidden window at `p`, or as near as the monitor there has room for, and says
/// where that is. It stays hidden, and maximising is left to the first show: setting a
/// maximised placement would show it now.
pub(super) fn restore(hwnd: HWND, p: Placement) -> Option<Placement> {
    let (l, t, r, b) = grab_area(&p);
    let grab = RECT { left: l, top: t, right: r, bottom: b };
    unsafe {
        let monitor = MonitorFromRect(&grab, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if monitor.is_invalid() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let w = info.rcWork;
        let work = (w.left, w.top, w.right, w.bottom);
        if !reachable(&p, &[work]) {
            return None;
        }
        let p = fit(p, work);
        let (ox, oy) = origin();
        let wp = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: SW_HIDE.0 as u32,
            ptMinPosition: POINT { x: -1, y: -1 },
            ptMaxPosition: POINT { x: -1, y: -1 },
            rcNormalPosition: RECT { left: p.x - ox, top: p.y - oy, right: p.x - ox + p.w, bottom: p.y - oy + p.h },
            ..Default::default()
        };
        SetWindowPlacement(hwnd, &wp).is_ok().then_some(p)
    }
}

impl Win {
    /// Notes where the window is, for the next start. Saved with the settings.
    pub(super) fn remember_window(&mut self) {
        // A window that was never shown since it started maximised-to-be is not maximised yet.
        let pending = self.host.start_maximized;
        let now = current(self.host.hwnd).map(|p| Placement { maximized: p.maximized || pending, ..p });
        self.settings.window = now.or(self.settings.window);
    }
}
