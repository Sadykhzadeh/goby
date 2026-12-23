//! Updates in the window: a daily check in the background, and handing a verified download
//! to the installer. The checking itself, and everything that makes a download
//! trustworthy, is in `crate::update`; the card that offers it is shared with the website.

use crate::files::File;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindowVisible, KillTimer, PostMessageW, SW_SHOWNORMAL, SetTimer, WM_APP,
};
use windows::core::{HSTRING, w};

use super::desktop::Desktop;
use super::{Win, tray};
use crate::host::Host;
use crate::install;
use crate::lang::tr;
use crate::manifest::{due, retry_after};
use crate::settings::Settings;
use crate::ui::Updating;
use crate::update::{self, Checked};

/// Sent by the background threads when a check or a download has finished.
pub(super) const WM_UPDATE_CHECKED: u32 = WM_APP + 3;
pub(super) const WM_UPDATE_READY: u32 = WM_APP + 4;
/// The window timer that a check put off waits on; timer 1 is the window's frames.
pub(super) const CHECK_TIMER: usize = 2;

#[derive(Default)]
pub struct Inbox {
    checked: Option<Checked>,
    downloaded: Option<Option<(String, File)>>,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Runs `work` on a thread of its own and wakes the window with `msg` when it is done.
fn in_background(hwnd: HWND, msg: u32, work: Box<dyn FnOnce() + Send>) {
    let raw = hwnd.0 as isize;
    crate::spawn(Box::new(move || {
        work();
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as _)), msg, WPARAM(0), LPARAM(0));
        }
    }));
}

/// Starts the daily check, or puts it off by `delay`, as after start-up so it never competes
/// with the audio. The timer asks here again, so a check switched off meanwhile is not made.
pub(super) fn check(host: &mut Desktop, settings: &Settings, delay: Duration) {
    unsafe {
        let _ = KillTimer(Some(host.hwnd), CHECK_TIMER);
    }
    if !settings.updates || !due(now(), settings.update_checked) {
        return;
    }
    if !delay.is_zero() {
        unsafe { SetTimer(Some(host.hwnd), CHECK_TIMER, delay.as_millis() as u32, None) };
        return;
    }
    let inbox = host.inbox.clone();
    in_background(
        host.hwnd,
        WM_UPDATE_CHECKED,
        Box::new(move || {
            let found = update::check();
            if let Ok(mut inbox) = inbox.lock() {
                inbox.checked = Some(found);
            }
        }),
    );
}

/// The installed copy downloads and installs the update; a portable one, which Goby does
/// not manage, is sent to the release page instead.
pub(super) fn install(host: &mut Desktop) {
    let Some(m) = host.manifest.clone() else { return };
    if !install::is_installed_copy() {
        install::launch(w!("https://github.com/Sadykhzadeh/goby/releases/latest"), "", None, SW_SHOWNORMAL);
        return;
    }
    let inbox = host.inbox.clone();
    in_background(
        host.hwnd,
        WM_UPDATE_READY,
        Box::new(move || {
            let file = update::download(&m);
            if let Ok(mut inbox) = inbox.lock() {
                inbox.downloaded = Some(file);
            }
        }),
    );
}

impl Win {
    pub(super) fn update_checked(&mut self) {
        let Some(found) = self.host.inbox.lock().ok().and_then(|mut i| i.checked.take()) else { return };
        // Asked before the network was up: ask again shortly, not a day later.
        if found == Checked::Unanswered {
            let delay = retry_after(self.host.unanswered);
            self.host.unanswered += 1;
            self.host.check_for_update(&self.settings, delay);
            return;
        }
        self.host.unanswered = 0;
        self.settings.update_checked = now();
        self.settings.save();
        let Checked::Newer(m) = found else { return };
        let hidden = unsafe { !IsWindowVisible(self.host.hwnd).as_bool() };
        if hidden && self.host.tray_icon {
            let title = format!("Goby {}", update::show(m.version));
            tray::notify(self.host.hwnd, &title, tr!("update.notify"));
        }
        self.update = Some(update::show(m.version));
        self.host.manifest = Some(m);
        self.dirty = true;
    }

    /// Starts the verified download as the installer. It closes this copy, puts itself in
    /// its place and starts it again; the file stays locked against writes until then.
    pub(super) fn update_ready(&mut self) {
        let Some(done) = self.host.inbox.lock().ok().and_then(|mut i| i.downloaded.take()) else { return };
        // The lock goes at the end of the closure, once the installer has started.
        let started = done
            .is_some_and(|(path, _lock)| install::launch(&HSTRING::from(path), "--install --run", None, SW_SHOWNORMAL));
        if !started {
            self.updating = Updating::Failed;
            self.dirty = true;
        }
    }
}

pub(super) fn inbox() -> Arc<Mutex<Inbox>> {
    Arc::new(Mutex::new(Inbox::default()))
}
