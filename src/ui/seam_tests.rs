//! The window driven through its seams: the sample host in, a canvas that records what is
//! drawn out.

use std::cell::{Cell, RefCell};

use super::*;
use crate::demo::{self, DemoHost};
use crate::draw::Color;

/// Keeps the text drawn and where, and counts the strokes; measures every character as 7 DIPs
/// wide.
#[derive(Default)]
struct Record {
    texts: RefCell<Vec<(String, R)>>,
    strokes: Cell<u32>,
}

impl Canvas for Record {
    fn dpi(&self) -> f32 {
        96.0
    }
    fn fill(&self, _: R, _: f32, _: Color) {}
    fn stroke(&self, _: R, _: f32, _: Color, _: f32) {
        self.strokes.set(self.strokes.get() + 1);
    }
    fn circle(&self, _: f32, _: f32, _: f32, _: Color) {}
    fn line(&self, _: &[(f32, f32)], _: Color, _: f32) {}
    fn text(&self, s: &str, _: Font, r: R, _: Align, _: Color) {
        self.texts.borrow_mut().push((s.to_string(), r));
    }
    fn icon(&self, _: u16, _: Font, _: R, _: Color) {}
    fn measure(&self, s: &str, _: Font) -> f32 {
        s.chars().count() as f32 * 7.0
    }
    fn picture(&self, _: &str, _: u32, _: &mut dyn FnMut() -> Option<Vec<u8>>, _: R) -> bool {
        false
    }
    fn clip(&self, _: R) {}
    fn unclip(&self) {}
    fn shift(&self, _: f32, _: f32) {}
    fn unshift(&self) {}
}

fn window(settings: Settings, ru: bool, w: f32) -> (App<DemoHost>, Record) {
    let settings = Settings { lang: if ru { "ru" } else { "en" }.into(), ..settings };
    let mut app = App::new(DemoHost::default(), settings, Theme::new(true, [0; 7]), 96.0);
    app.resize(w, MIN_H);
    let g = Record::default();
    app.draw(&g);
    (app, g)
}

fn hit(app: &App<DemoHost>, h: Hit) -> R {
    app.hits.iter().find(|(_, x)| *x == h).map(|(r, _)| *r).expect("drawn")
}

#[test]
fn the_header_text_ends_before_the_save_button() {
    for ru in [false, true] {
        for w in [MIN_W, 900.0, WIDTH] {
            // Tuned, so the button shows, and with nobody listening, the longest line.
            let s = Settings { volume: 1.5, routed: Vec::new(), ..demo::settings() };
            let (app, g) = window(s, ru, w);
            let button = hit(&app, Hit::SavePreset);
            let card = app.lay.scope;
            for (text, r) in g.texts.borrow().iter() {
                let beside = r.t < button.b && r.b > button.t && r.l < button.l && r.t < card.t + 64.0;
                assert!(!beside || r.r <= button.l - 8.0, "{w} ru={ru}: {text:?} runs under the button");
            }
        }
    }
}

#[test]
fn the_save_button_has_room_either_side() {
    let (app, g) = window(Settings { volume: 1.5, ..demo::settings() }, false, MIN_W);
    let button = hit(&app, Hit::SavePreset);
    let texts = g.texts.borrow();
    let (_, label) = texts.iter().find(|(t, _)| t == "Save as my voice").unwrap();
    assert!(label.l >= button.l + 12.0 + 12.0 + 8.0, "icon and gap before the text");
    assert!(label.l + 16.0 * 7.0 <= button.r - 12.0, "room after the text");
}

#[test]
fn a_click_on_a_voice_reaches_the_host_and_is_saved() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.down((app.lay.tabs.l + 10.0, app.lay.tabs.t + 10.0), false); // All
    app.draw(&Record::default());
    let saves = app.host.saves.get();
    let robot = voices::index_of("robot").unwrap();
    let tile = hit(&app, Hit::Tile(robot));
    assert!(app.down((tile.l + 5.0, tile.t + 5.0), false).is_none());
    app.up();
    assert_eq!(app.host.params.get().voice, robot);
    assert!(app.host.saves.get() > saves);
}

#[test]
fn hearing_yourself_sends_the_voice_to_a_real_output() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    assert!(!app.host.live, "the cable alone is not heard");
    app.flip(Switch::Monitor);
    assert!(app.host.live && app.is_on(Switch::Monitor));
    app.flip(Switch::Monitor);
    assert!(!app.host.live);
}

#[test]
fn a_device_menu_chooses_by_key() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.down((app.lay.nav_settings.l + 5.0, app.lay.nav_settings.t + 5.0), false);
    app.draw(&Record::default());
    let card = hit(&app, Hit::Pick(Pick::Out));
    let menu = app.down((card.l + 5.0, card.t + 5.0), false).expect("a menu");
    assert_eq!(menu.checked, Some(0));
    let speakers = menu.keys.iter().position(|k| k == "speakers").unwrap();
    app.menu_done(menu.pick, Some(menu.keys[speakers].clone()));
    assert_eq!(app.settings.output, "speakers");
    assert!(app.host.live, "speakers are heard");
}

/// Lets `secs` pass on the sample system's clock, half a second at a time.
fn wait(app: &mut App<DemoHost>, secs: u64) {
    for _ in 0..secs * 2 {
        app.host.clock += Duration::from_millis(500);
        app.tick();
    }
}

/// Takes the microphone and output in use away and lets Windows say so.
fn unplug(app: &mut App<DemoHost>, ids: &[&'static str]) {
    app.host.faults.away.extend(ids);
    app.host.faults.lost = true;
    app.tick();
}

fn last_opened(app: &App<DemoHost>) -> (&str, &str) {
    let (mic, out) = app.host.faults.opened.last().expect("something was opened");
    (mic, out)
}

#[test]
fn an_unplugged_mic_is_stood_in_for_and_taken_back_when_it_returns() {
    let s = Settings { input: "headset".into(), output: "cable-play".into(), ..demo::settings() };
    let (mut app, _) = window(s, false, WIDTH);
    assert_eq!(last_opened(&app), ("headset", "cable-play"));
    unplug(&mut app, &["headset"]);
    assert!(!app.healthy && app.status == "Device lost, reconnecting…", "{:?}", app.status);
    wait(&mut app, 3);
    assert!(app.healthy);
    assert_eq!(last_opened(&app), ("mic", "cable-play"), "Windows' default stands in");
    assert_eq!(app.settings.input, "headset", "a stand-in is not a choice");
    let opened = app.host.faults.opened.len();
    wait(&mut app, 10);
    assert_eq!(app.host.faults.opened.len(), opened, "nothing is reopened while it is away");
    app.host.faults.away.clear();
    wait(&mut app, 3);
    assert_eq!(last_opened(&app), ("headset", "cable-play"), "taken back");
}

#[test]
fn a_device_that_will_not_open_is_tried_again_until_it_does() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.host.faults.refuse = Some("The microphone is in use by another program");
    app.host.faults.lost = true;
    wait(&mut app, 7);
    assert!(!app.healthy && app.status == "The microphone is in use by another program", "{:?}", app.status);
    let opened = app.host.faults.opened.len();
    app.host.faults.refuse = None;
    wait(&mut app, 3);
    assert!(app.healthy && app.status.is_empty());
    assert_eq!(app.host.faults.opened.len(), opened + 1, "opened once, then left alone");
}

#[test]
fn a_first_microphone_plugged_in_while_goby_is_open_starts_it() {
    // A desktop with no microphone at all, and nothing chosen yet.
    let mut host = DemoHost::default();
    host.faults.away = vec!["mic", "headset", "webcam"];
    let mut app = App::new(host, demo::settings(), Theme::new(true, [0; 7]), 96.0);
    assert!(!app.healthy && app.status == "No microphone found");
    wait(&mut app, 5);
    assert!(app.host.faults.opened.is_empty());
    app.host.faults.away = vec!["headset", "webcam"];
    wait(&mut app, 3);
    assert_eq!(last_opened(&app), ("mic", "cable-play"));
    assert!(app.healthy && app.status.is_empty());
    assert_eq!(app.settings.input, "mic", "the first run adopts it");
}

#[test]
fn another_microphone_stands_in_when_the_chosen_one_was_the_only_one() {
    let s = Settings { input: "headset".into(), output: "cable-play".into(), ..demo::settings() };
    let (mut app, _) = window(s, false, WIDTH);
    unplug(&mut app, &["mic", "headset", "webcam"]);
    wait(&mut app, 5);
    assert_eq!(app.status, "No microphone found");
    let opened = app.host.faults.opened.len();
    app.host.faults.away = vec!["mic", "headset"];
    wait(&mut app, 3);
    assert_eq!(last_opened(&app), ("webcam", "cable-play"));
    assert_eq!(app.host.faults.opened.len(), opened + 1);
    assert_eq!(app.settings.input, "headset", "still the one to go back to");
}

#[test]
fn opening_the_device_menu_right_after_a_replug_uses_the_mic_it_shows() {
    let s = Settings { input: "headset".into(), output: "cable-play".into(), ..demo::settings() };
    let (mut app, _) = window(s, false, WIDTH);
    unplug(&mut app, &["headset"]);
    wait(&mut app, 3);
    assert_eq!(last_opened(&app), ("mic", "cable-play"));
    app.down((app.lay.nav_settings.l + 5.0, app.lay.nav_settings.t + 5.0), false);
    app.draw(&Record::default());
    // Back in before the next check, and the menu lists it as the one in use.
    app.host.faults.away.clear();
    let card = hit(&app, Hit::Pick(Pick::Mic));
    let menu = app.down((card.l + 5.0, card.t + 5.0), false).expect("a menu");
    assert_eq!(menu.checked.map(|i| menu.keys[i].as_str()), Some("headset"));
    assert_eq!(last_opened(&app), ("headset", "cable-play"), "the menu says one thing and Goby uses another");
    let opened = app.host.faults.opened.len();
    app.menu_done(menu.pick, None);
    app.down((card.l + 5.0, card.t + 5.0), false);
    assert_eq!(app.host.faults.opened.len(), opened, "nothing changed, nothing is reopened");
}

#[test]
fn losing_the_only_microphone_is_said_at_once_and_in_the_window_s_language() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.still = true;
    app.shown = true;
    unplug(&mut app, &["mic", "headset", "webcam"]);
    for _ in 0..4 {
        app.tick();
    }
    app.dirty = false;
    app.host.clock += Duration::from_secs(2);
    app.tick();
    assert_eq!(app.status, "No microphone found");
    assert!(app.dirty, "the window still says it is reconnecting");
    app.menu_done(Some(Pick::Lang), Some("ru".into()));
    assert_eq!(app.status, "Микрофон не найден");
}

#[test]
fn a_program_is_not_shown_hearing_goby_once_the_cable_is_gone() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.shown = true;
    app.down((app.lay.nav_programs.l + 5.0, app.lay.nav_programs.t + 5.0), false);
    wait(&mut app, 3);
    let drawn = |app: &mut App<DemoHost>| {
        let g = Record::default();
        app.draw(&g);
        g.texts.take().into_iter().map(|(t, _)| t).collect::<Vec<_>>()
    };
    let live = tr!("programs.live");
    assert!(drawn(&mut app).iter().any(|t| t == live), "CS2 is recording from Goby");
    unplug(&mut app, &["cable-play"]);
    wait(&mut app, 5);
    assert!(app.cable.is_none());
    assert!(!drawn(&mut app).iter().any(|t| t == live), "there is no Goby to hear");
}

#[test]
fn the_scope_redraws_only_when_the_tone_would_change() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.shown = true;
    app.tick();
    assert!(app.voiced.iter().any(|s| s.abs() > 0.01), "the test tone is drawn");
    app.dirty = false;
    app.tick();
    app.tick();
    app.tick();
    assert!(!app.dirty, "nothing moves, nothing redraws");
}

#[test]
fn the_language_menu_switches_the_whole_window_at_once() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.still = true;
    app.down((app.lay.nav_settings.l + 5.0, app.lay.nav_settings.t + 5.0), false);
    app.draw(&Record::default());
    app.wheel((app.lay.pane.l + 5.0, app.lay.pane.t + 5.0), -20.0);
    app.tick();
    app.draw(&Record::default());
    let row = hit(&app, Hit::Pick(Pick::Lang));
    let menu = app.down((row.l + 5.0, row.t + 5.0), false).expect("a menu");
    assert_eq!(menu.labels, ["Automatic (English)", "English", "Русский"]);
    assert_eq!((menu.keys.as_slice(), menu.checked), (&["auto", "en", "ru"].map(String::from)[..], Some(1)));
    let saves = app.host.saves.get();
    app.menu_done(menu.pick, Some("ru".into()));
    assert_eq!(app.settings.lang, "ru");
    assert!(app.host.saves.get() > saves, "the choice is kept");
    let g = Record::default();
    app.draw(&g);
    let texts: Vec<String> = g.texts.borrow().iter().map(|(t, _)| t.clone()).collect();
    assert!(texts.iter().any(|t| t == "Настройки") && texts.iter().any(|t| t == "Русский"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Settings"));
}

#[test]
fn slider_readouts_read_as_they_did_with_float_formatting() {
    for ru in [false, true] {
        let (mut app, _) = window(demo::settings(), ru, WIDTH);
        for k in [Knob::Tone, Knob::Volume, Knob::Mix, Knob::Gain, Knob::Gate] {
            let (lo, hi, step, _) = k.range();
            // Every notch, and points between them that the knob rounds back onto one.
            let mut at = lo - step;
            while at <= hi + step {
                app.set_knob(k, at);
                at += step * 0.37;
                let v = app.knob(k);
                let signed = |v: f32| if v > 0.0 { format!("+{v}") } else { format!("{v}").replace('-', "−") };
                let old = match k {
                    Knob::Tone => trf!("unit.semitones", &[("value", &signed(v))]),
                    Knob::Volume | Knob::Mix => format!("{} %", (v * 100.0).round()),
                    Knob::Gain | Knob::Gate => trf!("unit.db", &[("value", &signed(v))]),
                };
                assert_eq!(app.readout(k), old, "{k:?} at {v}");
            }
        }
    }
}

#[test]
fn s_stars_and_unstars_the_chosen_voice_from_the_keyboard() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    let was = app.is_favorite(app.voice);
    assert!(matches!(app.key(Key::Star), KeyAction::Handled));
    assert_eq!(app.is_favorite(app.voice), !was);
    assert!(matches!(app.key(Key::Star), KeyAction::Handled));
    assert_eq!(app.is_favorite(app.voice), was);
    app.down((app.lay.nav_programs.l + 5.0, app.lay.nav_programs.t + 5.0), false);
    assert!(matches!(app.key(Key::Star), KeyAction::Ignored), "the star belongs to the voices page");
}

#[test]
fn tab_visits_each_stop_once_in_drawing_order_and_wraps_both_ways() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    let stops: Vec<Hit> = app.stops.iter().map(|(_, h)| *h).collect();
    assert_eq!(&stops[..3], &[Hit::Nav(Page::Voices), Hit::Nav(Page::Programs), Hit::Nav(Page::Settings)]);
    assert!(stops.iter().enumerate().all(|(i, h)| !stops[..i].contains(h)), "a stop listed twice");
    let mut seen = Vec::new();
    for _ in 0..stops.len() {
        app.key(Key::Tab);
        seen.push(app.focus);
    }
    assert_eq!(seen, stops);
    app.key(Key::Tab);
    assert_eq!(app.focus, stops[0], "forward wraps round to the first");
    app.key(Key::BackTab);
    assert_eq!(app.focus, stops[stops.len() - 1], "back from the first wraps to the last");
}

#[test]
fn tab_brings_a_settings_row_scrolled_out_of_view_into_the_pane() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.still = true;
    app.down((app.lay.nav_settings.l + 5.0, app.lay.nav_settings.t + 5.0), false);
    app.draw(&Record::default());
    for _ in 0..app.stops.len() {
        if app.focus == Hit::About {
            break;
        }
        app.key(Key::Tab);
    }
    assert_eq!(app.focus, Hit::About, "the last row is reached by Tab");
    app.tick();
    app.draw(&Record::default());
    let about = hit(&app, Hit::About);
    assert!(about.t >= app.lay.pane.t && about.b <= app.lay.pane.b, "{about:?} is outside {:?}", app.lay.pane);
}

#[test]
fn the_focus_ring_is_drawn_only_while_the_keyboard_is_in_use() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    let strokes = |app: &mut App<DemoHost>| {
        let g = Record::default();
        app.draw(&g);
        g.strokes.get()
    };
    let idle = strokes(&mut app);
    app.key(Key::Tab);
    assert_eq!(strokes(&mut app), idle + 1, "one more stroke: the ring");
    app.down((0.0, 0.0), false);
    assert_eq!(strokes(&mut app), idle, "the mouse takes the ring away");
}

/// Tab until the focus is on `h`, which must be one of the stops.
fn tab_to(app: &mut App<DemoHost>, h: Hit) {
    for _ in 0..=app.stops.len() {
        if app.focus == h {
            return;
        }
        app.key(Key::Tab);
    }
    panic!("{h:?} is not a stop");
}

#[test]
fn enter_presses_the_focused_control_and_space_flips_a_focused_toggle() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.draw(&Record::default());
    assert!(matches!(app.key(Key::Enter), KeyAction::Ignored), "no focus, nothing to press");
    tab_to(&mut app, Hit::Nav(Page::Settings));
    assert!(matches!(app.key(Key::Enter), KeyAction::Handled));
    assert_eq!(app.page, Page::Settings);
    app.draw(&Record::default());
    tab_to(&mut app, Hit::Toggle(Switch::Gate));
    let before = app.settings.gate;
    assert!(matches!(app.key(Key::Space), KeyAction::Handled));
    assert_ne!(app.settings.gate, before, "Space flipped the gate");
    app.down((0.0, 0.0), false);
    assert!(matches!(app.key(Key::Enter), KeyAction::Ignored), "a mouse user is not pressing the focus");
}

#[test]
fn a_device_menu_opens_from_the_keyboard_and_chooses_by_key() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.down((app.lay.nav_settings.l + 5.0, app.lay.nav_settings.t + 5.0), false);
    app.draw(&Record::default());
    tab_to(&mut app, Hit::Pick(Pick::Out));
    let KeyAction::Menu(menu) = app.key(Key::Enter) else { panic!("a menu") };
    assert_eq!(menu.checked, Some(0));
    let speakers = menu.keys.iter().position(|k| k == "speakers").unwrap();
    app.menu_done(menu.pick, Some(menu.keys[speakers].clone()));
    assert_eq!(app.settings.output, "speakers");
}

#[test]
fn the_arrows_move_a_focused_slider_one_step_and_leave_the_gallery_alone() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.draw(&Record::default());
    tab_to(&mut app, Hit::Slider(Knob::Volume));
    let (before, voice) = (app.settings.volume, app.voice);
    let (_, _, step, _) = Knob::Volume.range();
    assert!(matches!(app.key(Key::Right), KeyAction::Handled));
    assert!((app.settings.volume - (before + step)).abs() < 1e-4, "one step up");
    app.key(Key::Left);
    app.key(Key::Left);
    assert!((app.settings.volume - (before - step)).abs() < 1e-4, "two steps down from there");
    assert_eq!(app.voice, voice, "the arrows went to the slider, not the gallery");
}

#[test]
fn a_voice_starred_twice_in_the_settings_file_is_listed_and_stepped_once() {
    let s = Settings {
        voice: "demon".into(),
        favorites: ["demon", "robot", "demon", "helium"].map(String::from).to_vec(),
        ..demo::settings()
    };
    let (mut app, _) = window(s, false, WIDTH);
    let demon = Fav::Voice(voices::index_of("demon").unwrap());
    assert_eq!(app.favorites().iter().filter(|f| **f == demon).count(), 1);
    let order: Vec<usize> = (0..3)
        .map(|_| {
            app.hotkey(Hotkey::Next);
            app.voice
        })
        .collect();
    assert_eq!(order, ["robot", "helium", "demon"].map(|id| voices::index_of(id).unwrap()));
}
