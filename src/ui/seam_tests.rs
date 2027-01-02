//! The window driven through its seams: the sample host in, a canvas that records what is
//! drawn out.

use std::cell::{Cell, RefCell};

use super::*;
use crate::demo::{self, DemoHost};
use crate::draw::Color;

/// Keeps the text drawn and where, and each stroke with its colour and the clip it was drawn
/// under; measures every character as 7 DIPs wide.
#[derive(Default)]
struct Record {
    texts: RefCell<Vec<(String, R)>>,
    strokes: RefCell<Vec<(R, Color, Option<R>)>>,
    clip: Cell<Option<R>>,
}

impl Canvas for Record {
    fn dpi(&self) -> f32 {
        96.0
    }
    fn fill(&self, _: R, _: f32, _: Color) {}
    fn stroke(&self, r: R, _: f32, c: Color, _: f32) {
        self.strokes.borrow_mut().push((r, c, self.clip.get()));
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
    fn clip(&self, r: R) {
        assert!(self.clip.replace(Some(r)).is_none(), "the window never clips twice over");
    }
    fn unclip(&self) {
        self.clip.set(None);
    }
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

/// Goes to `page` with a click on the rail, past the animation, and draws it.
fn open(app: &mut App<DemoHost>, page: Page) {
    app.still = true;
    let r = hit(app, Hit::Nav(page));
    app.down((r.l + 5.0, r.t + 5.0), false);
    app.up();
    app.tick();
    app.draw(&Record::default());
}

/// Everything the window writes now.
fn drawn(app: &mut App<DemoHost>) -> Vec<String> {
    let g = Record::default();
    app.draw(&g);
    g.texts.take().into_iter().map(|(t, _)| t).collect()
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
fn hearing_yourself_moves_with_windows_default_output() {
    let s = Settings { monitor: true, ..demo::settings() };
    let (mut app, _) = window(s, false, WIDTH);
    assert!(drawn(&mut app).iter().any(|t| t == "Headphones"), "Windows' default output at first");
    let opened = app.host.faults.opened.len();
    app.host.faults.default_output = Some("speakers");
    wait(&mut app, 3);
    assert!(drawn(&mut app).iter().any(|t| t == "Speakers"), "where the rest of the sound goes now");
    assert_eq!(app.host.faults.opened.len(), opened + 1, "opened again once");
    wait(&mut app, 6);
    assert_eq!(app.host.faults.opened.len(), opened + 1, "and not again while it stays there");
}

/// A Bluetooth headset can take seconds to open, and the window must not wait for it.
#[test]
fn the_window_is_there_and_works_while_a_device_is_still_opening() {
    let mut host = DemoHost::default();
    host.faults.opening = true;
    let mut app = App::new(host, demo::settings(), Theme::new(true, [0; 7]), 96.0);
    app.resize(WIDTH, MIN_H);
    assert!(app.healthy && app.status.is_empty(), "nothing is wrong yet: {:?}", app.status);
    assert!(drawn(&mut app).iter().any(|t| t == tr!("quick.hear")), "the window is drawn");
    wait(&mut app, 3);
    assert!(app.healthy && app.status.is_empty(), "still waiting, still quiet: {:?}", app.status);
    assert!(app.host.faults.opened.is_empty(), "nothing has opened");
    // The driver answers at last, and this time it refuses.
    app.host.faults.opening = false;
    app.host.faults.refuse = Some("The microphone is in use by another program");
    app.restart();
    assert!(app.healthy, "the answer comes on the next frame, not in restart");
    wait(&mut app, 1);
    assert!(!app.healthy && app.status == "The microphone is in use by another program", "{:?}", app.status);
}

#[test]
fn trouble_with_the_headphones_leaves_the_voice_running_and_says_so_at_the_switch() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.host.faults.deaf = true;
    app.flip(Switch::Monitor);
    app.tick();
    assert!(app.healthy && app.status.is_empty(), "{:?}", app.status);
    assert!(app.host.faults.open && !app.host.failed(), "the cable plays on");
    assert!(drawn(&mut app).contains(&"Headphones could not be opened".to_string()));
    // Not a failure, so the window does not stop everything and open it all again every 2 s.
    let opened = app.host.faults.opened.len();
    wait(&mut app, 7);
    assert_eq!(app.host.faults.opened.len(), opened);
    assert!(app.healthy && app.host.faults.open);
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
                    Knob::Volume | Knob::Mix | Knob::Sound => format!("{} %", (v * 100.0).round()),
                    Knob::Gain | Knob::Gate => trf!("unit.db", &[("value", &signed(v))]),
                };
                assert_eq!(app.readout(k), old, "{k:?} at {v}");
            }
        }
    }
}

#[test]
fn a_knob_a_little_below_zero_reads_plain_zero() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    for k in [Knob::Tone, Knob::Gain] {
        app.set_knob(k, -0.3);
        assert!(app.readout(k).starts_with("0 "), "{k:?} reads {:?}", app.readout(k));
    }
    let saved = app.settings.render();
    assert!(!saved.contains("=-0\n"), "{saved}");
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
    assert_eq!(
        &stops[..4],
        &[Hit::Nav(Page::Voices), Hit::Nav(Page::Sounds), Hit::Nav(Page::Programs), Hit::Nav(Page::Settings)]
    );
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
fn tab_can_leave_the_window_at_either_end_and_comes_back_in_at_the_near_one() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    let ends = (app.stops[0].1, app.stops[app.stops.len() - 1].1);
    for (key, near, far) in [(Key::Tab, ends.0, ends.1), (Key::BackTab, ends.1, ends.0)] {
        assert!(!app.tab_leaves(key), "{key:?} has not been anywhere yet");
        let mut steps = 0;
        while !app.tab_leaves(key) {
            app.key(key);
            steps += 1;
            assert!(steps > 1 || app.focus == near);
        }
        assert_eq!((app.focus, steps), (far, app.stops.len()), "{key:?} leaves only past every control");
        app.blur();
        assert!(!app.keyboard, "no ring while the keyboard is elsewhere");
    }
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
        g.strokes.take().len()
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
fn tab_goes_past_the_hint_that_nobody_hears_goby() {
    let (mut app, _) = window(Settings { routed: Vec::new(), ..demo::settings() }, false, WIDTH);
    assert!(app.hits.iter().filter(|(_, h)| *h == Hit::Nav(Page::Programs)).count() == 2, "the hint is clickable");
    tab_to(&mut app, Hit::Toggle(Switch::Effect));
    tab_to(&mut app, Hit::Gallery);
}

#[test]
fn a_key_never_presses_a_control_of_the_page_just_left() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.down((app.lay.nav_settings.l + 5.0, app.lay.nav_settings.t + 5.0), false);
    app.draw(&Record::default());
    tab_to(&mut app, Hit::Toggle(Switch::Gate));
    let before = app.settings.gate;
    app.key(Key::Escape);
    assert_eq!(app.page, Page::Voices);
    app.draw(&Record::default());
    assert!(matches!(app.key(Key::Space), KeyAction::Ignored));
    assert_eq!(app.settings.gate, before, "Space flipped a switch that is not on screen");
    // Going to a page from the rail keeps the keyboard on the rail.
    tab_to(&mut app, Hit::Nav(Page::Programs));
    app.key(Key::Enter);
    app.draw(&Record::default());
    assert_eq!(app.focus, Hit::Nav(Page::Programs));
}

#[test]
fn tab_reaches_the_sliders_scrolled_out_of_the_settings_page() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.still = true;
    app.down((app.lay.nav_settings.l + 5.0, app.lay.nav_settings.t + 5.0), false);
    app.advanced = true;
    app.draw(&Record::default());
    let mut seen = Vec::new();
    for _ in 0..app.stops.len() + 4 {
        app.key(Key::Tab);
        app.tick();
        app.draw(&Record::default());
        seen.push(app.focus);
    }
    for k in [Knob::Mix, Knob::Gain, Knob::Gate] {
        assert!(seen.contains(&Hit::Slider(k)), "{k:?} was passed over: {seen:?}");
    }
    tab_to(&mut app, Hit::Slider(Knob::Gate));
    app.tick();
    app.draw(&Record::default());
    let slider = hit(&app, Hit::Slider(Knob::Gate));
    let pane = app.lay.pane;
    assert!(slider.t >= pane.t && slider.b <= pane.b, "{slider:?} is outside {pane:?}");
}

/// The keyboard's focus ring as drawn now, and the clip it is drawn under.
fn ring(app: &mut App<DemoHost>) -> (R, Option<R>) {
    let g = Record::default();
    app.draw(&g);
    let text = app.theme.text();
    let found = g.strokes.borrow().iter().find(|(_, c, _)| *c == text).map(|(r, _, clip)| (*r, *clip));
    found.expect("a ring")
}

#[test]
fn the_focus_ring_stays_inside_its_pane_and_is_whole_at_the_edge() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.still = true;
    // The first tile sits in the corner of the gallery, and its ring lies just outside it.
    app.down((app.lay.tabs.l + 10.0, app.lay.tabs.t + 10.0), false); // All
    app.draw(&Record::default());
    tab_to(&mut app, Hit::Gallery);
    app.key(Key::Home);
    app.tick();
    let (r, clip) = ring(&mut app);
    let clip = clip.expect("the gallery scrolls");
    assert!(clip.l <= r.l && clip.t <= r.t, "{r:?} is cut off by {clip:?}");
    // A focused row that the wheel took out of the pane does not leave its ring on the title.
    app.down((app.lay.nav_settings.l + 5.0, app.lay.nav_settings.t + 5.0), false);
    app.draw(&Record::default());
    tab_to(&mut app, Hit::Pick(Pick::Mic));
    let (r, clip) = ring(&mut app);
    let clip = clip.expect("the page scrolls");
    assert!(clip.l <= r.l && clip.t <= r.t, "{r:?} is cut off by {clip:?}");
    app.wheel((app.lay.pane.l + 5.0, app.lay.pane.t + 5.0), -1.0);
    app.tick();
    app.draw(&Record::default());
    let (r, clip) = ring(&mut app);
    assert!(r.t < app.lay.title.b, "scrolled up under the title");
    assert!(clip.is_some_and(|c| c.t > app.lay.title.b), "{r:?} is drawn over the title");
}

#[test]
fn a_press_on_the_title_never_reaches_a_slider_scrolled_under_it() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.still = true;
    app.down((app.lay.nav_settings.l + 5.0, app.lay.nav_settings.t + 5.0), false);
    app.advanced = true;
    app.draw(&Record::default());
    // Scroll until only the lower edge of the gain card is left in the pane.
    let pane = app.lay.pane;
    let slider = app.stops.iter().find(|(_, h)| *h == Hit::Slider(Knob::Gain)).map(|(r, _)| *r).unwrap();
    let to = slider.b + 4.0 - pane.t;
    app.settings_scroll = Anim { value: to, target: to };
    app.draw(&Record::default());
    let gain = app.settings.mic_gain_db;
    app.down((pane.l + pane.w() * 0.9, pane.t - 10.0), false);
    app.up();
    assert_eq!(app.settings.mic_gain_db, gain, "the press went to a slider that is not visible");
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
fn the_arrows_start_at_the_first_tile_when_the_chosen_voice_is_on_another_shelf() {
    let robot = voices::index_of("robot").unwrap();
    let (mut app, _) = window(Settings { voice: "robot".into(), ..demo::settings() }, false, WIDTH);
    app.shelf = Shelf::Group(Category::Creatures);
    let first = app.filtered()[0];
    assert!(!app.filtered().contains(&Fav::Voice(robot)));
    app.key(Key::Right);
    assert_eq!(app.current(), first, "Right went past the first tile");
}

#[test]
fn an_arrow_with_nowhere_to_go_leaves_the_voice_as_it_is() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.shelf = Shelf::All;
    let (cols, len) = (app.lay.cols, voices::ALL.len());
    // From the top row up, from the first tile left, from the last row down, from the last tile right.
    let last_row = (len - 1) / cols * cols;
    for (at, key) in [(cols - 1, Key::Up), (0, Key::Left), (last_row, Key::Down), (len - 1, Key::Right)] {
        app.choose(Fav::Voice(at), false);
        app.set_knob(Knob::Tone, 3.0);
        assert!(matches!(app.key(key), KeyAction::Handled), "the page around the window must not scroll");
        assert_eq!((app.voice, app.settings.semitones), (at, 3.0), "{key:?} from tile {at}");
    }
    // A last row that is not full still has a tile for whoever comes from above its gap.
    if len % cols != 0 {
        app.choose(Fav::Voice(last_row - 1), false);
        app.key(Key::Down);
        assert_eq!(app.voice, len - 1);
    }
}

/// A saved voice at the catalog's pitch and the same voice starred play the same once either is
/// picked: the mix and the volume stay as they are set. Stepping used to land on the second and
/// find itself on the first again.
#[test]
fn stepping_gets_past_a_favorite_that_plays_what_is_playing_already() {
    let demon = || Preset { voice: "demon".into(), semitones: 0.0, dry_mix: 0.2, volume: 1.0 };
    let saved = |presets: Vec<Preset>, starred: &[&str]| Settings {
        voice: "demon".into(),
        dry_mix: 0.2,
        presets,
        favorites: starred.iter().map(|s| s.to_string()).collect(),
        ..demo::settings()
    };
    let robot = Fav::Voice(voices::index_of("robot").unwrap());
    for settings in [saved(vec![demon()], &["demon", "robot"]), saved(vec![demon(), demon()], &["robot"])] {
        let (mut app, _) = window(settings.clone(), false, WIDTH);
        assert_eq!(app.current(), Fav::Preset(0));
        app.hotkey(Hotkey::Next);
        assert_eq!(app.current(), robot, "the hotkey is stuck");
        app.hotkey(Hotkey::Next);
        assert_eq!(app.current(), Fav::Preset(0), "round to the start");
        app.hotkey(Hotkey::Previous);
        assert_eq!(app.current(), robot);
        let (mut app, _) = window(settings, false, WIDTH);
        assert_eq!(app.shelf, Shelf::Favorites);
        app.key(Key::Right);
        assert_eq!(app.current(), robot, "the arrow is stuck");
        app.key(Key::Left);
        assert_eq!(app.current(), Fav::Preset(0));
    }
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

/// The setup steps promise that Goby connects by itself, so the output it fell back on before
/// there was a cable must not pass for a choice.
#[test]
fn a_cable_installed_later_is_used_without_choosing_it() {
    let mut host = DemoHost::default();
    host.faults.away = vec!["cable-play"];
    let mut app = App::new(host, demo::settings(), Theme::new(true, [0; 7]), 96.0);
    assert_eq!(last_opened(&app), ("mic", "speakers"), "nothing else to play to yet");
    // Installed while Goby is open: it is found, and it stays the output.
    app.host.faults.away.clear();
    wait(&mut app, 10);
    assert_eq!(last_opened(&app), ("mic", "cable-play"));
    assert_eq!(app.settings.output, "cable-play");
}

#[test]
fn a_cable_installed_while_goby_was_closed_is_used_at_the_next_start() {
    let mut host = DemoHost::default();
    host.faults.away = vec!["cable-play"];
    let app = App::new(host, demo::settings(), Theme::new(true, [0; 7]), 96.0);
    let app = App::new(DemoHost::default(), app.settings.clone(), Theme::new(true, [0; 7]), 96.0);
    assert_eq!(last_opened(&app), ("mic", "cable-play"));
}

#[test]
fn an_output_that_was_chosen_stays_when_a_cable_turns_up() {
    let mut host = DemoHost::default();
    host.faults.away = vec!["cable-play"];
    let s = Settings { output: "headphones".into(), ..demo::settings() };
    let mut app = App::new(host, s, Theme::new(true, [0; 7]), 96.0);
    app.host.faults.away.clear();
    wait(&mut app, 10);
    assert!(app.cable.is_some());
    assert!(app.host.faults.opened.iter().all(|(_, out)| out == "headphones"), "{:?}", app.host.faults.opened);
}

#[test]
fn a_voice_sent_past_the_cable_is_said_to_reach_no_program_and_leads_to_the_output() {
    for (ru, hears) in [(false, "hears Goby"), (true, "слышит Goby")] {
        let (mut app, _) = window(Settings { output: "speakers".into(), ..demo::settings() }, ru, WIDTH);
        app.shown = true;
        assert_eq!(last_opened(&app), ("mic", "speakers"));
        assert!(drawn(&mut app).iter().any(|t| t == tr!("scope.aside")), "the voices page says all is well");
        open(&mut app, Page::Programs);
        let texts = drawn(&mut app);
        assert!(texts.iter().any(|t| t.contains("Speakers") && t.contains("Goby")), "{texts:?}");
        assert_eq!(texts.iter().filter(|t| *t == tr!("programs.aside")).count(), 2, "both programs: {texts:?}");
        assert!(!texts.iter().any(|t| t.contains(hears) && t != tr!("programs.aside")), "{texts:?}");
        // The card leads to the setting, from the keyboard as well, and choosing the cable ends it.
        tab_to(&mut app, Hit::ChooseDevice);
        assert!(matches!(app.key(Key::Enter), KeyAction::Handled));
        app.draw(&Record::default());
        let card = hit(&app, Hit::Pick(Pick::Out));
        let menu = app.down((card.l + 5.0, card.t + 5.0), false).expect("a menu");
        app.menu_done(menu.pick, Some("cable-play".into()));
        open(&mut app, Page::Programs);
        assert!(!drawn(&mut app).iter().any(|t| t == tr!("programs.aside")));
        open(&mut app, Page::Voices);
        assert!(!drawn(&mut app).iter().any(|t| t == tr!("scope.aside")));
    }
}

/// Installing the cable can leave it as Windows' default output, and there "Hear myself" played
/// to nobody.
#[test]
fn hearing_yourself_goes_to_a_real_output_when_the_cable_is_windows_default() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.host.faults.default_output = Some("cable-play");
    app.flip(Switch::Monitor);
    assert!(app.host.live, "the switch is on and nothing is heard");
    assert!(drawn(&mut app).iter().any(|t| t == "Speakers"), "where it is heard is said");
    app.flip(Switch::Monitor);
    let (mut app, _) = window(Settings { output: "headphones".into(), ..demo::settings() }, false, WIDTH);
    app.host.faults.default_output = Some("cable-play");
    app.flip(Switch::Monitor);
    assert!(drawn(&mut app).iter().any(|t| t == "Headphones"), "the chosen output is heard already");
}

#[test]
fn hearing_yourself_with_no_output_but_the_cable_says_so() {
    let mut host = DemoHost::default();
    host.faults.away = vec!["speakers", "headphones"];
    host.faults.default_output = Some("cable-play");
    let s = Settings { monitor: true, ..demo::settings() };
    let mut app = App::new(host, s, Theme::new(true, [0; 7]), 96.0);
    assert!(app.healthy && !app.host.live);
    assert!(drawn(&mut app).iter().any(|t| t == "No headphones found"));
}

/// Presses in the middle of `r` as a mouse does, then lets the window draw a frame.
fn click(app: &mut App<DemoHost>, r: R, double: bool) {
    let p = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
    app.moved(p);
    app.draw(&Record::default());
    app.down(p, double);
    app.up();
    app.tick();
    app.draw(&Record::default());
}

/// The delete corner of the saved voice `p`, which shows once the pointer is on its tile.
fn corner(app: &mut App<DemoHost>, p: usize) -> R {
    let tile = hit(app, Hit::Preset(p));
    app.moved((tile.l + 5.0, tile.t + 5.0));
    app.draw(&Record::default());
    hit(app, Hit::DropPreset(p))
}

/// Settings of someone with four saved voices.
fn with_saved_voices() -> Settings {
    let preset = |semitones| Preset { voice: "demon".into(), semitones, dry_mix: 0.0, volume: 1.0 };
    Settings { presets: [1.0, 2.0, 3.0, 4.0].map(preset).to_vec(), ..demo::settings() }
}

#[test]
fn a_double_click_deletes_one_saved_voice() {
    let (mut app, _) = window(with_saved_voices(), false, WIDTH);
    app.still = true;
    let at = corner(&mut app, 0);
    for double in [false, true, false, true] {
        click(&mut app, at, double);
    }
    let left = |app: &App<DemoHost>| app.settings.presets.iter().map(|p| p.semitones).collect::<Vec<_>>();
    assert_eq!(left(&app), [2.0, 3.0, 4.0]);
    assert_eq!(app.voice, 1, "nor is the next voice picked");
    // Another one is deleted at once, and the one that came here after a moment.
    let other = corner(&mut app, 1);
    click(&mut app, other, false);
    assert_eq!(left(&app), [2.0, 4.0]);
    let at = corner(&mut app, 0);
    click(&mut app, at, false);
    for _ in 0..30 {
        app.tick();
    }
    let at = corner(&mut app, 0);
    click(&mut app, at, false);
    assert!(left(&app).is_empty());
}

#[test]
fn a_double_click_takes_one_program_off_the_list_or_adds_one() {
    let routed = ["cs2.exe", "discord.exe", "zoom.exe"].map(String::from).to_vec();
    let (mut app, _) = window(Settings { routed, ..demo::settings() }, false, WIDTH);
    open(&mut app, Page::Programs);
    let at = hit(&app, Hit::Remove(0));
    click(&mut app, at, false);
    click(&mut app, at, true);
    assert_eq!(app.settings.routed, ["discord.exe", "zoom.exe"]);
    app.resize(WIDTH, 1200.0);
    app.draw(&Record::default());
    let second = app.mic_apps[1].exe.clone();
    let at = hit(&app, Hit::Offer(1));
    click(&mut app, at, false);
    click(&mut app, at, true);
    assert_eq!(app.settings.routed, ["discord.exe", "zoom.exe", &second]);
}

#[test]
fn home_and_end_take_a_focused_slider_to_its_ends_and_keep_the_voice() {
    let (mut app, _) = window(Settings { semitones: 6.0, ..demo::settings() }, false, WIDTH);
    let voice = app.voice;
    tab_to(&mut app, Hit::Slider(Knob::Tone));
    assert!(matches!(app.key(Key::End), KeyAction::Handled));
    assert_eq!((app.voice, app.settings.semitones), (voice, 12.0));
    app.key(Key::Home);
    assert_eq!((app.voice, app.settings.semitones), (voice, -12.0));
}

#[test]
fn the_gallery_keys_wait_for_the_gallery_while_the_keyboard_is_on_another_control() {
    let tuned = Settings { voice: "demon".into(), semitones: 3.0, ..demo::settings() };
    let (mut app, _) = window(tuned, false, WIDTH);
    let stops: Vec<Hit> = app.stops.iter().map(|(_, h)| *h).collect();
    assert!(stops.contains(&Hit::SavePreset));
    let plays = |app: &App<DemoHost>| (app.voice, app.settings.semitones);
    let before = plays(&app);
    for stop in stops.into_iter().filter(|h| !matches!(h, Hit::Gallery | Hit::Slider(_))) {
        tab_to(&mut app, stop);
        for key in [Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End] {
            assert!(matches!(app.key(key), KeyAction::Ignored), "{key:?} on {stop:?}");
            assert_eq!(plays(&app), before, "{key:?} on {stop:?}");
        }
    }
    // The save button goes once it is pressed, and the keys are the gallery's again.
    tab_to(&mut app, Hit::SavePreset);
    app.key(Key::Enter);
    app.draw(&Record::default());
    assert!(matches!(app.key(Key::End), KeyAction::Handled));
    assert_ne!(plays(&app), before);
}

#[test]
fn the_ring_shows_on_the_gallery_wherever_the_chosen_voice_is() {
    let (mut app, _) = window(Settings { voice: "talkbox".into(), ..demo::settings() }, false, WIDTH);
    app.still = true;
    app.shelf = Shelf::All;
    app.draw(&Record::default());
    // The last voice of all is far below the first rows.
    tab_to(&mut app, Hit::Gallery);
    app.tick();
    let (r, _) = ring(&mut app);
    let gallery = app.lay.gallery;
    assert!(r.t >= gallery.t - controls::RING && r.b <= gallery.b + controls::RING, "{r:?} is out of view");
    // On a shelf without it the whole gallery has the ring.
    app.shelf = Shelf::Group(Category::Creatures);
    let (r, _) = ring(&mut app);
    assert_eq!(r, gallery.inset(-controls::RING));
}

#[test]
fn the_arrows_home_and_end_scroll_the_settings_page() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    open(&mut app, Page::Settings);
    let mut press = |key: Key| {
        assert!(matches!(app.key(key), KeyAction::Handled), "{key:?}");
        app.tick();
        app.draw(&Record::default());
        (app.settings_scroll.value, app.settings_max)
    };
    assert_eq!(press(Key::Down).0, 72.0);
    assert_eq!(press(Key::Up).0, 0.0);
    let (at, max) = press(Key::End);
    assert!(max > 0.0 && at == max, "{at} of {max}");
    assert_eq!(press(Key::Home).0, 0.0);
    // With all of it in view there is nothing to scroll, and the page around may want the key.
    app.resize(WIDTH, 2000.0);
    app.draw(&Record::default());
    assert!(matches!(app.key(Key::Down), KeyAction::Ignored));
}

#[test]
fn a_key_held_down_on_a_program_moves_that_one_only() {
    let routed = ["cs2.exe", "discord.exe", "zoom.exe"].map(String::from).to_vec();
    let (mut app, _) = window(Settings { routed, ..demo::settings() }, false, WIDTH);
    open(&mut app, Page::Programs);
    let hold = |app: &mut App<DemoHost>, on: Hit| {
        tab_to(app, on);
        for _ in 0..4 {
            assert!(matches!(app.key(Key::Enter), KeyAction::Handled));
            app.draw(&Record::default());
        }
        ring(app);
    };
    hold(&mut app, Hit::Remove(0));
    assert_eq!(app.settings.routed, ["discord.exe", "zoom.exe"]);
    let first = app.mic_apps[0].exe.clone();
    hold(&mut app, Hit::Offer(0));
    assert_eq!(app.settings.routed, ["discord.exe", "zoom.exe", &first]);
}

#[test]
fn s_on_a_saved_voice_takes_that_one_out_of_favorites() {
    let s = Settings { voice: "demon".into(), semitones: 2.0, ..with_saved_voices() };
    let (mut app, _) = window(s, false, WIDTH);
    let starred = app.settings.favorites.clone();
    assert_eq!((app.shelf, app.current()), (Shelf::Favorites, Fav::Preset(1)));
    app.key(Key::Star);
    assert_eq!(app.settings.presets.iter().map(|p| p.semitones).collect::<Vec<_>>(), [1.0, 3.0, 4.0]);
    assert_eq!(app.settings.favorites, starred, "the catalog's Demon is another tile");
    // It plays on and the header offers to save it, so a slip costs nothing.
    assert_eq!(app.settings.semitones, 2.0);
    app.draw(&Record::default());
    tab_to(&mut app, Hit::SavePreset);
    app.key(Key::Enter);
    assert_eq!(app.settings.presets.last().map(|p| p.semitones), Some(2.0));
    // On another shelf the chosen tile is the catalog voice, and the star is that one's.
    app.shelf = Shelf::All;
    app.key(Key::Star);
    assert_eq!((app.settings.presets.len(), app.settings.favorites.len()), (4, starred.len() - 1));
}

#[test]
fn what_scrolls_under_a_resting_pointer_is_what_lights_up() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.shelf = Shelf::All;
    app.draw(&Record::default());
    let first = hit(&app, Hit::Tile(0));
    let p = (first.l + 30.0, first.t + 30.0);
    app.moved(p);
    assert_eq!(app.hover, Hit::Tile(0));
    let settle = |app: &mut App<DemoHost>| {
        for _ in 0..60 {
            app.tick();
            app.draw(&Record::default());
        }
        app.hover
    };
    let cols = app.lay.cols;
    app.wheel(p, -2.0);
    assert_eq!(settle(&mut app), Hit::Tile(2 * cols), "after the wheel");
    assert!(app.drag_scroll(p, -(TILE_H + TILE_GAP)));
    assert_eq!(settle(&mut app), Hit::Tile(3 * cols), "after the website's wheel");
    assert!(app.drag_scroll((p.0 + 200.0, p.1 + 100.0), TILE_H));
    assert_eq!(settle(&mut app), Hit::None, "a finger points at nothing once it has moved on");
    app.moved(p);
    app.left();
    app.key(Key::End);
    assert_eq!(settle(&mut app), Hit::None, "nor does a pointer that is outside the window");
}

#[test]
fn a_press_beside_the_scrollbar_s_thumb_goes_a_page_that_way() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.still = true;
    app.shelf = Shelf::All;
    app.draw(&Record::default());
    let bar = hit(&app, Hit::Scrollbar(Pane::Gallery));
    let mut press = |y: f32| {
        app.down((bar.l + 6.0, y), false);
        app.up();
        app.tick();
        app.draw(&Record::default());
        app.gallery_scroll.value
    };
    let page = bar.h() - TILE_H;
    assert_eq!(press(bar.b - 2.0), page);
    assert_eq!(press(bar.t + 1.0), 0.0);
    for _ in 0..20 {
        press(bar.b - 1.0);
    }
    assert_eq!(app.gallery_scroll.value, app.gallery_max, "and no further than the end");
    // The thumb, at the bottom now, still goes with the pointer.
    app.down((bar.l + 6.0, bar.b - 10.0), false);
    app.moved((bar.l + 6.0, bar.t));
    app.up();
    assert_eq!(app.gallery_scroll.value, 0.0);
}

#[test]
fn a_voice_only_a_newer_goby_knows_is_kept_until_another_is_picked() {
    let (mut app, _) = window(Settings { voice: "nobody".into(), ..demo::settings() }, false, WIDTH);
    assert_eq!(voices::ALL[app.voice].id, "minion", "something plays meanwhile");
    app.flip(Switch::Gate);
    app.set_knob(Knob::Volume, 1.5);
    assert_eq!(app.settings.voice, "nobody", "a save gave the choice away");
    app.shelf = Shelf::All;
    app.draw(&Record::default());
    let tile = hit(&app, Hit::Tile(app.voice));
    click(&mut app, tile, false);
    assert_eq!(app.settings.voice, "minion", "picked, though it was playing already");
}

#[test]
fn every_notch_of_a_knob_is_saved_as_the_round_number_it_is() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    for k in [Knob::Tone, Knob::Volume, Knob::Mix, Knob::Gain, Knob::Gate] {
        let (lo, hi, step, _) = k.range();
        for n in 0..=((hi - lo) / step).round() as usize {
            app.set_knob(k, lo + n as f32 * step);
            let saved = write_decimal(app.knob(k));
            let decimals = saved.split_once('.').map_or(0, |(_, d)| d.len());
            assert!(decimals <= 2, "{k:?} at notch {n} is saved as {saved}");
        }
    }
}

#[test]
fn what_is_wrong_with_a_device_is_shown_whole() {
    for ru in [false, true] {
        for w in [MIN_W, 900.0, WIDTH] {
            // Tuned, so the save button takes its share of the header.
            let (mut app, _) = window(Settings { volume: 1.5, ..demo::settings() }, ru, w);
            let troubles = [
                tr!("status.no_mic"),
                tr!("status.no_output"),
                tr!("status.lost"),
                tr!("error.no_answer"),
                tr!("error.in_use"),
                tr!("error.unplugged"),
            ];
            for status in troubles {
                (app.healthy, app.status) = (false, status.into());
                let g = Record::default();
                app.draw(&g);
                let texts = g.texts.borrow();
                let at = texts.iter().position(|(t, _)| status.starts_with(t.as_str())).expect("the status is drawn");
                let lines = if texts[at].0 == status { &texts[at..=at] } else { &texts[at..at + 2] };
                assert_eq!(lines.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" "), status);
                for (t, r) in lines {
                    assert!(g.measure(t, Font::Caption) <= r.w(), "{w} ru={ru}: {t:?} is cut off");
                }
            }
        }
    }
}

#[test]
fn while_the_voice_does_not_run_no_program_is_said_to_hear_it() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.shown = true;
    open(&mut app, Page::Programs);
    assert!(drawn(&mut app).iter().any(|t| t == "Hearing Goby right now"));
    app.host.faults.refuse = Some(tr!("error.in_use"));
    app.host.faults.lost = true;
    wait(&mut app, 5);
    let texts = drawn(&mut app);
    assert!(texts.iter().any(|t| t == tr!("error.in_use")), "{texts:?}");
    assert_eq!(texts.iter().filter(|t| *t == tr!("programs.aside")).count(), 2, "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Hearing Goby right now" || t == "Running, hears Goby"), "{texts:?}");
    app.host.faults.refuse = None;
    wait(&mut app, 5);
    assert!(drawn(&mut app).iter().any(|t| t == "Hearing Goby right now"));
}

#[test]
fn low_latency_is_refused_only_by_a_microphone_that_was_asked() {
    let (mut app, _) = window(Settings { exclusive: true, ..demo::settings() }, false, WIDTH);
    app.advanced = true;
    open(&mut app, Page::Settings);
    let refused = tr!("settings.exclusive.refused");
    assert!(drawn(&mut app).iter().any(|t| t == refused), "the sample microphone never allows it");
    unplug(&mut app, &["mic", "headset", "webcam"]);
    wait(&mut app, 3);
    assert!(!drawn(&mut app).iter().any(|t| t == refused), "there is no microphone to refuse it");
}

#[test]
fn the_longest_voice_names_fit_on_their_tiles() {
    for ru in [false, true] {
        for w in [MIN_W, 900.0, WIDTH, 1100.0, 1280.0, 1920.0] {
            let s = Settings { voice: "off".into(), favorites: Vec::new(), ..demo::settings() };
            let (mut app, _) = window(s, ru, w);
            app.resize(w, 5000.0);
            let g = Record::default();
            app.draw(&g);
            let texts = g.texts.borrow();
            for v in voices::ALL.iter() {
                let (_, r) = texts.iter().rfind(|(t, _)| t == v.name()).expect("a tile");
                // The longest names come to at most 8 DIPs a character in Segoe UI.
                let needs = v.name().chars().count() as f32 * 8.0;
                assert!(needs <= r.w(), "{w} ru={ru}: {:?} has {} of {needs}", v.name(), r.w());
            }
        }
    }
}

#[test]
fn trying_a_device_again_writes_no_settings() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.host.faults.refuse = Some(tr!("error.in_use"));
    app.host.faults.lost = true;
    wait(&mut app, 3);
    let saves = app.host.saves.get();
    wait(&mut app, 20);
    assert_eq!(app.host.saves.get(), saves, "settings.ini is written again and again");
    // A device that is chosen is still written down, whether it opens or not.
    app.menu_done(Some(Pick::Mic), Some("webcam".into()));
    assert!(app.host.saves.get() > saves);
}

#[test]
fn enter_opens_the_menu_of_a_focused_row_that_is_out_of_view() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    open(&mut app, Page::Settings);
    let pane = app.lay.pane;
    // Before a frame has scrolled the row in, and after the wheel has scrolled one out.
    tab_to(&mut app, Hit::Pick(Pick::Lang));
    let KeyAction::Menu(menu) = app.key(Key::Enter) else { panic!("Enter right after Tab did nothing") };
    assert_eq!(menu.at.1, pane.b, "at the edge the row comes in from");
    tab_to(&mut app, Hit::Pick(Pick::Mic));
    app.wheel((pane.l + 5.0, pane.t + 5.0), -20.0);
    app.tick();
    app.draw(&Record::default());
    let KeyAction::Menu(menu) = app.key(Key::Enter) else { panic!("Enter after the wheel did nothing") };
    assert_eq!(menu.at.1, pane.t, "at the edge the row went out by");
}

#[test]
fn tab_goes_on_from_what_the_mouse_clicked() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    let order: Vec<Hit> = app.stops.iter().map(|(_, h)| *h).collect();
    let before = |h: Hit| order[order.iter().position(|x| *x == h).unwrap() - 1];
    let tile = hit(&app, Hit::Tile(app.voice));
    click(&mut app, tile, false);
    app.key(Key::BackTab);
    assert_eq!(app.focus, before(Hit::Gallery));
    let effect = hit(&app, Hit::Toggle(Switch::Effect));
    click(&mut app, effect, false);
    assert!(!app.keyboard, "a click draws no ring");
    app.key(Key::BackTab);
    assert_eq!(app.focus, before(Hit::Toggle(Switch::Effect)));
}

/// Each write of settings.ini waits for the disk, here on the window's thread, so the window
/// stops for it. An arrow held down on a slider repeats about thirty times a second and once
/// the slider is at its end none of those repeats changes anything; nor does picking the voice
/// that already plays, from the gallery or the notification area.
#[test]
fn settings_are_written_only_when_they_changed() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.keyboard = true;
    app.focus = Hit::Slider(Knob::Tone);
    app.key(Key::End);
    let (saves, top) = (app.host.saves.get(), app.settings.semitones);
    for _ in 0..30 {
        app.key(Key::Right);
    }
    assert_eq!(app.settings.semitones, top, "the slider went past its own end");
    assert_eq!(app.host.saves.get(), saves, "a held arrow writes settings.ini at every repeat");
    app.key(Key::Left);
    assert!(app.host.saves.get() > saves, "a step that does move the pitch is not kept");

    let v = app.voice;
    app.choose(Fav::Voice(v), false);
    let saves = app.host.saves.get();
    app.choose(Fav::Voice(v), false);
    assert_eq!(app.host.saves.get(), saves, "picking the voice that already plays writes it again");
}

/// Rendering all the waveforms takes about 25 ms, which the window used to pay before it
/// appeared at all, and again for every tile no screen shows at once. Only what is in view
/// is rendered, and each one only once.
#[test]
fn only_the_waveforms_in_view_are_rendered() {
    let mut app = App::new(DemoHost::default(), demo::settings(), Theme::new(true, [0; 7]), 96.0);
    assert_eq!(app.glyphs.rendered(), 0, "every waveform is rendered before the window is shown");
    app.resize(WIDTH, MIN_H);
    app.draw(&Record::default());
    let shown = app.glyphs.rendered();
    assert!(shown > 0, "the tiles in view have no waveform");
    assert!(shown < voices::ALL.len(), "{shown} of {} rendered for one screen", voices::ALL.len());
    app.draw(&Record::default());
    assert_eq!(app.glyphs.rendered(), shown, "the same tiles are rendered again every frame");
}

/// A page just clicked to and a wheel just turned, with the animations' clock started.
fn animating() -> App<DemoHost> {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.gallery_max = 1000.0;
    app.gallery_scroll.target = 500.0;
    let r = hit(&app, Hit::Nav(Page::Settings));
    app.down((r.l + 5.0, r.t + 5.0), false);
    app.up();
    app.advance();
    app
}

/// Draws `frames` frames, evenly over `span`.
fn run(app: &mut App<DemoHost>, span: Duration, frames: u32) {
    let from = app.host.clock;
    for i in 1..=frames {
        app.host.clock = from + span * i / frames;
        app.advance();
    }
}

#[test]
fn an_animation_gets_as_far_in_the_same_time_at_any_refresh_rate() {
    let at = |hz: u32| {
        let mut app = animating();
        run(&mut app, Duration::from_secs(1) / 6, hz / 6);
        (app.page_in.value, app.gallery_scroll.value)
    };
    let (page, scroll) = at(30);
    assert!(page > 0.8 && page < 0.95 && scroll > 400.0, "{page} {scroll}");
    for hz in [60, 144, 240] {
        let (p, s) = at(hz);
        assert!((p - page).abs() < 0.002 && (s - scroll).abs() < 1.0, "{hz} Hz: {p} {s}, not {page} {scroll}");
    }
}

#[test]
fn a_stall_does_not_skip_an_animation_to_its_end() {
    let mut app = animating();
    app.host.clock += Duration::from_secs(2);
    app.advance();
    assert!(app.page_in.value > 0.3 && app.page_in.value < 0.6, "{}", app.page_in.value);
}

#[test]
fn frames_are_asked_for_only_until_the_animations_end() {
    for hz in [30, 144, 1000] {
        let mut app = animating();
        assert!(app.moving());
        run(&mut app, Duration::from_secs(2), 2 * hz);
        assert!(!app.moving(), "{hz} Hz: {} {}", app.page_in.value, app.gallery_scroll.value);
        app.dirty = false;
        run(&mut app, Duration::from_secs(1), hz);
        assert!(!app.dirty);
    }
}

#[test]
fn a_switch_asks_for_frames_the_moment_it_is_flipped() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    assert!(!app.moving());
    app.flip(Switch::Monitor);
    assert!(app.moving());
    // Time spent before the first frame is not part of the animation.
    app.host.clock += Duration::from_secs(1);
    app.advance();
    assert_eq!(app.switches[Switch::Monitor as usize].value, 0.0);
}

#[test]
fn the_two_second_look_around_waits_for_an_animation_to_end() {
    let mut app = animating();
    let looked = app.apps_at;
    app.host.clock += Duration::from_secs(2);
    app.housekeep();
    assert_eq!(app.apps_at, looked, "a few milliseconds of asking Windows would drop frames");
    // Never for long: something that keeps moving does not stop Goby watching.
    app.host.clock += Duration::from_secs(2);
    app.housekeep();
    assert_eq!(app.apps_at, app.host.clock);
    run(&mut app, Duration::from_secs(2), 60);
    app.host.clock += Duration::from_secs(2);
    app.housekeep();
    assert_eq!(app.apps_at, app.host.clock);
}

#[test]
fn a_click_on_a_sound_plays_it_and_stop_silences_it() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    open(&mut app, Page::Sounds);
    let tile = hit(&app, Hit::Sound(1));
    app.down((tile.l + 5.0, tile.t + 5.0), false);
    let stop = hit(&app, Hit::StopSounds);
    app.down((stop.l + 5.0, stop.t + 5.0), false);
    assert_eq!(app.host.played, [crate::sounds::key(1), ""]);
}

#[test]
fn a_sound_is_given_a_digit_from_its_menu_and_only_a_choice_is_saved() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    open(&mut app, Page::Sounds);
    let (first, second) = (crate::sounds::key(0), crate::sounds::key(1));
    assert_eq!((app.digit_of(first), app.digit_of(second)), (Some(1), Some(2)), "the first nine by default");
    let tile = hit(&app, Hit::Sound(1));
    let at = (tile.l + 5.0, tile.t + 5.0);
    let menu = app.right_click(at).expect("a menu");
    assert_eq!((menu.labels.len(), menu.checked), (10, Some(1)));
    app.menu_done(menu.pick, Some("1".into()));
    assert_eq!((app.digit_of(first), app.digit_of(second)), (None, Some(1)), "a digit has one sound");
    assert!(app.host.played.is_empty(), "a right click does not play");
    let again = Settings::parse(&app.settings.render());
    assert_eq!(again.sound_slots, app.settings.sound_slots);
    assert_eq!(again.sound_slots.len(), 9);
    // Back to how it was, and there is nothing to keep.
    for (i, digit) in [(0, "1"), (1, "2")] {
        let tile = hit(&app, Hit::Sound(i));
        let menu = app.right_click((tile.l + 5.0, tile.t + 5.0)).expect("a menu");
        app.menu_done(menu.pick, Some(digit.into()));
    }
    assert!(app.settings.sound_slots.is_empty(), "{:?}", app.settings.sound_slots);
}

#[test]
fn a_sound_can_be_played_and_given_a_digit_from_the_keyboard() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    open(&mut app, Page::Sounds);
    while app.focus != Hit::Sound(0) {
        app.key(Key::Tab);
    }
    app.key(Key::Enter);
    assert_eq!(app.host.played, [crate::sounds::key(0)]);
    assert!(matches!(app.key(Key::Star), KeyAction::Menu(_)));
}

#[test]
fn a_file_put_in_the_folder_shows_up_and_plays_by_its_name() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.shown = true;
    open(&mut app, Page::Sounds);
    let add = hit(&app, Hit::AddSounds);
    app.down((add.l + 5.0, add.t + 5.0), false);
    app.host.faults.sounds = vec!["Air raid.mp3".into()];
    wait(&mut app, 3);
    assert!(drawn(&mut app).iter().any(|t| t == "Air raid"), "shown without its ending");
    let tile = hit(&app, Hit::Sound(crate::sounds::COUNT));
    app.down((tile.l + 5.0, tile.t + 5.0), false);
    assert_eq!(app.host.played, ["Air raid.mp3"]);
}

#[test]
fn the_picker_opens_on_its_key_and_closes_on_a_digit_esc_the_key_again_or_time() {
    use sounds_page::{Picker, PickerEvent as E, PickerStep as S};
    let at = Duration::from_secs;
    let mut p = Picker::default();
    for (event, now, step) in [
        (E::Digit(1), 0, S::Nothing),
        (E::Dismiss, 0, S::Nothing),
        (E::Toggle, 10, S::Open),
        (E::Tick, 13, S::Nothing),
        (E::Digit(3), 13, S::Choose(3)),
        (E::Digit(3), 13, S::Nothing),
        (E::Toggle, 20, S::Open),
        (E::Toggle, 21, S::Close),
        (E::Toggle, 30, S::Open),
        (E::Dismiss, 31, S::Close),
        (E::Toggle, 40, S::Open),
        (E::Tick, 44, S::Close),
        (E::Tick, 45, S::Nothing),
    ] {
        assert_eq!(p.on(event, at(now)), step, "{event:?} at {now}");
    }
}

#[test]
fn a_digit_in_the_game_plays_its_sound_and_closes_the_picker() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.hotkey(Hotkey::Picker);
    let lines = app.host.picker.clone().expect("open");
    assert!(lines.first().unwrap().starts_with("1   ") && lines.last().unwrap() == "0   Random", "{lines:?}");
    app.hotkey(Hotkey::Digit(2));
    assert!(app.host.picker.is_none());
    assert_eq!(app.host.played, [crate::sounds::key(1)]);
    // 0 and Ctrl+Alt+R play some sound.
    app.hotkey(Hotkey::Picker);
    app.hotkey(Hotkey::Digit(0));
    app.hotkey(Hotkey::Random);
    assert_eq!(app.host.played.len(), 3);
    // Left alone, and with the hotkeys switched off, it goes away.
    app.hotkey(Hotkey::Picker);
    wait(&mut app, 5);
    assert!(app.host.picker.is_none());
    app.hotkey(Hotkey::Picker);
    app.flip(Switch::Hotkeys);
    assert!(app.host.picker.is_none());
}

#[test]
fn every_built_in_sound_has_a_name_in_each_language() {
    for ru in [false, true] {
        let (app, _) = window(demo::settings(), ru, WIDTH);
        assert_eq!(app.sounds.len(), crate::sounds::COUNT);
        for sound in &app.sounds {
            assert_ne!(sound.name, sound.key, "ru={ru}");
        }
    }
}

#[test]
fn a_file_that_cannot_be_read_is_named_until_another_sound_is_played() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.host.faults.sounds = vec!["Air raid.mp3".into()];
    open(&mut app, Page::Sounds);
    let said = "Could not read Air raid: try it as wav or mp3";
    app.host.unreadable = Some("Air raid.mp3".into());
    wait(&mut app, 1);
    assert!(drawn(&mut app).iter().any(|t| t == said));
    app.draw(&Record::default());
    let tile = hit(&app, Hit::Sound(0));
    app.down((tile.l + 5.0, tile.t + 5.0), false);
    assert!(!drawn(&mut app).iter().any(|t| t == said));
}

#[test]
fn the_website_does_not_offer_a_picker_it_does_not_have() {
    for (web, ctrl_alt_s) in [(false, true), (true, false)] {
        let mut host = DemoHost::default();
        host.faults.no_folder = web;
        let mut app = App::new(host, demo::settings(), Theme::new(true, [0; 7]), 96.0);
        app.resize(WIDTH, MIN_H);
        app.draw(&Record::default());
        open(&mut app, Page::Sounds);
        let texts = drawn(&mut app);
        assert_eq!(texts.iter().any(|t| t.contains("Ctrl+Alt+S")), ctrl_alt_s, "web={web}: {texts:?}");
        assert_eq!(app.hits.iter().any(|(_, h)| *h == Hit::AddSounds), !web);
    }
}

#[test]
fn the_picker_stays_shut_while_no_voice_runs() {
    let (mut app, _) = window(demo::settings(), false, WIDTH);
    app.host.faults.refuse = Some("The microphone is in use by another program");
    app.restart();
    wait(&mut app, 1);
    app.hotkey(Hotkey::Picker);
    assert!(app.host.picker.is_none(), "the digits stay the game's");
    app.host.faults.refuse = None;
    wait(&mut app, 3);
    app.hotkey(Hotkey::Picker);
    assert!(app.host.picker.is_some());
}
