//! The in-game picker: a few lines near the bottom of the monitor the game is on. It is an
//! ordinary topmost window that never takes the focus and lets the mouse through, so nothing
//! touches the game's process. Over exclusive fullscreen it cannot show; the keys still work.

use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// Sizes in DIPs.
const WIDTH: i32 = 280;
const LINE: i32 = 28;
const PAD: i32 = 12;
const ABOVE_BOTTOM: i32 = 96;

thread_local! {
    /// What the window shows; the window belongs to the thread that made it.
    static LINES: RefCell<Vec<Vec<u16>>> = const { RefCell::new(Vec::new()) };
}

/// Shows `lines` without taking the focus. `DestroyWindow` takes it away again.
pub fn show(lines: &[String]) -> Option<HWND> {
    LINES.set(lines.iter().map(|l| l.encode_utf16().collect()).collect());
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
        let screen = info.rcMonitor;
        let class = w!("GobyPicker");
        // Registered already after the first time, which is fine.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wndproc), lpszClassName: class, ..Default::default() });
        let style = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let (x, y) = (screen.left, screen.top);
        let hwnd = CreateWindowExW(style, class, PCWSTR::null(), WS_POPUP, x, y, 1, 1, None, None, None, None).ok()?;
        // Made on that monitor, so this is its scale.
        let dpi = GetDpiForWindow(hwnd) as i32;
        let px = |dips: i32| dips * dpi / 96;
        let (width, height) = (px(WIDTH), px(LINE * lines.len() as i32 + 2 * PAD));
        let x = screen.left + (screen.right - screen.left - width) / 2;
        let y = screen.bottom - height - px(ABOVE_BOTTOM);
        let corner = DWMWCP_ROUND;
        let size = size_of_val(&corner) as u32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, size);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 235, LWA_ALPHA);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        Some(hwnd)
    }
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let dpi = GetDpiForWindow(hwnd) as i32;
        let px = |dips: i32| dips * dpi / 96;
        let mut all = RECT::default();
        let _ = GetClientRect(hwnd, &mut all);
        let back = CreateSolidBrush(COLORREF(0x0020_2020));
        FillRect(dc, &all, back);
        let _ = DeleteObject(back.into());
        let font = CreateFontW(
            -px(15),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let old = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        LINES.with_borrow_mut(|lines| {
            for (i, line) in lines.iter_mut().enumerate() {
                let top = px(PAD) + i as i32 * px(LINE);
                let mut r = RECT { left: px(PAD + 4), top, right: all.right - px(PAD), bottom: top + px(LINE) };
                // A file's name may hold an "&", which is not a shortcut here.
                let how = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
                DrawTextW(dc, line, &mut r, how);
            }
        });
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(hwnd, &ps);
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_PAINT {
            paint(hwnd);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
