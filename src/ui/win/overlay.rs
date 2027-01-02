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
/// How much of the picker shows over the game, out of 255.
const ALPHA: u8 = 235;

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
        let (width, height) = size(lines.len(), dpi);
        let x = screen.left + (screen.right - screen.left - width) / 2;
        let y = screen.bottom - height - px(ABOVE_BOTTOM);
        let corner = DWMWCP_ROUND;
        let size = size_of_val(&corner) as u32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, size);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), ALPHA, LWA_ALPHA);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        Some(hwnd)
    }
}

/// How wide and high the picker is with `lines` lines, in pixels at `dpi`.
fn size(lines: usize, dpi: i32) -> (i32, i32) {
    (WIDTH * dpi / 96, (LINE * lines as i32 + 2 * PAD) * dpi / 96)
}

/// The picker's picture, filling `all` of `dc`.
unsafe fn draw(dc: HDC, all: RECT, dpi: i32, lines: &mut [Vec<u16>]) {
    unsafe {
        let px = |dips: i32| dips * dpi / 96;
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
        for (i, line) in lines.iter_mut().enumerate() {
            let top = px(PAD) + i as i32 * px(LINE);
            let mut r = RECT { left: px(PAD + 4), top, right: all.right - px(PAD), bottom: top + px(LINE) };
            // A file's name may hold an "&", which is not a shortcut here.
            let how = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
            DrawTextW(dc, line, &mut r, how);
        }
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
    }
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut all = RECT::default();
        let _ = GetClientRect(hwnd, &mut all);
        let dpi = GetDpiForWindow(hwnd) as i32;
        LINES.with_borrow_mut(|lines| draw(dc, all, dpi, lines));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws `lines` into memory as the picker does, and lays it over `game` the way the
    /// compositor would, with a margin round it. No window is made.
    fn picture(lines: &[&str], dpi: i32, game: impl Fn(i32, i32) -> u8) -> (i32, i32, Vec<u8>) {
        let (w, h) = size(lines.len(), dpi);
        let margin = 24;
        let (full_w, full_h) = (w + 2 * margin, h + 2 * margin);
        let mut out: Vec<u8> = (0..full_h)
            .flat_map(|y| (0..full_w).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let v = game(x, y);
                [v, v, v, 255]
            })
            .collect();
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(dc, bitmap.into());
            let mut wide: Vec<Vec<u16>> = lines.iter().map(|l| l.encode_utf16().collect()).collect();
            draw(dc, RECT { left: 0, top: 0, right: w, bottom: h }, dpi, &mut wide);
            let _ = GdiFlush();
            let drawn = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
            for (y, row) in drawn.chunks(w as usize * 4).enumerate() {
                let from = ((y + margin as usize) * full_w as usize + margin as usize) * 4;
                for (i, (under, &over)) in out[from..from + row.len()].iter_mut().zip(row).enumerate() {
                    if i % 4 != 3 {
                        *under = ((over as u32 * ALPHA as u32 + *under as u32 * (255 - ALPHA as u32)) / 255) as u8;
                    }
                }
            }
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
        }
        (full_w, full_h, out)
    }

    fn bmp(w: i32, h: i32, pixels: &[u8]) -> Vec<u8> {
        let mut out = b"BM".to_vec();
        out.extend((54 + pixels.len() as u32).to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(54u32.to_le_bytes());
        out.extend(40u32.to_le_bytes());
        out.extend(w.to_le_bytes());
        out.extend((-h).to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend([0; 24]);
        out.extend(pixels);
        out
    }

    /// `GOBY_RENDER_OUT=<folder> cargo test draws_the_picker -- --ignored`
    #[test]
    #[ignore = "writes pictures to look at, into GOBY_RENDER_OUT"]
    fn draws_the_picker() {
        let dir = std::env::var("GOBY_RENDER_OUT").expect("GOBY_RENDER_OUT");
        let english = [
            "1   Air horn",
            "2   Ba-dum-tss",
            "3   Sad trombone",
            "4   Wrong answer",
            "5   Ding",
            "6   Crickets",
            "7   Drum roll",
            "8   Boing",
            "9   A very long name of somebody's own sound file & more",
            "0   Random",
        ];
        let russian = [
            "1   Гудок",
            "2   Ба-дум-тсс",
            "3   Грустный тромбон",
            "4   Неверно",
            "5   Дзынь",
            "6   Сверчки",
            "7   Барабанная дробь",
            "8   Пружина",
            "9   Аплодисменты",
            "0   Случайный",
        ];
        // A bright sky with clouds, and a dark corridor.
        let bright = |x: i32, y: i32| if (x / 37 + y / 23) % 3 == 0 { 255 } else { 215 };
        let dark = |x: i32, y: i32| if (x / 37 + y / 23) % 3 == 0 { 45 } else { 12 };
        for (name, lines, dpi) in [("en", english, 96), ("ru", russian, 144)] {
            for (ground, (w, h, pixels)) in
                [("light", picture(&lines, dpi, bright)), ("dark", picture(&lines, dpi, dark))]
            {
                let path = format!("{dir}\\picker-{name}-{ground}.bmp");
                assert!(crate::files::write(&path, &bmp(w, h, &pixels)), "{path}");
            }
        }
    }
}
