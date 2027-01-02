//! The window on the website: the app's own `ui` on the sample `demo` host, drawn by a
//! Canvas 2D context in docs/window.js. This file only passes calls across: drawing goes
//! out as imports, pointer, keys and frames come in as exports. Coordinates are DIPs.

use std::time::Duration;

use crate::demo::{self, DemoHost};
use crate::draw::{Align, Canvas, Color, Font, R, glyph};
use crate::host::{Hotkey, Key, Link, SCOPE_LEN};
use crate::lang::{tr, trf};
use crate::settings::write_decimal;
use crate::theme::Theme;
use crate::ui::{App, KeyAction, Popup, Switch};

// Named, because without a module newer toolchains leave these for the linker to find.
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn begin();
    fn fill(l: f32, t: f32, r: f32, b: f32, radius: f32, rgba: u32);
    fn stroke(l: f32, t: f32, r: f32, b: f32, radius: f32, rgba: u32, width: f32);
    fn circle(x: f32, y: f32, radius: f32, rgba: u32);
    fn line(xy: *const f32, n: usize, rgba: u32, width: f32);
    fn text(s: *const u8, len: usize, font: u32, l: f32, t: f32, r: f32, b: f32, align: u32, rgba: u32);
    fn shape(d: *const u8, len: usize, filled: bool, l: f32, t: f32, size: f32, rgba: u32);
    fn measure(s: *const u8, len: usize, font: u32) -> f32;
    fn clip(l: f32, t: f32, r: f32, b: f32);
    fn unclip();
    fn shift(dy: f32, opacity: f32);
    fn unshift();
    /// Opens a menu: labels separated by newlines, the checked one (or -1), and where.
    fn menu(labels: *const u8, len: usize, checked: i32, x: f32, y: f32);
    /// The lines of `status`, for the page to say aloud what changed in them.
    fn tell(lines: *const u8, len: usize);
}

fn rgba(c: Color) -> u32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    b(c.r) << 24 | b(c.g) << 16 | b(c.b) << 8 | b(c.a)
}

struct Web;

impl Canvas for Web {
    fn dpi(&self) -> f32 {
        96.0
    }
    fn fill(&self, r: R, radius: f32, c: Color) {
        unsafe { fill(r.l, r.t, r.r, r.b, radius, rgba(c)) }
    }
    fn stroke(&self, r: R, radius: f32, c: Color, width: f32) {
        unsafe { stroke(r.l, r.t, r.r, r.b, radius, rgba(c), width) }
    }
    fn circle(&self, x: f32, y: f32, radius: f32, c: Color) {
        unsafe { circle(x, y, radius, rgba(c)) }
    }
    fn line(&self, pts: &[(f32, f32)], c: Color, width: f32) {
        let xy: Vec<f32> = pts.iter().flat_map(|&(x, y)| [x, y]).collect();
        unsafe { line(xy.as_ptr(), pts.len(), rgba(c), width) }
    }
    fn text(&self, s: &str, f: Font, r: R, align: Align, c: Color) {
        unsafe { text(s.as_ptr(), s.len(), f as u32, r.l, r.t, r.r, r.b, align as u32, rgba(c)) }
    }
    fn icon(&self, code: u16, f: Font, r: R, c: Color) {
        let size = if f == Font::Icon12 { 12.0 } else { 16.0 };
        let (l, t) = (r.l + (r.w() - size) / 2.0, r.t + (r.h() - size) / 2.0);
        for (filled, d) in glyph::shape(code) {
            unsafe { shape(d.as_ptr(), d.len(), *filled, l, t, size, rgba(c)) }
        }
    }
    fn measure(&self, s: &str, f: Font) -> f32 {
        unsafe { measure(s.as_ptr(), s.len(), f as u32) }
    }
    fn picture(&self, _: &str, _: u32, _: &mut dyn FnMut() -> Option<Vec<u8>>, _: R) -> bool {
        false
    }
    fn clip(&self, r: R) {
        unsafe { clip(r.l, r.t, r.r, r.b) }
    }
    fn unclip(&self) {
        unsafe { unclip() }
    }
    fn shift(&self, dy: f32, opacity: f32) {
        unsafe { shift(dy, opacity) }
    }
    fn unshift(&self) {
        unsafe { unshift() }
    }
}

struct State {
    app: App<DemoHost>,
    popup: Option<Popup>,
    last_tick: f64,
}

static mut STATE: Option<State> = None;

#[allow(static_mut_refs)]
fn state() -> &'static mut State {
    unsafe { STATE.as_mut().expect("ui_start first") }
}

fn app() -> &'static mut App<DemoHost> {
    &mut state().app
}

/// Where the page writes the browser's language, `navigator.language`, before `ui_start`.
static mut LANGUAGE: [u8; 35] = [0; 35];

#[unsafe(no_mangle)]
pub extern "C" fn ui_language() -> *mut u8 {
    (&raw mut LANGUAGE).cast()
}

/// Starts the window at `w`×`h` DIPs. `still` asks for no motion, and the first `language`
/// bytes of `ui_language` name the browser's language.
#[unsafe(no_mangle)]
pub extern "C" fn ui_start(w: f32, h: f32, still: bool, language: usize) {
    // Windows' gold accent, the amber of the site, on the dark theme.
    let theme = Theme::new(true, [0xFFE38C, 0xFFB900, 0xF7A100, 0xD18A00, 0x9A6400, 0x6E4500, 0x412700]);
    let mut host = DemoHost::default();
    host.animations = !still;
    let tag = unsafe { LANGUAGE };
    host.language = std::str::from_utf8(&tag[..language.min(tag.len())]).unwrap_or("").to_string();
    let mut app = App::new(host, demo::settings(), theme, 96.0);
    app.still = still;
    app.shown = true;
    app.resize(w, h);
    unsafe { STATE = Some(State { app, popup: None, last_tick: f64::MIN }) };
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_resize(w: f32, h: f32) {
    app().resize(w, h);
}

/// One animation frame at `now` ms; `heard` says the microphone samples are new. Animates at
/// the page's frame rate, ticks the rest at the app's 30 per second and draws when something
/// changed. True while frames are wanted.
#[unsafe(no_mangle)]
pub extern "C" fn ui_frame(now: f64, heard: bool) -> bool {
    let s = state();
    s.app.host.clock = Duration::from_secs_f64(now.max(0.0) / 1000.0);
    s.app.host.fresh |= heard;
    s.app.advance();
    let due = now - s.last_tick >= 32.0;
    if due {
        s.last_tick = now;
        s.app.housekeep();
    }
    let drew = s.app.dirty;
    if drew {
        unsafe { begin() };
        s.app.draw(&Web);
        s.app.dirty = false;
    }
    drew || !due || s.app.moving()
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_move(x: f32, y: f32) {
    app().moved((x, y));
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_leave() {
    app().left();
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_down(x: f32, y: f32, double: bool) {
    if let Some(p) = app().down((x, y), double) {
        show(p);
    }
}

/// Has the page open the menu a click or a key asked for.
fn show(p: Popup) {
    let labels = p.labels.join("\n");
    unsafe { menu(labels.as_ptr(), labels.len(), p.checked.map_or(-1, |c| c as i32), p.at.0, p.at.1) };
    state().popup = Some(p);
}

/// The open menu closed on item `i`, or on nothing when `i` is negative.
#[unsafe(no_mangle)]
pub extern "C" fn ui_menu(i: i32) {
    let s = state();
    let Some(p) = s.popup.take() else { return };
    let key = usize::try_from(i).ok().and_then(|i| p.keys.get(i).cloned());
    s.app.menu_done(p.pick, key);
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_up() {
    app().up();
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_right(x: f32, y: f32) {
    if let Some(p) = app().right_click((x, y)) {
        show(p);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_drag_scroll(x: f32, y: f32, dy: f32) -> bool {
    app().drag_scroll((x, y), dy)
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_draggable(x: f32, y: f32) -> bool {
    app().draggable_at((x, y))
}

/// The keys of the window, numbered as docs/window.js lists them. False leaves the key to the
/// page: also for a Tab past either end, which goes on to what is around the window.
#[unsafe(no_mangle)]
pub extern "C" fn ui_key(k: u32) -> bool {
    let keys = [
        Key::Left,
        Key::Right,
        Key::Up,
        Key::Down,
        Key::Home,
        Key::End,
        Key::Escape,
        Key::Back,
        Key::Star,
        Key::Tab,
        Key::BackTab,
        Key::Enter,
        Key::Space,
    ];
    let Some(&key) = keys.get(k as usize).filter(|k| !app().tab_leaves(**k)) else { return false };
    match app().key(key) {
        KeyAction::Ignored => return false,
        KeyAction::Handled => {}
        KeyAction::Menu(p) => show(p),
    }
    true
}

/// Gives the page the chosen voice and the sliders in words, for a screen reader: it cannot
/// see what a key did on a canvas.
#[unsafe(no_mangle)]
pub extern "C" fn ui_tell() {
    let lines = status(app());
    unsafe { tell(lines.as_ptr(), lines.len()) };
}

/// The voice, then each slider with its value, always on the same line of its own. The gate's
/// is empty while the gate is off.
fn status(a: &App<DemoHost>) -> String {
    let p = a.host.params.get();
    let voice = crate::voices::ALL[p.voice].name();
    let voice = if p.enabled { voice.to_string() } else { format!("{voice}. {}", tr!("scope.off")) };
    let signed = |v: f32| if v > 0.0 { format!("+{}", write_decimal(v)) } else { write_decimal(v) };
    let percent = |v: f32| format!("{} %", write_decimal((v * 100.0).round()));
    let db = |v: f32| trf!("unit.db", &[("value", &signed(v))]);
    [
        voice,
        format!("{} {}", tr!("quick.pitch"), trf!("unit.semitones", &[("value", &signed(p.tone))])),
        format!("{} {}", tr!("quick.volume"), percent(p.volume)),
        format!("{} {}", tr!("settings.mix"), percent(p.dry_mix)),
        format!("{} {}", tr!("settings.gain"), db(p.gain_db)),
        if p.gate_db.is_nan() { String::new() } else { format!("{} {}", tr!("settings.gate_db"), db(p.gate_db)) },
    ]
    .join("\n")
}

/// The keyboard focus left the window for another part of the page.
#[unsafe(no_mangle)]
pub extern "C" fn ui_blur() {
    app().blur();
}

/// Ctrl+Alt+G (0), Page Down (1), Page Up (2), R (3), when the hotkeys switch is on.
#[unsafe(no_mangle)]
pub extern "C" fn ui_hotkey(k: u32) -> bool {
    let a = app();
    let action = [Hotkey::Toggle, Hotkey::Next, Hotkey::Previous, Hotkey::Random].get(k as usize).copied();
    let on = a.host.hotkeys;
    if let Some(action) = action.filter(|_| on) {
        a.hotkey(action);
    }
    on
}

/// The samples of the sound last asked for, for the page to play.
static mut SOUND: Vec<f32> = Vec::new();

/// What the last event asked of the soundboard: nothing (-1), silence (0), or to play this
/// many samples at 48 kHz from `ui_sound_data`.
#[unsafe(no_mangle)]
pub extern "C" fn ui_sound() -> i32 {
    let samples = sound(app()).map(|s| {
        let n = s.len() as i32;
        unsafe { SOUND = s };
        n
    });
    samples.unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_sound_data() -> *const f32 {
    unsafe { (*(&raw const SOUND)).as_ptr() }
}

/// The sound asked for since the last call, at the board's volume; empty to stop.
fn sound(a: &mut App<DemoHost>) -> Option<Vec<f32>> {
    let key = a.host.played.pop()?;
    a.host.played.clear();
    let volume = a.host.sound_volume.get();
    let i = (0..crate::sounds::COUNT).find(|&i| crate::sounds::key(i) == key);
    let samples = i.map_or_else(Vec::new, |i| crate::sounds::render(i, 48_000));
    Some(samples.into_iter().map(|s| (s * volume).clamp(-1.0, 1.0)).collect())
}

/// Hear yourself on or off, from the page's own button.
#[unsafe(no_mangle)]
pub extern "C" fn ui_monitor(on: bool) {
    monitor(app(), on);
}

fn monitor(a: &mut App<DemoHost>, on: bool) {
    if a.is_on(Switch::Monitor) != on {
        a.flip(Switch::Monitor);
    }
    // With Output on the speakers the voice is heard without the switch, but the page's button
    // has to stop the microphone all the same.
    if !on {
        a.host.live = false;
    }
}

/// What the page has to act on after an event: the voice should be heard (bit 0), and a
/// link to open (bits 8 and up: 1 author, 2 VB-Cable).
#[unsafe(no_mangle)]
pub extern "C" fn ui_wants() -> u32 {
    let h = &mut app().host;
    let link = match h.opened.take() {
        Some(Link::Author) => 1,
        Some(Link::Cable) => 2,
        _ => 0,
    };
    h.live as u32 | link << 8
}

/// The voice and microphone settings for the audio worklet: voice, pitch, volume, gain,
/// gate (NaN for off), mix and the effect switch, as seven floats.
#[unsafe(no_mangle)]
pub extern "C" fn ui_params() -> *const f32 {
    static mut OUT: [f32; 7] = [0.0; 7];
    let p = app().host.params.get();
    unsafe {
        OUT = [p.voice as f32, p.tone, p.volume, p.gain_db, p.gate_db, p.dry_mix, p.enabled as u8 as f32];
        (&raw const OUT).cast()
    }
}

/// Where the page writes the microphone before and after the voice, `SCOPE_LEN` each.
#[unsafe(no_mangle)]
pub extern "C" fn ui_heard() -> *mut f32 {
    app().host.heard.as_mut_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_scope_len() -> usize {
    SCOPE_LEN
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_latency(ms: f32) {
    app().host.latency = ms;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    fn window(settings: Settings) -> App<DemoHost> {
        App::new(DemoHost::default(), settings, Theme::new(true, [0xFFB900; 7]), 96.0)
    }

    #[test]
    fn a_screen_reader_is_told_the_voice_and_the_sliders() {
        let settings = |lang: &str| Settings { lang: lang.into(), ..demo::settings() };
        let mut a = window(settings("en"));
        assert_eq!(
            status(&a),
            "Minion\nPitch 0 st\nVolume 100 %\nOriginal voice in mix 0 %\nGain 0 dB\nGate threshold -50 dB"
        );
        a.key(Key::Right);
        assert!(status(&a).starts_with("Robot\n"), "{}", status(&a));
        a.hotkey(Hotkey::Toggle);
        assert!(status(&a).starts_with("Robot. Effect off: your own voice goes through\n"), "{}", status(&a));
        let a = window(Settings { semitones: 3.0, gate: false, ..settings("ru") });
        assert!(status(&a).starts_with("Миньон\nТон +3 "), "{}", status(&a));
        assert!(status(&a).ends_with(" дБ\n"), "{}", status(&a));
    }

    #[test]
    fn a_sound_asked_for_is_handed_to_the_page_once() {
        let mut a = window(demo::settings());
        assert_eq!(sound(&mut a), None);
        a.hotkey(Hotkey::Random);
        let samples = sound(&mut a).expect("a sound");
        assert!(!samples.is_empty() && samples.iter().all(|s| s.abs() <= 1.0));
        assert_eq!(sound(&mut a), None);
    }

    #[test]
    fn the_pages_button_starts_and_stops_the_voice_wherever_it_is_sent() {
        for output in ["", "speakers"] {
            let mut a = window(Settings { output: output.into(), ..demo::settings() });
            for _ in 0..2 {
                monitor(&mut a, true);
                assert!(a.host.live, "{output:?}");
                monitor(&mut a, false);
                assert!(!a.host.live, "{output:?} keeps the microphone on");
            }
        }
    }
}
