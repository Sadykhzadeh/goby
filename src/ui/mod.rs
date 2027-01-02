//! The window, laid out like Windows 11 Settings: cards, the accent colour, Segoe UI
//! Variable and a navigation rail. Everything here is the same in the app and on the
//! website: what the window shows, where, and what a click does. The system around it comes
//! through `Host`, and it is drawn on a `Canvas`. The app's Win32 window is in `win`.

use std::time::Duration;

use crate::draw::{Align, Canvas, Font, R, glyph};
use crate::fx::clamp;
use crate::host::{AppState, Endpoint, Host, Hotkey, Key, Link, MicApp, SCOPE_LEN};
use crate::lang::{self, tr, trf};
use crate::settings::{Preset, Settings, write_decimal};
use crate::theme::{Theme, argb, with_alpha};
use crate::voices::{self, Category};

mod controls;
mod input;
mod library;
mod pages;
mod sounds_page;
#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::run;

// Layout, in DIPs.
/// Default and smallest client sizes, in DIPs.
pub const WIDTH: f32 = 1000.0;
pub const HEIGHT: f32 = 720.0;
pub const MIN_W: f32 = 820.0;
pub const MIN_H: f32 = 560.0;
/// Gallery tiles never get narrower than this, so that the longest names fit between their
/// margins; extra width buys more columns.
const TILE_MIN_W: f32 = 172.0;
const TILE_GAP: f32 = 8.0;
/// Room on the right of a scrolling pane for its scrollbar.
const GUTTER: f32 = 12.0;
const TILE_H: f32 = 76.0;
const CARD_GAP: f32 = 4.0;
/// The settings page reads as one column, like Windows Settings, however wide the window.
const SETTINGS_W: f32 = 760.0;
/// Width of the navigation rail, as in a compact WinUI NavigationView.
const RAIL_W: f32 = 56.0;
/// Frames a list needs to settle after a click took something off it, about two thirds of a
/// second: longer than Windows' usual double click.
const SETTLE: u8 = 20;
/// The step the animations' rates are given for.
const TICK: Duration = Duration::from_millis(33);

/// The version shown in Settings. The website's build names the app's, not its own.
const VERSION: &str = match option_env!("GOBY_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Knob {
    Tone,
    Volume,
    Mix,
    Gain,
    Gate,
    /// How loud the soundboard is.
    Sound,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Switch {
    Effect,
    Gate,
    Monitor,
    Exclusive,
    Tray,
    Autostart,
    Hotkeys,
    Updates,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Mic,
    Out,
    Lang,
    /// The digit of the sound in `App::slotting`.
    Slot,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pane {
    Gallery,
    Settings,
}

/// One tile of the gallery: a catalog voice, or a voice someone saved with their own tuning.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fav {
    Voice(usize),
    Preset(usize),
}

/// Which voices the gallery shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shelf {
    All,
    Favorites,
    Group(Category),
}

/// The voices are the app; everything set once lives on its own page.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Voices,
    Sounds,
    Programs,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    None,
    Tile(usize),
    Tab(Shelf),
    /// The star on a voice tile.
    Star(usize),
    /// A saved voice (index into `settings.presets`), and the × that deletes it.
    Preset(usize),
    DropPreset(usize),
    /// Save the current voice with its pitch, volume and mix.
    SavePreset,
    /// Unfold or fold the advanced microphone settings.
    Advanced,
    /// Install the newer release, or open its page for a portable copy.
    Update,
    Slider(Knob),
    Toggle(Switch),
    Pick(Pick),
    /// The author's site.
    About,
    /// Take a chosen program (index into `settings.routed`) off the list.
    Remove(usize),
    /// Choose another program that should hear Goby.
    AddApp,
    Scrollbar(Pane),
    /// Go to a page: the navigation rail, or the "nobody hears Goby" hint.
    Nav(Page),
    /// A recent microphone user (index into `mic_apps`) to add with one click.
    Offer(usize),
    /// The settings page, where the microphone and the output are chosen.
    ChooseDevice,
    /// The VB-Cable download page.
    CableSite,
    /// The Downloads folder, where the cable's archive lands.
    Downloads,
    /// A sound's tile (index into `App::sounds`), and the row that silences them all.
    Sound(usize),
    StopSounds,
    AddSounds,
    /// The voice gallery as one keyboard stop; its arrows move within it. Never pointed at.
    Gallery,
}

impl Hit {
    /// Pressing it takes its own row off a list, and the ones after it close up.
    fn shifts_rows(self) -> bool {
        matches!(self, Hit::DropPreset(_) | Hit::Remove(_) | Hit::Offer(_))
    }
}

impl Knob {
    /// (minimum, maximum, step, reset value)
    fn range(self) -> (f32, f32, f32, f32) {
        match self {
            Knob::Tone => (-12.0, 12.0, 1.0, 0.0),
            Knob::Volume => (0.0, 2.0, 0.05, 1.0),
            Knob::Mix => (0.0, 1.0, 0.05, 0.0),
            Knob::Gain => (-12.0, 24.0, 1.0, 0.0),
            Knob::Gate => (-80.0, -10.0, 1.0, -50.0),
            Knob::Sound => (0.0, 2.0, 0.05, 1.0),
        }
    }
}

/// Where everything goes for the current window size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    /// The navigation rail on the left: Voices on top, Settings pinned to the bottom.
    nav_voices: R,
    nav_sounds: R,
    nav_programs: R,
    nav_settings: R,
    // The voices page.
    scope: R,
    quick: R,
    tabs: R,
    gallery: R,
    cols: usize,
    // The settings page: a title over one centred column.
    title: R,
    pane: R,
}

impl Layout {
    fn new(w: f32, h: f32) -> Layout {
        let (w, h) = (w.max(MIN_W), h.max(MIN_H));
        let nav_voices = R::new(4.0, 12.0, RAIL_W - 8.0, 40.0);
        let nav_sounds = R::new(4.0, nav_voices.b + 4.0, RAIL_W - 8.0, 40.0);
        let nav_programs = R::new(4.0, nav_sounds.b + 4.0, RAIL_W - 8.0, 40.0);
        let nav_settings = R::new(4.0, h - 12.0 - 40.0, RAIL_W - 8.0, 40.0);
        let left = RAIL_W + 8.0;
        let full = w - left - 24.0;
        let scope = R::new(left, 16.0, full, 120.0);
        let quick = R::new(left, scope.b + CARD_GAP * 2.0, full, 84.0);
        let tabs = R::new(left, quick.b + 12.0, full, 36.0);
        let gallery = R { l: left, t: tabs.b + 8.0, r: left + full, b: h - 16.0 };
        let cols = (((gallery.w() - GUTTER + TILE_GAP) / (TILE_MIN_W + TILE_GAP)) as usize).clamp(2, 10);
        let column = full.min(SETTINGS_W);
        let title = R::new(left + (full - column) / 2.0, 16.0, column, 44.0);
        let pane = R { l: title.l, t: title.b + 8.0, r: title.r, b: h - 16.0 };
        Layout { nav_voices, nav_sounds, nav_programs, nav_settings, scope, quick, tabs, gallery, cols, title, pane }
    }
}

/// A menu a click opens: the app shows a native one, the website its own. Choices are
/// reported by key (device id or exe name), not position, as the lists may change meanwhile.
pub struct Popup {
    pub pick: Option<Pick>,
    pub labels: Vec<String>,
    pub keys: Vec<String>,
    pub checked: Option<usize>,
    /// Label of the last item and title of the file dialog it opens, where there is one.
    pub browse: Option<(String, String)>,
    /// Where it opens, in the window's DIPs.
    pub at: (f32, f32),
}

/// What a key press did: nothing, something, or a press that opens a menu the window must show.
pub enum KeyAction {
    Ignored,
    Handled,
    Menu(Popup),
}

struct Drag {
    hit: Hit,
    /// For scrollbars: pointer y and scroll offset when the drag started.
    from: (f32, f32),
}

/// Eases towards a target over time; reports whether it is still moving.
#[derive(Clone, Copy, Default)]
struct Anim {
    value: f32,
    target: f32,
}

impl Anim {
    #[inline(never)]
    fn step(&mut self, rate: f32) -> bool {
        let d = self.target - self.value;
        // Far along a long list, a short enough step no longer changes an f32.
        if d.abs() < 0.001 || (rate > 0.0 && self.value + d * rate == self.value) {
            self.value = self.target;
            return false;
        }
        self.value += d * rate;
        true
    }
}

/// Where installing a newer release has got to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Updating {
    Idle,
    Downloading,
    Failed,
}

pub struct App<H: Host> {
    pub host: H,
    lay: Layout,
    tab_scroll: f32,
    tab_max: f32,
    theme: Theme,
    dpi: f32,

    settings: Settings,
    /// The settings as the file holds them, once this run has written it. `None` until then,
    /// because there may be no file yet and the first save has to make one.
    saved: Option<Settings>,
    inputs: Vec<Endpoint>,
    outputs: Vec<Endpoint>,
    input: usize,
    output: usize,
    /// The voice that plays. `settings.voice` names it too, except while it stands in for one
    /// this version does not have, which is kept until another is picked.
    voice: usize,
    shelf: Shelf,
    /// The advanced microphone settings are unfolded.
    advanced: bool,
    page: Page,

    status: String,
    healthy: bool,
    retry_at: Option<Duration>,
    /// The virtual cable (play side, record side), if installed.
    cable: Option<(Endpoint, Endpoint)>,
    /// Recent microphone users not chosen yet (offered by "Add"), and the state of each
    /// chosen program, in `settings.routed` order.
    mic_apps: Vec<MicApp>,
    app_state: Vec<AppState>,
    /// Each chosen program records from Goby right now, in `settings.routed` order.
    app_live: Vec<bool>,
    /// The real microphone a chosen program records from instead, when it picks its own.
    app_elsewhere: Vec<Option<String>>,
    /// Where each program seen so far lives (lower-case exe name to full path), for icons.
    exe_paths: Vec<(String, String)>,
    apps_at: Duration,
    /// The VB-Cable page was opened from the setup steps this session.
    cable_opened: bool,
    /// When a cable installed while Goby was open was found, to say so for a while.
    cable_found: Option<Duration>,
    /// What the "Hear myself" switch says underneath: the output it plays on, or why it does
    /// not. None while it is off or there is nowhere to play.
    heard_on: Option<String>,
    /// That output's id, to notice when Windows' default moves somewhere else.
    heard_id: Option<String>,
    /// Re-read device names a moment after the elevated rename was started.
    recheck_at: Option<Duration>,

    mouse: (f32, f32),
    /// The pointer is over the window, at `mouse`.
    pointed: bool,
    hover: Hit,
    /// The page last drawn and how far it was scrolled, and whether that moved it under the
    /// pointer since the last tick.
    drawn: (Page, f32, f32),
    scrolled: bool,
    drag: Option<Drag>,
    /// Where a click moved the rows of a list, and the frames left before the pointer can press
    /// there again: what has slid under it is not what it was aimed at.
    shifted: Option<((f32, f32), u8)>,
    hits: Vec<(R, Hit)>,
    /// What Tab moves through, in drawing order, with where each one is (not clipped to its
    /// pane, so a row scrolled out of view still has a place to scroll back to).
    stops: Vec<(R, Hit)>,
    /// The control the keyboard is on, and whether the keyboard is in use: the focus ring is
    /// drawn only then, so a mouse user never sees it.
    focus: Hit,
    keyboard: bool,
    tracks: Vec<(Knob, R)>,
    gallery_scroll: Anim,
    settings_scroll: Anim,
    /// How far the current page has come in: 0 just switched, 1 settled.
    page_in: Anim,
    gallery_max: f32,
    settings_max: f32,
    switches: [Anim; 8],
    /// Windows starts Goby at sign-in; kept in the registry, read once here.
    autostart: bool,
    /// Every hotkey registered; false when another program holds one.
    hotkeys_ok: bool,
    /// The version of a newer verified release, and where installing it has got to.
    update: Option<String>,
    updating: Updating,
    tab_x: Anim,
    tab_w: Anim,
    tab_widths: Vec<f32>,
    latency: f32,
    glyphs: voices::Glyphs,
    sounds: Vec<sounds_page::Sound>,
    /// The sound whose digit menu is open.
    slotting: String,
    /// There is a folder for the user's own sounds.
    own_folder: bool,
    picker: sounds_page::Picker,
    /// The sound whose file could not be read, until another is played.
    unreadable: Option<String>,
    random: u64,
    raw: Box<[f32; SCOPE_LEN]>,
    voiced: Box<[f32; SCOPE_LEN]>,
    /// Something changed since the last frame was drawn.
    pub dirty: bool,
    quiet_frames: u32,
    /// When the animations were last advanced; `None` while nothing moves.
    animated: Option<Duration>,
    /// The window can be seen: shown, not minimised, not under a fullscreen game.
    pub shown: bool,
    /// The Programs page is on screen, so what each program records from is worth asking.
    watching: bool,
    /// Every animation jumps straight to its end (the website, for reduced motion).
    pub still: bool,
}

/// A Segoe Fluent icon for well-known programs; a game pad for everything else.
fn app_glyph(exe: &str) -> u16 {
    match exe {
        "discord.exe" | "telegram.exe" | "teams.exe" | "ms-teams.exe" | "zoom.exe" | "skype.exe" => glyph::CHAT,
        "chrome.exe" | "msedge.exe" | "firefox.exe" | "opera.exe" | "brave.exe" | "steamwebhelper.exe" => glyph::GLOBE,
        "obs64.exe" | "obs32.exe" => glyph::VIDEO,
        "nvidia broadcast.exe" => glyph::MIC,
        _ => glyph::GAME,
    }
}

/// Two places the pointer has been are as good as one: a hand is never quite still.
fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs().max((a.1 - b.1).abs()) < 8.0
}

/// The place in `list` of the first of `ids` that is in it, or 0.
fn first_present(list: &[Endpoint], ids: &[&str]) -> usize {
    ids.iter().filter(|id| !id.is_empty()).find_map(|id| list.iter().position(|e| e.id == *id)).unwrap_or(0)
}

/// How far something is moved, as the window writes it: "+3", "−2.5", or "0".
fn signed(v: f32) -> String {
    if v > 0.0 { format!("+{}", write_decimal(v)) } else { write_decimal(v).replace('-', "−") }
}

// Out of line: the split's searcher is sizeable and every device and cable name goes through here.
#[inline(never)]
fn short(name: &str) -> &str {
    name.split(" (").next().unwrap_or(name)
}

impl<H: Host> App<H> {
    pub fn new(host: H, settings: Settings, theme: Theme, dpi: f32) -> App<H> {
        let mut app = App {
            lay: Layout::new(WIDTH, HEIGHT),
            tab_scroll: 0.0,
            tab_max: 0.0,
            theme,
            dpi,
            voice: voices::index_of(&settings.voice).unwrap_or(1),
            settings,
            saved: None,
            inputs: Vec::new(),
            outputs: Vec::new(),
            input: 0,
            output: 0,
            shelf: Shelf::All,
            advanced: false,
            page: Page::Voices,
            status: String::new(),
            healthy: true,
            retry_at: None,
            cable: None,
            mic_apps: Vec::new(),
            app_state: Vec::new(),
            app_live: Vec::new(),
            app_elsewhere: Vec::new(),
            exe_paths: Vec::new(),
            apps_at: host.now(),
            recheck_at: None,
            cable_opened: false,
            cable_found: None,
            heard_on: None,
            heard_id: None,
            mouse: (-1.0, -1.0),
            pointed: false,
            hover: Hit::None,
            drawn: (Page::Voices, 0.0, 0.0),
            scrolled: false,
            drag: None,
            shifted: None,
            hits: Vec::new(),
            stops: Vec::new(),
            focus: Hit::None,
            keyboard: false,
            tracks: Vec::new(),
            gallery_scroll: Anim::default(),
            settings_scroll: Anim::default(),
            page_in: Anim { value: 1.0, target: 1.0 },
            gallery_max: 0.0,
            settings_max: 0.0,
            switches: [Anim::default(); 8],
            autostart: host.autostart(),
            hotkeys_ok: true,
            update: None,
            updating: Updating::Idle,
            tab_x: Anim::default(),
            tab_w: Anim::default(),
            tab_widths: Vec::new(),
            latency: 0.0,
            glyphs: voices::Glyphs::new(48),
            sounds: Vec::new(),
            slotting: String::new(),
            own_folder: false,
            picker: Default::default(),
            unreadable: None,
            random: 0x9e37_79b9_7f4a_7c15,
            raw: Box::new([0.0; SCOPE_LEN]),
            voiced: Box::new([0.0; SCOPE_LEN]),
            dirty: true,
            quiet_frames: 0,
            animated: None,
            shown: false,
            watching: false,
            still: false,
            host,
        };
        lang::choose(&app.settings.lang, &app.host.language());
        let s = &app.settings;
        let switched = [s.enabled, s.gate, s.monitor, s.exclusive, s.tray, app.autostart, s.hotkeys, s.updates];
        for (i, on) in switched.into_iter().enumerate() {
            let v = if on { 1.0 } else { 0.0 };
            app.switches[i] = Anim { value: v, target: v };
        }
        if !app.favorites().is_empty() {
            app.shelf = Shelf::Favorites;
        }
        app.list_sounds();
        app.refresh_devices();
        // Without the cable nothing hears Goby yet: open on the steps that set it up.
        if app.cable.is_none() {
            app.page = Page::Programs;
        }
        app.name_cable_once();
        app.sync_apps();
        app.apply();
        app.restart();
        app
    }

    /// Writes the settings, unless the file already holds them. Each write waits for the disk
    /// and may sleep up to 60 ms doing it, here on the window's thread, and an arrow held down
    /// on a slider or a tile picked again asks for one at every repeat.
    fn save(&mut self) {
        if self.saved.as_ref() == Some(&self.settings) {
            return;
        }
        self.saved = Some(self.settings.clone());
        self.host.save(&self.settings);
    }

    /// The client area changed size, in DIPs.
    pub fn resize(&mut self, w: f32, h: f32) {
        self.lay = Layout::new(w, h);
        self.dirty = true;
    }

    /// Re-reads the endpoints. The devices chosen in Settings win whenever they are plugged
    /// in; while one is away the one in use stays, or else Windows' default mic and the cable.
    fn refresh_devices(&mut self) {
        let open_in = self.inputs.get(self.input).map(|e| e.id.clone()).unwrap_or_default();
        let open_out = self.outputs.get(self.output).map(|e| e.id.clone()).unwrap_or_default();
        self.inputs = self.host.devices(true);
        self.outputs = self.host.devices(false);
        self.cable = self.host.cable();
        let default_mic = self.host.default_device(true).map(|d| d.id).unwrap_or_default();
        let cable = self.cable.as_ref().map(|(play, _)| play.id.clone()).unwrap_or_default();
        self.input = first_present(&self.inputs, &[&self.settings.input, &open_in, &default_mic]);
        self.output = first_present(&self.outputs, &[&self.settings.output, &open_out, &cable]);
    }

    /// Where the voice goes instead of the cable, the only output programs can hear. None
    /// while it goes there, and while there is no cable to miss.
    fn aside(&self) -> Option<&Endpoint> {
        let (play, _) = self.cable.as_ref()?;
        self.outputs.get(self.output).filter(|out| out.id != play.id)
    }

    /// Re-reads the endpoints, and opens the devices in use again if they are now others: the
    /// chosen one may have come back since, and the window must not show one while the voice
    /// comes from another.
    fn follow_devices(&mut self) {
        let in_use = |app: &Self| {
            let id = |list: &[Endpoint], at: usize| list.get(at).map(|e| e.id.clone());
            (id(&app.inputs, app.input), id(&app.outputs, app.output))
        };
        let before = in_use(self);
        self.refresh_devices();
        if in_use(self) != before {
            self.restart();
        }
    }

    /// Unplugging the chosen mic (or output) moves Goby to another one; this moves it back
    /// once the chosen one is plugged in again. With no mic (or output) at all, the first one
    /// to appear will do. Only lists endpoints while either is pending.
    fn rejoin_chosen_devices(&mut self) {
        if self.retry_at.is_some() {
            return;
        }
        let running = self.host.running();
        let in_use = |chosen: &str, open: Option<&Endpoint>| running && open.is_some_and(|e| e.id == chosen);
        let away = |chosen: &str, open: Option<&Endpoint>| !chosen.is_empty() && !in_use(chosen, open);
        let mic_away = away(&self.settings.input, self.inputs.get(self.input));
        let out_away = away(&self.settings.output, self.outputs.get(self.output));
        let (no_mic, no_out) = (self.inputs.is_empty(), self.outputs.is_empty());
        let host = &mut self.host;
        let mut back = |capture: bool, none: bool, id: &str| {
            let found = host.devices(capture);
            if none { !found.is_empty() } else { found.iter().any(|e| e.id == id) }
        };
        let mic_back = (mic_away || no_mic) && back(true, no_mic, &self.settings.input);
        let out_back = (out_away || no_out) && back(false, no_out, &self.settings.output);
        // With one side still missing there is nothing to open yet.
        if (mic_back || out_back) && (mic_back || !no_mic) && (out_back || !no_out) {
            self.refresh_devices();
            self.restart();
        }
    }

    /// A cable installed while Goby runs is picked up within two seconds: the voice goes
    /// to it, unless another output was chosen, and it gets its Goby name, with no restart.
    fn look_for_cable(&mut self) {
        let Some((play, _)) = self.host.cable() else { return };
        self.refresh_devices();
        if self.settings.output.is_empty()
            && let Some(i) = self.outputs.iter().position(|e| e.id == play.id)
        {
            self.output = i;
        }
        self.restart();
        self.name_cable_once();
        self.cable_found = Some(self.host.now());
        self.dirty = true;
    }

    /// First run with an unnamed cable: rename it to Goby once, behind one UAC prompt,
    /// so CS2, Discord and OBS list "Goby Mic" instead of "CABLE Output".
    fn name_cable_once(&mut self) {
        let Some((play, record)) = &self.cable else { return };
        if play.name.starts_with("Goby") || self.settings.cable_named_tried {
            return;
        }
        let (play, record) = (play.clone(), record.clone());
        self.settings.cable_named_tried = true;
        self.save();
        self.host.name_cable(&play, &record);
        self.recheck_at = Some(self.host.now() + Duration::from_secs(4));
    }

    /// Re-reads which programs use the mic and pins the chosen ones to Goby (or hands
    /// them back). Windows keeps the choice per program, so it outlives this process.
    fn sync_apps(&mut self) {
        self.apps_at = self.host.now();
        if self.cable.is_none() {
            self.look_for_cable();
        }
        let recent = self.host.recent_apps();
        for app in recent.iter().filter(|a| !a.path.is_empty()) {
            if !self.exe_paths.iter().any(|(e, _)| *e == app.exe) {
                self.exe_paths.push((app.exe.clone(), app.path.clone()));
            }
        }
        let offered: Vec<MicApp> =
            recent.into_iter().filter(|a| !self.settings.routed.contains(&a.exe)).take(15).collect();
        // Without the cable there is nothing to pin to, and "" would match every program.
        let Some(record) = self.cable.as_ref().map(|(_, r)| r.id.clone()) else {
            let states = vec![AppState::Waiting; self.settings.routed.len()];
            // Nor is any of them hearing Goby, or choosing another microphone over it.
            self.app_live.clear();
            self.app_elsewhere.clear();
            if offered != self.mic_apps || states != self.app_state {
                self.dirty = true;
            }
            (self.mic_apps, self.app_state) = (offered, states);
            return;
        };
        let before = self.settings.unroute.len();
        let s = &mut self.settings;
        let pinned = self.host.pin(&record, &s.routed, &mut s.unroute, &mut self.exe_paths, self.watching);
        if let Some((live, elsewhere)) = pinned.live
            && (live != self.app_live || elsewhere != self.app_elsewhere)
        {
            (self.app_live, self.app_elsewhere) = (live, elsewhere);
            self.dirty = true;
        }
        if self.settings.unroute.len() != before {
            self.save();
        }
        if offered != self.mic_apps || pinned.states != self.app_state {
            self.dirty = true;
        }
        self.mic_apps = offered;
        self.app_state = pinned.states;
    }

    /// Adds a program to the list (or does nothing if it is already there).
    fn route(&mut self, exe: String) {
        let s = &mut self.settings;
        s.unroute.retain(|e| *e != exe);
        if !s.routed.contains(&exe) {
            s.routed.push(exe);
        }
        self.save();
        self.host.repin();
        self.sync_apps();
    }

    fn apply(&mut self) {
        let s = &self.settings;
        self.host.voice(self.voice, s.semitones, s.volume);
        self.host.mic(s.mic_gain_db, s.gate.then_some(s.gate_db), s.dry_mix, s.enabled);
        self.host.sound_volume(s.sound_volume);
        self.dirty = true;
    }

    /// What there is to say while a side has no device at all.
    fn missing(&self) -> &'static str {
        if self.inputs.is_empty() { tr!("status.no_mic") } else { tr!("status.no_output") }
    }

    /// Where you hear yourself: Windows' default output, so that it is where the rest of your
    /// sound comes out. Installing the cable can make that the cable itself, where nobody
    /// hears anything: then the output in use, or the first one that is not it.
    fn heard_through(&mut self, out: &Endpoint) -> Option<Endpoint> {
        let default = self.host.default_device(false);
        let cable = self.cable.as_ref().map(|(play, _)| play.id.clone()).unwrap_or_default();
        default.into_iter().chain([out.clone()]).chain(self.outputs.iter().cloned()).find(|e| e.id != cable)
    }

    /// Windows' default output can move while Goby runs, and "Hear myself" has to follow it:
    /// you want to hear yourself where the rest of your sound comes out, not in the headphones
    /// you have since taken off. Only looks while the switch is on.
    fn follow_default_output(&mut self) {
        if !self.settings.monitor || self.retry_at.is_some() || !self.host.running() {
            return;
        }
        let Some(out) = self.outputs.get(self.output).cloned() else { return };
        if self.heard_through(&out).map(|e| e.id) != self.heard_id {
            self.refresh_devices();
            self.restart();
        }
    }

    fn restart(&mut self) {
        // Release the devices before opening them again.
        self.host.stop();
        self.retry_at = None;
        (self.heard_on, self.heard_id) = (None, None);
        let (Some(mic), Some(out)) = (self.inputs.get(self.input), self.outputs.get(self.output)) else {
            self.healthy = false;
            self.status = self.missing().into();
            self.dirty = true;
            return;
        };
        let (mic, out) = (mic.clone(), out.clone());
        // A device opened in place of an unplugged one is not a choice: the setting keeps
        // naming the one to go back to. Only a first run with nothing chosen adopts these, and
        // of the outputs only the cable: until it is installed, any other just stands in.
        let before = (self.settings.input.is_empty(), self.settings.output.is_empty());
        if self.settings.input.is_empty() {
            self.settings.input = mic.id.clone();
        }
        if self.settings.output.is_empty() && self.cable.as_ref().is_some_and(|(play, _)| play.id == out.id) {
            self.settings.output = out.id.clone();
        }
        let mut targets = vec![out.id.clone()];
        if self.settings.monitor {
            let on = self.heard_through(&out);
            targets.extend(on.as_ref().map(|e| e.id.clone()).filter(|id| *id != out.id));
            self.heard_on = on.as_ref().map(|e| short(&e.name).to_string());
            self.heard_id = on.map(|e| e.id);
        }
        // Only asks: opening a device can take seconds, and `tick` hears how it went, so the
        // window is drawn and answers while a Bluetooth headset is still waking up.
        self.host.start(&mic.id, self.settings.exclusive, &targets);
        // Not every time: a device that will not open is tried again every two seconds.
        if before != (self.settings.input.is_empty(), self.settings.output.is_empty()) {
            self.save();
        }
        self.dirty = true;
    }

    fn knob(&self, k: Knob) -> f32 {
        let s = &self.settings;
        match k {
            Knob::Tone => s.semitones,
            Knob::Volume => s.volume,
            Knob::Mix => s.dry_mix,
            Knob::Gain => s.mic_gain_db,
            Knob::Gate => s.gate_db,
            Knob::Sound => s.sound_volume,
        }
    }

    fn set_knob(&mut self, k: Knob, v: f32) {
        let (lo, hi, step, _) = k.range();
        // By how many steps make one rather than by the step: 0.05 is not exact, and 36 times it
        // is 1.8000001. Plus zero, as rounding a little below zero gives -0. Either would be saved.
        let per_one = (1.0 / step).round();
        let v = clamp((v * per_one).round() / per_one, lo, hi) + 0.0;
        let s = &mut self.settings;
        match k {
            Knob::Tone => s.semitones = v,
            Knob::Volume => s.volume = v,
            Knob::Mix => s.dry_mix = v,
            Knob::Gain => s.mic_gain_db = v,
            Knob::Gate => s.gate_db = v,
            Knob::Sound => s.sound_volume = v,
        }
        self.apply();
    }

    #[inline(never)]
    fn readout(&self, k: Knob) -> String {
        let v = self.knob(k);
        match k {
            Knob::Tone => trf!("unit.semitones", &[("value", &signed(v))]),
            Knob::Volume | Knob::Mix | Knob::Sound => format!("{} %", write_decimal((v * 100.0).round())),
            Knob::Gain | Knob::Gate => trf!("unit.db", &[("value", &signed(v))]),
        }
    }

    fn switched(&self) -> [bool; 8] {
        let s = &self.settings;
        [s.enabled, s.gate, s.monitor, s.exclusive, s.tray, self.autostart, s.hotkeys, s.updates]
    }

    /// Something is on its way somewhere, and wants a frame for every refresh of the screen.
    pub fn moving(&self) -> bool {
        let sliding = [self.tab_x, self.tab_w, self.gallery_scroll, self.settings_scroll, self.page_in];
        self.switches.iter().zip(self.switched()).any(|(a, on)| a.value != f32::from(on))
            || sliding.iter().any(|a| a.value != a.target)
    }

    /// Moves the animations on by the time since the last call. The first call only starts
    /// their clock, so what it took to get the first frame ready is not skipped over.
    pub fn advance(&mut self) {
        let now = self.host.now();
        let since = self.animated.map_or(Duration::ZERO, |t| now.saturating_sub(t));
        self.animate(since);
        self.animated = self.moving().then_some(now);
    }

    fn animate(&mut self, since: Duration) {
        // After a stall an animation goes on from where it was, not to where it would be.
        let ticks = since.min(Duration::from_millis(50)).as_secs_f32() / TICK.as_secs_f32();
        // A rate is the share of what is left that one tick covers.
        let [slide, ease] = [0.35f32, 0.3].map(|r| if self.still { 1.0 } else { 1.0 - (1.0 - r).powf(ticks) });
        let mut moving = false;
        let on = self.switched();
        for (a, on) in self.switches.iter_mut().zip(on) {
            a.target = f32::from(on);
            moving |= a.step(slide);
        }
        moving |= self.tab_x.step(ease) | self.tab_w.step(ease);
        moving |= self.gallery_scroll.step(ease) | self.settings_scroll.step(ease) | self.page_in.step(slide);
        self.dirty |= moving;
    }

    /// The moment the Programs page comes into view, asks what each program records from
    /// rather than show what was true when it was last seen.
    fn look(&mut self) {
        let watching = self.shown && self.page == Page::Programs;
        let looked = watching && !self.watching;
        self.watching = watching;
        if looked {
            self.sync_apps();
        }
    }

    /// One tick of the clock the tests drive the window by: a step of animation and the rest.
    #[cfg(test)]
    fn tick(&mut self) {
        self.animate(TICK);
        self.housekeep();
    }

    /// Everything that is not animation. Runs about 30 times a second while the window can be
    /// seen, and slowly otherwise.
    pub fn housekeep(&mut self) {
        self.look();
        let now = self.host.now();
        if let Some(started) = self.host.started() {
            match started {
                Ok(()) => {
                    self.healthy = true;
                    self.status.clear();
                }
                Err(e) => {
                    self.healthy = false;
                    self.status = e;
                    self.retry_at = Some(now + Duration::from_secs(2));
                }
            }
            self.dirty = true;
        }
        if self.host.failed() && self.retry_at.is_none() {
            self.host.stop();
            self.healthy = false;
            self.status = tr!("status.lost").into();
            self.retry_at = Some(now + Duration::from_secs(2));
            self.dirty = true;
        }
        // Only the output you hear yourself on: everybody else still hears the voice, so say it
        // where that switch is rather than stop and retry.
        if self.settings.monitor && self.host.monitor_failed() {
            let deaf = tr!("quick.hear.failed");
            if self.heard_on.as_deref() != Some(deaf) {
                self.heard_on = Some(deaf.into());
                self.dirty = true;
            }
        }
        // Asking Windows takes milliseconds, which an animation would lose frames to.
        let since = now.saturating_sub(self.apps_at);
        if since >= Duration::from_secs(3) || since >= Duration::from_secs(2) && !self.moving() {
            self.sync_apps();
            self.rejoin_chosen_devices();
            self.follow_default_output();
            // Files are added in Explorer while the page is up.
            if self.shown && self.page == Page::Sounds {
                self.list_sounds();
            }
        }
        if self.recheck_at.is_some_and(|t| now >= t) {
            self.recheck_at = None;
            self.follow_devices();
            self.dirty = true;
        }
        if self.retry_at.is_some_and(|t| now >= t) {
            self.refresh_devices();
            self.restart();
        }
        self.picker_event(sounds_page::PickerEvent::Tick);
        if let Some(key) = self.host.unreadable() {
            self.unreadable = Some(key);
            self.dirty = true;
        }
        if std::mem::take(&mut self.scrolled) && self.pointed {
            self.hover_now();
        }
        if let Some((_, frames)) = &mut self.shifted {
            *frames -= 1;
            if *frames == 0 {
                self.shifted = None;
            }
            self.dirty = true;
        }
        if !self.shown {
            return;
        }

        let measured = self.host.latency_ms();
        self.latency = if self.latency == 0.0 { measured } else { self.latency + (measured - self.latency) * 0.05 };

        // Only redraw the scope while there is something to see.
        if self.host.scope(&mut self.raw, &mut self.voiced) {
            let loud = |x: &[f32]| x.iter().any(|s| s.abs() > 0.003);
            let active = loud(&self.raw[SCOPE_LEN - 960..]) || loud(&self.voiced[SCOPE_LEN - 960..]);
            self.quiet_frames = if active { 0 } else { self.quiet_frames + 1 };
            if self.quiet_frames < 3 {
                self.dirty = true;
            }
        }
    }
}

/// Oscilloscope trace locked onto a rising zero crossing so the wave stands still,
/// squashed through tanh so loud voices stay inside the card.
fn trace(samples: &[f32; SCOPE_LEN], area: R) -> Vec<(f32, f32)> {
    const SPAN: usize = 768;
    const POINTS: usize = 192;
    let start =
        (1..SCOPE_LEN - SPAN).rev().find(|&i| samples[i - 1] < 0.0 && samples[i] >= 0.0).unwrap_or(SCOPE_LEN - SPAN);
    let mid = area.t + area.h() / 2.0;
    (0..=POINTS)
        .map(|k| {
            let s = samples[(start + k * SPAN / POINTS).min(SCOPE_LEN - 1)];
            (area.l + area.w() * k as f32 / POINTS as f32, mid - (s * 4.0).tanh() * area.h() * 0.48)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scope_stays_inside_its_card() {
        let area = R::new(10.0, 20.0, 300.0, 100.0);
        let mut loud = Box::new([0.0f32; SCOPE_LEN]);
        for (i, s) in loud.iter_mut().enumerate() {
            *s = ((i as f32) * 0.05).sin() * 5.0;
        }
        for samples in [&*loud, &[0.0f32; SCOPE_LEN]] {
            let pts = trace(samples, area);
            assert!(pts.iter().all(|(x, y)| area.has((*x, *y)) || (*x - area.r).abs() < 1e-3), "trace left the card");
        }
    }

    #[test]
    fn knob_ranges_hold_their_reset_values() {
        for k in [Knob::Tone, Knob::Volume, Knob::Mix, Knob::Gain, Knob::Gate, Knob::Sound] {
            let (lo, hi, step, reset) = k.range();
            assert!(lo < hi && step > 0.0 && (lo..=hi).contains(&reset), "{k:?}");
            let steps = (hi - lo) / step;
            assert!((steps - steps.round()).abs() < 1e-3, "{k:?} range is not a whole number of steps");
        }
    }

    #[test]
    fn an_unplugged_mic_is_taken_back_when_it_returns() {
        let ep = |id: &str| Endpoint { id: id.into(), name: id.into() };
        let (usb, webcam) = (ep("usb"), ep("webcam"));
        // The order refresh_devices asks in: the chosen mic, the open one, Windows' default.
        let pick = |list: &[Endpoint], open: &str| first_present(list, &["usb", open, "webcam"]);
        let both = [webcam.clone(), usb.clone()];
        assert_eq!(both[pick(&both, "")].id, "usb", "first start");
        let unplugged = [webcam.clone()];
        assert_eq!(unplugged[pick(&unplugged, "usb")].id, "webcam", "unplugged: Windows' default stands in");
        // Plugged back in while the webcam is open: the old order (open one first) stayed on it.
        assert_eq!(both[pick(&both, "webcam")].id, "usb", "replugged");
        assert_eq!(first_present(&both, &["", "gone"]), 0);
        assert_eq!(first_present(&[], &["usb"]), 0);
    }

    #[test]
    fn known_programs_get_their_own_icons() {
        assert_eq!(app_glyph("discord.exe"), glyph::CHAT);
        assert_eq!(app_glyph("obs64.exe"), glyph::VIDEO);
        assert_eq!(app_glyph("cs2.exe"), glyph::GAME);
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn layout_fills_any_window_without_overlap() {
        for (w, h) in [(MIN_W, MIN_H), (WIDTH, HEIGHT), (1600.0, 1000.0), (3000.0, 1600.0), (400.0, 300.0)] {
            let l = Layout::new(w, h);
            let (w, h) = (w.max(MIN_W), h.max(MIN_H));
            for r in [l.scope, l.quick, l.tabs, l.gallery] {
                assert!(
                    r.l >= RAIL_W && r.r <= w - 23.0 && r.b <= h - 15.0,
                    "{w}x{h}: off the window or under the rail"
                );
            }
            assert!(l.scope.b < l.quick.t && l.quick.b < l.tabs.t && l.tabs.b < l.gallery.t, "{w}x{h}: rows overlap");
            assert!(l.gallery.h() >= 2.0 * TILE_H, "{w}x{h}: fewer than two rows of voices");
            assert!(
                l.nav_voices.b < l.nav_sounds.t
                    && l.nav_sounds.b < l.nav_programs.t
                    && l.nav_programs.b < l.nav_settings.t
                    && l.nav_settings.b <= h,
                "{w}x{h}: rail items overlap"
            );
            let tile_w = (l.gallery.w() - GUTTER - TILE_GAP * (l.cols - 1) as f32) / l.cols as f32;
            assert!(tile_w >= TILE_MIN_W - 0.01 || l.cols == 2, "{w}x{h}: tiles too narrow ({tile_w})");
            assert!(l.pane.w() >= 300.0 && l.pane.w() <= SETTINGS_W, "{w}x{h}: settings column {}", l.pane.w());
            assert!(l.pane.l >= RAIL_W && l.title.b <= l.pane.t, "{w}x{h}: settings column misplaced");
        }
        assert!(Layout::new(1600.0, 1000.0).cols > Layout::new(MIN_W, MIN_H).cols, "wider windows show more columns");
    }
}

#[cfg(test)]
mod seam_tests;
