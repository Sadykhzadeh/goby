//! Whether someone could still get hold of a window at a saved place: the rule behind opening
//! where Goby was last closed. The monitors are asked in ui/win/placement.rs; nothing here
//! calls Windows.

use crate::settings::Placement;

/// Left, top, right, bottom in screen pixels.
pub type Rect = (i32, i32, i32, i32);

/// How much of the window's top has to be on a monitor for it to be grabbed and dragged back.
const GRAB_W: i32 = 100;
const GRAB_H: i32 = 60;

/// The top of the window, the title bar and a little below it.
pub fn grab_area(p: &Placement) -> Rect {
    (p.x, p.y, p.x.saturating_add(p.w), p.y.saturating_add(GRAB_H.min(p.h)))
}

/// Whether a piece of the window's top at least `GRAB_W` by `GRAB_H` lies inside one of the
/// monitors' work areas. A window that is only partly on screen still counts; one with no
/// size, or whose monitor is gone, does not.
pub fn reachable(p: &Placement, work: &[Rect]) -> bool {
    if p.w < GRAB_W || p.h < GRAB_H {
        return false;
    }
    let (l, t, r, b) = grab_area(p);
    work.iter().any(|&(wl, wt, wr, wb)| r.min(wr) - l.max(wl) >= GRAB_W && b.min(wb) - t.max(wt) >= GRAB_H)
}

/// How much larger than the work area a window that fills it can be: Windows counts the
/// invisible borders it is resized by, some 8 pixels a side and more on a dense screen.
const BORDERS: i32 = 40;

/// The window at `p` made to fit the work area it opens on: along a side where it is larger,
/// as after closing it on a bigger monitor, it fills the work area. Anything else stays as it
/// was, even partly off the screen.
pub fn fit(p: Placement, work: Rect) -> Placement {
    let side = |at: i32, len: i32, from: i32, to: i32| {
        if len > (to - from).saturating_add(BORDERS) { (from, to - from) } else { (at, len) }
    };
    let (l, t, r, b) = work;
    let ((x, w), (y, h)) = (side(p.x, p.w, l, r), side(p.y, p.h, t, b));
    Placement { x, y, w, h, ..p }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMARY: Rect = (0, 0, 1920, 1040);
    const LEFT: Rect = (-1920, 0, 0, 1040);

    fn at(x: i32, y: i32, w: i32, h: i32) -> Placement {
        Placement { x, y, w, h, maximized: false }
    }

    #[test]
    fn a_window_on_screen_is_reachable() {
        assert!(reachable(&at(100, 100, 1000, 720), &[PRIMARY]));
        assert!(reachable(&at(0, 0, 1920, 1040), &[PRIMARY]));
    }

    #[test]
    fn a_window_from_a_larger_monitor_opens_inside_the_one_that_is_left() {
        // From a 4K monitor to a laptop: the title bar can be reached, the bottom could not.
        let big = at(200, 100, 3000, 1800);
        assert!(reachable(&big, &[PRIMARY]));
        assert_eq!(fit(big, PRIMARY), at(0, 0, 1920, 1040));
        assert_eq!(fit(at(-1700, 50, 900, 1500), LEFT), at(-1700, 0, 900, 1040), "too tall only");
        assert_eq!(fit(at(-1700, 50, 2500, 700), LEFT), at(-1920, 50, 1920, 700), "too wide only");
        let maximized = Placement { maximized: true, ..big };
        assert!(fit(maximized, PRIMARY).maximized);
        assert_eq!(fit(at(0, 0, i32::MAX, i32::MAX), PRIMARY), at(0, 0, 1920, 1040));
    }

    #[test]
    fn a_window_that_fits_opens_where_it_was_left() {
        for p in [
            at(100, 100, 1000, 720),
            at(1500, 700, 1000, 720),
            at(-7, 0, 1934, 1047), // the whole work area, with the borders it is resized by
        ] {
            assert_eq!(fit(p, PRIMARY), p);
        }
    }

    #[test]
    fn a_window_wholly_off_screen_is_not() {
        assert!(!reachable(&at(3000, 100, 1000, 720), &[PRIMARY]));
        assert!(!reachable(&at(100, 2000, 1000, 720), &[PRIMARY]));
        assert!(!reachable(&at(-1200, 100, 1000, 720), &[PRIMARY]));
        assert!(!reachable(&at(100, -800, 1000, 720), &[PRIMARY]));
    }

    #[test]
    fn a_window_hanging_off_an_edge_counts_while_enough_of_its_top_shows() {
        assert!(reachable(&at(1820, 100, 1000, 720), &[PRIMARY]), "exactly 100 px in");
        assert!(!reachable(&at(1821, 100, 1000, 720), &[PRIMARY]), "99 px in");
        assert!(reachable(&at(-900, 100, 1000, 720), &[PRIMARY]), "exactly 100 px in on the left");
        assert!(!reachable(&at(-901, 100, 1000, 720), &[PRIMARY]));
        assert!(reachable(&at(100, 980, 1000, 720), &[PRIMARY]), "exactly 60 px above the bottom");
        assert!(!reachable(&at(100, 981, 1000, 720), &[PRIMARY]), "the title bar is under the taskbar");
        assert!(!reachable(&at(100, -1, 1000, 720), &[PRIMARY]), "the title bar is above the screen");
    }

    #[test]
    fn a_monitor_that_is_gone_takes_its_windows_with_it() {
        let on_left = at(-1500, 100, 1000, 720);
        assert!(reachable(&on_left, &[LEFT, PRIMARY]));
        assert!(!reachable(&on_left, &[PRIMARY]));
        assert!(!reachable(&on_left, &[]));
    }

    #[test]
    fn negative_coordinates_on_a_left_monitor_are_fine() {
        assert!(reachable(&at(-1920, 0, 1000, 720), &[LEFT, PRIMARY]));
        assert!(reachable(&at(-1000, 0, 1000, 720), &[LEFT]));
        // Straddling the two monitors, with the title bar mostly on the left one.
        assert!(reachable(&at(-500, 10, 1000, 720), &[LEFT]));
        assert!(reachable(&at(-500, 10, 1000, 720), &[PRIMARY]));
    }

    #[test]
    fn a_window_with_no_size_is_never_reachable() {
        for (w, h) in [(0, 0), (0, 720), (1000, 0), (-1000, 720), (1000, -720), (99, 720), (1000, 59)] {
            assert!(!reachable(&at(100, 100, w, h), &[PRIMARY]), "{w}x{h}");
        }
    }

    #[test]
    fn huge_values_do_not_overflow() {
        assert!(!reachable(&at(i32::MAX, i32::MAX, i32::MAX, i32::MAX), &[PRIMARY]));
        assert!(!reachable(&at(i32::MIN, i32::MIN, i32::MAX, i32::MAX), &[PRIMARY]));
        assert!(reachable(&at(0, 0, i32::MAX, i32::MAX), &[PRIMARY]));
    }

    #[test]
    fn a_saved_value_that_is_broken_leaves_nothing_to_restore() {
        for bad in ["", "1,2,3", "x,y,w,h,0", "1,2,0,0,0", "1,2,-5,-5,1"] {
            assert_eq!(crate::settings::Settings::parse(&format!("window={bad}\n")).window, None, "{bad:?}");
        }
    }
}
