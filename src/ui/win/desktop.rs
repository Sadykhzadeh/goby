//! What the window asks of Windows: WASAPI devices and the engine, the programs' microphone
//! routing, the shell, the registry and updates.

use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

use super::overlay;
use super::updates::{self, Inbox};
use crate::board::Command;
use crate::engine::{self, Engine, Shared};
use crate::gfx::Gfx;
use crate::host::{AppState, Endpoint, Host, Link, MicApp, Pinned, SCOPE_LEN};
use crate::settings::Settings;
use crate::{apps, decode, files, hotkeys, install, policy, sounds};

pub struct Desktop {
    pub hwnd: HWND,
    pub gfx: Option<Gfx>,
    pub mica: bool,
    /// Milliseconds between timer ticks: a frame while shown, much slower otherwise.
    pub pace: u32,
    started: Instant,
    shared: Arc<Shared>,
    engine: Engine,
    /// Processes already pinned to Goby, so each is asked only once, and the cable path
    /// they were pinned to: a different cable starts the cache over.
    pinned: Vec<u32>,
    pinned_to: String,
    /// The notification-area icon is up, and the tip it shows.
    pub tray_icon: bool,
    pub tray_tip: String,
    /// The window was maximised when it was last closed: its next first show maximises it.
    pub start_maximized: bool,
    /// A newer verified release, and the mailbox of the threads that check and download.
    pub manifest: Option<crate::update::Manifest>,
    pub inbox: Arc<Mutex<Inbox>>,
    /// Update checks in a row that no host answered.
    pub unanswered: u32,
    sounds: Arc<Clips>,
    /// A file the last attempt to play could not read, until the window takes note.
    unreadable: Arc<Mutex<Option<String>>>,
    /// The in-game picker while it is up.
    overlay: Option<HWND>,
}

impl Desktop {
    pub fn new(hwnd: HWND) -> Desktop {
        let shared = Arc::new(Shared::default());
        Desktop {
            hwnd,
            gfx: None,
            mica: false,
            pace: 0,
            started: Instant::now(),
            engine: Engine::new(shared.clone()),
            shared,
            pinned: Vec::new(),
            pinned_to: String::new(),
            tray_icon: false,
            tray_tip: String::new(),
            start_maximized: false,
            manifest: None,
            inbox: updates::inbox(),
            unanswered: 0,
            sounds: Arc::default(),
            unreadable: Arc::default(),
            overlay: None,
        }
    }

    fn shell_open(&self, target: PCWSTR) {
        unsafe {
            ShellExecuteW(Some(self.hwnd), w!("open"), target, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

/// Every sound played so far, ready to play again. The audio thread gets a handle and the one
/// here stays, so that thread never frees a clip.
#[derive(Default)]
struct Clips(Mutex<ClipList>);

#[derive(Default)]
struct ClipList(Vec<(String, u64, Arc<[f32]>)>);

/// How many samples stay decoded for playing again: 32 MiB of them, about three minutes.
const CLIPS_KEPT: usize = (32 << 20) / size_of::<f32>();

impl ClipList {
    fn get(&self, key: &str, size: u64) -> Option<Arc<[f32]>> {
        self.0.iter().find(|(k, s, _)| k == key && *s == size).map(|(.., clip)| clip.clone())
    }

    fn keep(&mut self, key: &str, size: u64, clip: Arc<[f32]>) -> Arc<[f32]> {
        // Pressed again while it was being made, it is here already.
        if let Some(there) = self.get(key, size) {
            return there;
        }
        // What an older file of this name left goes once the mixer is done with it.
        self.0.retain(|(k, _, old)| k != key || Arc::strong_count(old) > 1);
        self.0.push((key.into(), size, clip.clone()));
        // The oldest make room, but never one the mixer still holds: dropped here, it would
        // be freed on the audio thread.
        let mut total: usize = self.0.iter().map(|(.., c)| c.len()).sum();
        self.0.retain(|(.., c)| {
            let goes = total > CLIPS_KEPT && Arc::strong_count(c) == 1;
            if goes {
                total -= c.len();
            }
            !goes
        });
        clip
    }
}

fn lock(clips: &Clips) -> MutexGuard<'_, ClipList> {
    clips.0.lock().unwrap_or_else(|e| e.into_inner())
}

fn sounds_dir() -> Option<String> {
    Settings::dir().map(|dir| format!("{dir}\\sounds"))
}

/// What the mixer tells sounds apart by (FNV-1a).
fn id(key: &str) -> u64 {
    key.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

impl Host for Desktop {
    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    fn animations(&self) -> bool {
        super::animations_on()
    }

    fn language(&self) -> String {
        install::display_language()
    }

    fn save(&self, settings: &Settings) {
        settings.save();
    }

    fn devices(&mut self, capture: bool) -> Vec<Endpoint> {
        engine::list(capture)
    }

    fn default_device(&mut self, capture: bool) -> Option<Endpoint> {
        engine::default_endpoint(capture)
    }

    fn cable(&mut self) -> Option<(Endpoint, Endpoint)> {
        engine::cable()
    }

    fn name_cable(&mut self, play: &Endpoint, record: &Endpoint) {
        let exe = crate::files::current_exe().unwrap_or_default();
        let args = format!("--name-cable \"{}\" \"{}\"", play.id, record.id);
        let (exe, args) = (HSTRING::from(exe), HSTRING::from(args));
        unsafe {
            ShellExecuteW(
                Some(self.hwnd),
                w!("runas"),
                PCWSTR(exe.as_ptr()),
                PCWSTR(args.as_ptr()),
                PCWSTR::null(),
                SW_HIDE,
            );
        }
    }

    fn start(&mut self, mic: &str, exclusive: bool, outputs: &[String]) {
        self.engine.start(mic, exclusive, outputs);
    }

    fn started(&mut self) -> Option<Result<(), String>> {
        self.engine.started()
    }

    fn stop(&mut self) {
        self.engine.stop();
    }

    fn running(&self) -> bool {
        self.engine.running()
    }

    fn failed(&self) -> bool {
        self.engine.failed()
    }

    fn monitor_failed(&self) -> bool {
        self.engine.monitor_failed()
    }

    fn exclusive(&self) -> bool {
        self.shared.mic_exclusive.load(Relaxed)
    }

    fn voice(&self, voice: usize, tone: f32, volume: f32) {
        self.shared.set(voice, tone, volume);
    }

    fn mic(&self, gain_db: f32, gate_db: Option<f32>, dry_mix: f32, enabled: bool) {
        self.shared.set_mic(gain_db, gate_db, dry_mix, enabled);
    }

    fn latency_ms(&self) -> f32 {
        self.shared.latency_ms()
    }

    fn scope(&mut self, raw: &mut [f32; SCOPE_LEN], voiced: &mut [f32; SCOPE_LEN]) -> bool {
        self.shared.scope(raw, voiced);
        true
    }

    fn own_sounds(&mut self) -> Option<Vec<String>> {
        let mut names = files::list(&sounds_dir()?);
        names.retain(|name| decode::is_sound(name));
        names.sort_by_cached_key(|name| name.to_ascii_lowercase());
        Some(names)
    }

    fn add_sounds(&mut self) {
        let Some(dir) = sounds_dir() else { return };
        let _ = files::create_dirs(&dir);
        self.shell_open(PCWSTR(HSTRING::from(dir).as_ptr()));
    }

    fn play(&mut self, key: &str) {
        // Nobody would hear it, and it must not go off when the voice comes back.
        if !self.engine.running() {
            return;
        }
        let built_in = (0..sounds::COUNT).find(|&i| sounds::key(i) == key);
        // The size tells a file that was replaced under the same name.
        let (path, size) = match built_in {
            Some(_) => (String::new(), 0),
            None => {
                let Some(path) = sounds_dir().map(|dir| format!("{dir}\\{key}")) else { return };
                let Some(size) = files::size(&path) else {
                    *self.unreadable.lock().unwrap_or_else(|e| e.into_inner()) = Some(key.into());
                    return;
                };
                (path, size)
            }
        };
        if let Some(clip) = lock(&self.sounds).get(key, size) {
            self.shared.sound(Command::Play { id: id(key), clip });
            return;
        }
        // Making or reading a sound takes long enough to hold up the window.
        let (cache, shared, key) = (self.sounds.clone(), self.shared.clone(), key.to_string());
        let unreadable = self.unreadable.clone();
        let era = shared.era();
        crate::spawn(Box::new(move || {
            let samples = match built_in {
                Some(i) => Some(sounds::render(i, engine::RATE)),
                None => decode::decode(&path, engine::RATE),
            };
            let Some(samples) = samples else {
                *unreadable.lock().unwrap_or_else(|e| e.into_inner()) = Some(key);
                return;
            };
            let clip = lock(&cache).keep(&key, size, samples.into());
            shared.sound_in(era, Command::Play { id: id(&key), clip });
        }));
    }

    fn unreadable(&mut self) -> Option<String> {
        self.unreadable.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    fn stop_sounds(&mut self) {
        self.shared.sound(Command::Stop);
    }

    fn picker(&mut self, lines: Option<&[String]>) {
        hotkeys::unregister_picker(self.hwnd);
        if let Some(window) = self.overlay.take() {
            unsafe {
                let _ = DestroyWindow(window);
            }
        }
        if let Some(lines) = lines {
            self.overlay = overlay::show(lines);
            hotkeys::register_picker(self.hwnd);
        }
    }

    fn sound_volume(&self, volume: f32) {
        self.shared.set_sound_volume(volume);
    }

    fn recent_apps(&mut self) -> Vec<MicApp> {
        apps::recent()
    }

    fn pin(
        &mut self,
        record: &str,
        routed: &[String],
        unroute: &mut Vec<String>,
        paths: &mut Vec<(String, String)>,
        watching: bool,
    ) -> Pinned {
        let ours = policy::capture_interface_path(record);
        if ours != self.pinned_to {
            self.pinned.clear();
            self.pinned_to = ours.clone();
        }
        // Listing every process takes 4 to 6 ms of kernel time; with no program to pin or
        // hand back, nothing below looks at it.
        let idle = routed.is_empty() && unroute.is_empty();
        let snapshot = if idle { Vec::new() } else { apps::processes() };
        self.pinned.retain(|pid| snapshot.iter().any(|(_, p)| p == pid));

        // A chosen program Windows has not listed yet still has an icon on disk.
        for exe in routed {
            if !paths.iter().any(|(e, _)| e == exe)
                && let Some(path) = apps::pids_of(&snapshot, exe).into_iter().find_map(apps::exe_path)
            {
                paths.push((exe.clone(), path));
            }
        }
        // Which microphone each chosen program really records from at this moment: the
        // per-app default only reaches programs that use the default, and one with its own
        // microphone setting is the case worth saying out loud. Asking every microphone for
        // its sessions takes 3 to 5 ms, and only the Programs page shows the answer.
        let live = watching.then(|| {
            let sessions = if routed.is_empty() { Vec::new() } else { engine::recording() };
            let (mut live, mut elsewhere) = (Vec::new(), Vec::new());
            for exe in routed {
                let pids = apps::pids_of(&snapshot, exe);
                let mine = sessions.iter().filter(|(pid, _)| pids.contains(pid));
                live.push(mine.clone().any(|(_, ep)| ep.id == record));
                elsewhere.push(
                    mine.into_iter()
                        .find(|(_, ep)| ep.id != record)
                        .map(|(_, ep)| super::super::short(&ep.name).to_string()),
                );
            }
            (live, elsewhere)
        });

        let mut states = Vec::with_capacity(routed.len());
        for exe in routed {
            let pids = apps::pids_of(&snapshot, exe);
            let mut pinned = pids.iter().any(|p| self.pinned.contains(p));
            // One success covers the whole program; Windows stores the choice per program.
            for pid in pids.iter().filter(|_| !pinned) {
                let already = policy::app_route(*pid).is_ok_and(|now| now.eq_ignore_ascii_case(&ours));
                if already || policy::route_app(*pid, Some(record)).is_ok() {
                    pinned = true;
                    self.pinned.push(*pid);
                    break;
                }
            }
            states.push(match (pids.is_empty(), pinned) {
                (true, _) => AppState::Waiting,
                (false, true) => AppState::OnGoby,
                (false, false) => AppState::Pending,
            });
        }

        // Hand removed programs back to the default mic once they run; a program that is
        // no longer on Goby has nothing to undo.
        unroute.retain(|exe| {
            for pid in apps::pids_of(&snapshot, exe) {
                match policy::app_route(pid) {
                    Ok(now) if !now.eq_ignore_ascii_case(&ours) => return false,
                    Ok(_) if policy::route_app(pid, None).is_ok() => return false,
                    _ => {}
                }
            }
            true
        });
        Pinned { states, live }
    }

    fn repin(&mut self) {
        self.pinned.clear();
    }

    fn icon(&self, path: &str, px: u32) -> Option<Vec<u8>> {
        apps::icon_pixels(path, px as i32)
    }

    fn open(&mut self, link: Link) {
        match link {
            Link::Author => self.shell_open(w!("https://azer.one")),
            Link::Cable => self.shell_open(w!("https://vb-audio.com/Cable/")),
            Link::Downloads => {
                install::launch(w!("explorer.exe"), "shell:Downloads", None, SW_SHOWNORMAL);
            }
        }
    }

    fn capture(&mut self, on: bool) {
        unsafe {
            if on {
                SetCapture(self.hwnd);
            } else {
                let _ = ReleaseCapture();
            }
        }
    }

    fn autostart(&self) -> bool {
        install::starts_with_windows()
    }

    fn set_autostart(&mut self, on: bool) {
        install::set_start_with_windows(on);
    }

    fn hotkeys(&mut self, on: bool) -> bool {
        hotkeys::unregister(self.hwnd);
        !on || hotkeys::register(self.hwnd)
    }

    fn check_for_update(&mut self, settings: &Settings, delay: Duration) {
        updates::check(self, settings, delay);
    }

    fn update(&mut self) {
        updates::install(self);
    }

    fn installed(&self) -> bool {
        install::is_installed_copy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_sounds_are_bounded_and_one_per_name_but_none_in_use_is_let_go() {
        let clip = |n: usize| -> Arc<[f32]> { vec![0.0; n].into() };
        let mut list = ClipList::default();
        let playing = list.keep("playing", 1, clip(CLIPS_KEPT / 2));
        drop(list.keep("old", 1, clip(CLIPS_KEPT / 4)));
        drop(list.keep("newer", 1, clip(CLIPS_KEPT / 4)));
        assert_eq!(list.0.len(), 3, "all of them fit");
        drop(list.keep("newest", 1, clip(CLIPS_KEPT / 4)));
        let names: Vec<&str> = list.0.iter().map(|(k, ..)| k.as_str()).collect();
        assert_eq!(names, ["playing", "newer", "newest"], "the oldest not in use made room");
        // Made twice, kept once.
        let first = list.keep("newest", 1, clip(8));
        assert_eq!(first.len(), CLIPS_KEPT / 4);
        assert_eq!(list.0.len(), 3);
        drop(playing);
    }
}
