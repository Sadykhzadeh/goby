//! Pointer, keys, hotkeys and the menus a click opens. Both windows feed their events in
//! here, in DIPs.

use super::sounds_page::PickerEvent;
use super::*;

impl<H: Host> App<H> {
    /// Where the menu of the row `hit` opens: under its text. The row the keyboard is on
    /// may be scrolled out of view, and then its menu opens at the edge it is past.
    pub(super) fn under(&self, hit: Hit) -> Option<(f32, f32)> {
        let (row, _) = self.stops.iter().find(|(_, h)| *h == hit)?;
        Some((row.l + 52.0, clamp(row.b, self.lay.pane.t, self.lay.pane.b)))
    }

    /// The "Add a program" menu: recent microphone users, plus "Other program…".
    fn app_popup(&self) -> Option<Popup> {
        let at = self.under(Hit::AddApp)?;
        let labels = self
            .mic_apps
            .iter()
            .map(|a| if a.active { format!("{}\t{}", a.name, tr!("programs.menu.active")) } else { a.name.clone() })
            .collect();
        Some(Popup {
            pick: None,
            labels,
            keys: self.mic_apps.iter().map(|a| a.exe.clone()).collect(),
            checked: None,
            browse: Some((tr!("programs.menu.other").into(), tr!("programs.menu.title").into())),
            at,
        })
    }

    /// The device menu under a picker card, keyed by endpoint id.
    fn device_popup(&mut self, pick: Pick) -> Option<Popup> {
        self.follow_devices();
        let at = self.under(Hit::Pick(pick))?;
        let (items, selected) =
            if pick == Pick::Mic { (&self.inputs, self.input) } else { (&self.outputs, self.output) };
        Some(Popup {
            pick: Some(pick),
            labels: items.iter().map(|e| e.name.clone()).collect(),
            keys: items.iter().map(|e| e.id.clone()).collect(),
            checked: Some(selected),
            browse: None,
            at,
        })
    }

    /// What the language menu calls a choice from settings.ini: a language by its own
    /// name, and "auto" with the one it stands for now.
    pub(super) fn language_name(&self, choice: &str) -> String {
        let name = lang::LANGUAGES[lang::resolve(choice, &self.host.language())].1;
        match choice {
            "auto" => trf!("settings.language.auto", &[("language", name)]),
            _ => name.to_string(),
        }
    }

    /// The language menu: Auto, then every language.
    fn language_popup(&self) -> Option<Popup> {
        let at = self.under(Hit::Pick(Pick::Lang))?;
        let keys: Vec<String> =
            std::iter::once("auto").chain(lang::LANGUAGES.iter().map(|l| l.0)).map(String::from).collect();
        Some(Popup {
            pick: Some(Pick::Lang),
            labels: keys.iter().map(|k| self.language_name(k)).collect(),
            checked: keys.iter().position(|k| *k == self.settings.lang),
            keys,
            browse: None,
            at,
        })
    }

    /// Shows everything in the language `choice` from now on, and keeps it.
    fn set_language(&mut self, choice: String) {
        self.settings.lang = choice;
        lang::choose(&self.settings.lang, &self.host.language());
        // Any other trouble is tried again within two seconds, and said again then.
        if self.inputs.is_empty() || self.outputs.is_empty() {
            self.status = self.missing().into();
        }
        // The tabs are measured once per language, and the marker under them follows.
        self.tab_widths.clear();
        self.tab_w = Anim::default();
        self.save();
        self.dirty = true;
    }

    /// A menu from `down` has closed, with the key of what was chosen, if anything.
    pub fn menu_done(&mut self, pick: Option<Pick>, chosen: Option<String>) {
        if let Some(key) = chosen {
            self.popup_done(pick, key);
        }
        self.hover = self.hit_at(self.mouse);
        self.dirty = true;
    }

    /// Applies what was chosen in a popup, by key: the lists may have changed meanwhile.
    fn popup_done(&mut self, pick: Option<Pick>, key: String) {
        match pick {
            None => self.route(key),
            Some(Pick::Slot) => self.digit_chosen(&key),
            Some(Pick::Lang) => self.set_language(key),
            Some(pick) => {
                let list = if pick == Pick::Mic { &self.inputs } else { &self.outputs };
                if let Some(i) = list.iter().position(|e| e.id == key) {
                    match pick {
                        Pick::Mic => (self.input, self.settings.input) = (i, key),
                        _ => (self.output, self.settings.output) = (i, key),
                    }
                    self.save();
                    self.restart();
                }
            }
        }
        self.dirty = true;
    }

    fn hit_at(&self, p: (f32, f32)) -> Hit {
        self.hits.iter().rev().find(|(r, _)| r.has(p)).map_or(Hit::None, |(_, h)| *h)
    }

    // Touch and the website's own buttons; the app has neither.
    #[cfg_attr(windows, allow(dead_code))]
    /// Something at `p` follows a press-and-drag: a slider or a scrollbar.
    pub fn draggable_at(&self, p: (f32, f32)) -> bool {
        matches!(self.hit_at(p), Hit::Slider(_) | Hit::Scrollbar(_))
    }

    fn slider_from_x(&mut self, k: Knob, x: f32) {
        let Some((_, track)) = self.tracks.iter().find(|(kk, _)| *kk == k) else { return };
        let (lo, hi, _, _) = k.range();
        let t = ((x - track.l) / track.w()).clamp(0.0, 1.0);
        self.set_knob(k, lo + t * (hi - lo));
    }

    /// A press of the main button at `p`. A menu it opens comes back to be shown, and its
    /// answer goes to `menu_done`.
    pub fn down(&mut self, p: (f32, f32), double: bool) -> Option<Popup> {
        self.point(p);
        self.pointer_used();
        let popup = self.press(double);
        if popup.is_none() {
            self.hover = self.hit_at(self.mouse);
            self.dirty = true;
        }
        popup
    }

    fn press(&mut self, double: bool) -> Option<Popup> {
        // The second press of a double click must not go to the next row, which is there now.
        if let Some((at, frames)) = &mut self.shifted
            && near(*at, self.mouse)
        {
            *frames = SETTLE;
            return None;
        }
        let hit = self.hit_at(self.mouse);
        if hit.shifts_rows() {
            self.shifted = Some((self.mouse, SETTLE));
        }
        // Tab goes on from the control that was clicked, as anywhere in Windows.
        let stop = match hit {
            Hit::Tile(_) | Hit::Star(_) | Hit::Preset(_) | Hit::DropPreset(_) => Hit::Gallery,
            hit => hit,
        };
        if self.stops.iter().any(|(_, h)| *h == stop) {
            self.focus = stop;
        }
        self.activate(hit, double)
    }

    /// Presses `hit`, from a click under the pointer or from the keyboard's focus.
    fn activate(&mut self, hit: Hit, double: bool) -> Option<Popup> {
        match hit {
            Hit::Tile(i) => self.choose(Fav::Voice(i), false),
            Hit::Preset(p) => self.choose(Fav::Preset(p), false),
            Hit::DropPreset(p) => self.drop_preset(p),
            Hit::SavePreset => self.save_preset(),
            Hit::Update => self.install_update(),
            Hit::Advanced => {
                self.advanced = !self.advanced;
                self.dirty = true;
            }
            Hit::Star(i) => self.toggle_favorite(i),
            Hit::Tab(c) => {
                self.shelf = c;
                self.gallery_scroll.target = 0.0;
                self.dirty = true;
            }
            Hit::Slider(k) if double => {
                self.set_knob(k, k.range().3);
                self.save();
            }
            Hit::Slider(k) => {
                self.drag = Some(Drag { hit, from: self.mouse });
                self.host.capture(true);
                self.slider_from_x(k, self.mouse.0);
            }
            Hit::Toggle(s) => self.flip(s),
            Hit::Pick(Pick::Lang) => return self.language_popup(),
            Hit::Pick(p) => return self.device_popup(p),
            Hit::Remove(i) => {
                if i < self.settings.routed.len() {
                    let exe = self.settings.routed.remove(i);
                    self.settings.unroute.push(exe);
                    self.save();
                    self.host.repin();
                    self.sync_apps();
                }
            }
            Hit::AddApp => return self.app_popup(),
            Hit::About => self.host.open(Link::Author),
            Hit::Scrollbar(pane) => {
                let y = self.mouse.1;
                let (view, max, a) = self.scroller(pane);
                let (top, long) = controls::thumb(view, a.value, max);
                let from = (y, a.value);
                if y < top || y >= top + long {
                    // Beside the thumb: a page that way, less a row to read on from.
                    let page = view.h() - TILE_H;
                    a.target = clamp(a.target + if y < top { -page } else { page }, 0.0, max);
                    self.dirty = true;
                } else {
                    self.drag = Some(Drag { hit, from });
                    self.host.capture(true);
                }
            }
            Hit::Nav(page) => self.go(page),
            Hit::ChooseDevice => self.go(Page::Settings),
            Hit::Offer(i) => {
                if let Some(app) = self.mic_apps.get(i) {
                    self.route(app.exe.clone());
                }
            }
            Hit::Downloads => self.host.open(Link::Downloads),
            Hit::Sound(i) => self.play_sound(i),
            Hit::StopSounds => self.host.stop_sounds(),
            Hit::AddSounds => self.host.add_sounds(),
            Hit::CableSite => {
                self.cable_opened = true;
                self.host.open(Link::Cable);
            }
            Hit::None | Hit::Gallery => {}
        }
        None
    }

    /// Turns a switch over, as a click on it does.
    pub fn flip(&mut self, s: Switch) {
        match s {
            Switch::Effect => self.settings.enabled = !self.settings.enabled,
            Switch::Gate => self.settings.gate = !self.settings.gate,
            Switch::Monitor => self.settings.monitor = !self.settings.monitor,
            Switch::Exclusive => self.settings.exclusive = !self.settings.exclusive,
            Switch::Tray => self.settings.tray = !self.settings.tray,
            Switch::Autostart => {
                self.host.set_autostart(!self.autostart);
                self.autostart = self.host.autostart();
            }
            Switch::Updates => {
                self.settings.updates = !self.settings.updates;
                if self.settings.updates {
                    self.settings.update_checked = 0;
                    self.host.check_for_update(&self.settings, Duration::ZERO);
                }
            }
            Switch::Hotkeys => {
                self.settings.hotkeys = !self.settings.hotkeys;
                self.use_hotkeys();
            }
        }
        self.apply();
        if matches!(s, Switch::Monitor | Switch::Exclusive) {
            self.restart();
        }
        self.save();
    }

    // Touch and the website's own buttons; the app has neither.
    #[cfg_attr(windows, allow(dead_code))]
    /// Whether a switch is on.
    pub fn is_on(&self, s: Switch) -> bool {
        let st = &self.settings;
        match s {
            Switch::Effect => st.enabled,
            Switch::Gate => st.gate,
            Switch::Monitor => st.monitor,
            Switch::Exclusive => st.exclusive,
            Switch::Tray => st.tray,
            Switch::Autostart => self.autostart,
            Switch::Hotkeys => st.hotkeys,
            Switch::Updates => st.updates,
        }
    }

    pub fn use_hotkeys(&mut self) {
        // Its keys are hotkeys too.
        if !self.settings.hotkeys && self.picker.is_open() {
            self.picker_event(PickerEvent::Dismiss);
        }
        self.hotkeys_ok = self.host.hotkeys(self.settings.hotkeys);
    }

    /// The installed copy downloads and installs the update; a portable one, which Goby
    /// does not manage, is sent to the release page instead.
    fn install_update(&mut self) {
        if self.update.is_none() {
            return;
        }
        if self.host.installed() {
            if self.updating == Updating::Downloading {
                return;
            }
            self.updating = Updating::Downloading;
            self.dirty = true;
        }
        self.host.update();
    }

    fn go(&mut self, page: Page) {
        if self.page != page {
            if page == Page::Sounds {
                self.list_sounds();
            }
            self.page = page;
            self.settings_scroll = Anim::default();
            // The page rises into place the way WinUI's do, unless animations are off
            // in Windows' Accessibility settings.
            if self.host.animations() {
                self.page_in = Anim { value: 0.0, target: 1.0 };
            }
            self.hits.clear();
            self.hover = Hit::None;
            // The control the keyboard was on went with the page; only the rail stays.
            if !matches!(self.focus, Hit::Nav(_)) {
                self.focus = Hit::None;
            }
        }
        self.dirty = true;
    }

    /// The mouse is in use: the focus ring goes until the keyboard is used again.
    fn pointer_used(&mut self) {
        if self.keyboard {
            self.keyboard = false;
            self.dirty = true;
        }
    }

    /// Tab and Shift+Tab: the focus moves to the next or previous stop, wrapping round, and
    /// the keyboard is in use from now on.
    fn move_focus(&mut self, back: bool) {
        let list: Vec<Hit> = self.stops.iter().map(|(_, h)| *h).collect();
        let Some(next) = step_in(&list, Some(self.focus), if back { -1 } else { 1 }) else { return };
        self.focus = next;
        self.keyboard = true;
        self.dirty = true;
        // The gallery's ring is on its chosen tile, which the wheel may have taken out of view.
        if next == Hit::Gallery
            && let Some(n) = self.filtered().iter().position(|f| self.is_chosen(*f))
        {
            self.reveal_tile(n);
        }
        // The rail is beside the pages, never scrolled; the rows of a page may be.
        let at = self.stops.iter().find(|(_, h)| *h == next).map(|(r, _)| *r);
        if let (Some(r), false) = (at, matches!(next, Hit::Nav(_))) {
            // A slider is brought in with its whole card: the title and the value are above it.
            let slider = matches!(next, Hit::Slider(_));
            self.reveal(if slider { R { t: r.t - controls::KNOB_TRACK, b: r.b + 12.0, ..r } } else { r });
        }
    }

    /// Scrolls the settings or programs page until the row at `r` is inside its pane.
    fn reveal(&mut self, r: R) {
        if self.page == Page::Voices {
            return;
        }
        let pane = self.lay.pane;
        let by = if r.t < pane.t {
            r.t - pane.t
        } else if r.b > pane.b {
            r.b - pane.b
        } else {
            return;
        };
        let a = &mut self.settings_scroll;
        a.target = clamp(a.target + by, 0.0, self.settings_max);
    }

    /// A pane that scrolls: where it is, how far it goes and where it has got to.
    fn scroller(&mut self, pane: Pane) -> (R, f32, &mut Anim) {
        match pane {
            Pane::Gallery => (self.lay.gallery, self.gallery_max, &mut self.gallery_scroll),
            Pane::Settings => (self.lay.pane, self.settings_max, &mut self.settings_scroll),
        }
    }

    /// The pointer moved to `p`.
    pub fn moved(&mut self, p: (f32, f32)) {
        if p != self.mouse {
            self.pointer_used();
        }
        self.point(p);
        match self.drag.as_ref().map(|d| (d.hit, d.from)) {
            Some((Hit::Slider(k), _)) => self.slider_from_x(k, self.mouse.0),
            Some((Hit::Scrollbar(pane), (y0, s0))) => {
                let y = self.mouse.1;
                let (view, max, a) = self.scroller(pane);
                let content = view.h() + max;
                let to = clamp(s0 + (y - y0) * content / view.h(), 0.0, max);
                *a = Anim { value: to, target: to };
                self.dirty = true;
            }
            _ => {}
        }
        self.hover_now();
    }

    fn point(&mut self, p: (f32, f32)) {
        self.mouse = p;
        self.pointed = true;
    }

    /// Lights up what is under the pointer now, and only that.
    pub(super) fn hover_now(&mut self) {
        let hover = self.hit_at(self.mouse);
        if hover != self.hover {
            self.hover = hover;
            self.dirty = true;
        }
    }

    /// The pointer left the window.
    pub fn left(&mut self) {
        self.pointed = false;
        self.hover = Hit::None;
        self.dirty = true;
    }

    /// The main button came up.
    pub fn up(&mut self) {
        if self.drag.take().is_some() {
            self.host.capture(false);
            self.save();
            self.dirty = true;
        }
    }

    /// A right click stars or unstars the voice under it, and opens a sound's digit menu.
    pub fn right_click(&mut self, p: (f32, f32)) -> Option<Popup> {
        self.point(p);
        match self.hit_at(self.mouse) {
            Hit::Tile(i) | Hit::Star(i) => self.toggle_favorite(i),
            Hit::Sound(i) => return self.digit_popup(i),
            _ => {}
        }
        None
    }

    /// Scrolls the settings or programs page down by so many of its cards.
    fn scroll_page(&mut self, cards: f32) {
        let a = &mut self.settings_scroll;
        a.target = clamp(a.target + cards * 72.0, 0.0, self.settings_max);
        self.dirty = true;
    }

    /// The wheel turned by `notches` (positive away from the user) with the pointer at `p`.
    pub fn wheel(&mut self, p: (f32, f32), notches: f32) {
        self.point(p);
        if self.page != Page::Voices {
            self.scroll_page(-notches);
        } else if self.lay.tabs.has(self.mouse) {
            self.tab_scroll = clamp(self.tab_scroll - notches * 80.0, 0.0, self.tab_max);
        } else if self.lay.gallery.has(self.mouse) {
            let a = &mut self.gallery_scroll;
            a.target = clamp(a.target - notches * (TILE_H + TILE_GAP), 0.0, self.gallery_max);
        }
        self.dirty = true;
    }

    // Touch and the website's own buttons; the app has neither.
    #[cfg_attr(windows, allow(dead_code))]
    /// A finger dragged the pane under `p` by `dy` DIPs. False when there is no pane there or
    /// it is already at that end, so the page around the window can scroll instead.
    pub fn drag_scroll(&mut self, p: (f32, f32), dy: f32) -> bool {
        let (a, max) = if self.page != Page::Voices && self.lay.pane.has(p) {
            (&mut self.settings_scroll, self.settings_max)
        } else if self.page == Page::Voices && self.lay.gallery.has(p) {
            (&mut self.gallery_scroll, self.gallery_max)
        } else {
            return false;
        };
        let to = clamp(a.target - dy, 0.0, max);
        if to == a.target {
            return false;
        }
        *a = Anim { value: to, target: to };
        self.dirty = true;
        // The page sends its wheel here too, with the pointer where it was. A finger is not where
        // it last tapped, and nothing is under a pointer then.
        if !near(p, self.mouse) {
            self.left();
        }
        true
    }

    // The app's window has nothing around it for Tab to go on to.
    #[cfg_attr(windows, allow(dead_code))]
    /// Whether `key` is a Tab from the last control, or a Shift+Tab from the first, that goes
    /// on to the page around the window rather than round to its other end.
    pub fn tab_leaves(&self, key: Key) -> bool {
        let end = match key {
            Key::Tab => self.stops.last(),
            Key::BackTab => self.stops.first(),
            _ => None,
        };
        self.keyboard && end.is_some_and(|(_, h)| *h == self.focus)
    }

    // The app's window keeps its place while another program has the keyboard.
    #[cfg_attr(windows, allow(dead_code))]
    /// The keyboard went elsewhere on the page: coming back starts at the near end again.
    pub fn blur(&mut self) {
        self.focus = Hit::None;
        self.pointer_used();
    }

    /// Arrow keys walk the gallery like a native grid view, from the gallery's own focus or
    /// from none, as a click on a tile leaves it, and scroll the other pages. Enter and
    /// Space press the control the keyboard is on; a menu that press opens comes back to be
    /// shown.
    pub fn key(&mut self, key: Key) -> KeyAction {
        if matches!(key, Key::Tab | Key::BackTab) {
            self.move_focus(key == Key::BackTab);
            return KeyAction::Handled;
        }
        if matches!(key, Key::Enter | Key::Space) && self.keyboard {
            return match self.focus {
                Hit::None | Hit::Gallery | Hit::Slider(_) => KeyAction::Ignored,
                hit => {
                    let menu = self.activate(hit, false);
                    // The next row is in this one's place now, and a key held down would press
                    // that too: the focus goes to the page's own item, which does nothing here.
                    if hit.shifts_rows() {
                        self.focus = Hit::Nav(self.page);
                    }
                    menu.map_or(KeyAction::Handled, KeyAction::Menu)
                }
            };
        }
        // The arrows move a focused slider one step and Home and End all the way, and leave the
        // gallery to its own focus.
        if let (true, Hit::Slider(k)) = (self.keyboard, self.focus) {
            let (lo, hi, step, _) = k.range();
            let to = match key {
                Key::Right | Key::Up => Some(self.knob(k) + step),
                Key::Left | Key::Down => Some(self.knob(k) - step),
                Key::Home => Some(lo),
                Key::End => Some(hi),
                _ => None,
            };
            if let Some(to) = to {
                self.set_knob(k, to);
                self.save();
                return KeyAction::Handled;
            }
        }
        // The star key on a sound opens its digit menu, as a right click does.
        if let (Key::Star, true, Hit::Sound(i)) = (key, self.keyboard, self.focus) {
            return self.digit_popup(i).map_or(KeyAction::Ignored, KeyAction::Menu);
        }
        if self.page != Page::Voices {
            // Esc and Backspace go back, as in Windows Settings.
            if matches!(key, Key::Escape | Key::Back) {
                self.go(Page::Voices);
                return KeyAction::Handled;
            }
            let by = match key {
                Key::Up => -1.0,
                Key::Down => 1.0,
                Key::Home => f32::NEG_INFINITY,
                Key::End => f32::INFINITY,
                _ => return KeyAction::Ignored,
            };
            if self.settings_max == 0.0 {
                return KeyAction::Ignored;
            }
            self.scroll_page(by);
            return KeyAction::Handled;
        }
        // The star of the chosen tile: a catalog voice's goes on or off, and a saved voice leaves
        // Favorites, as with its × button. It plays on, so it can be saved again.
        if key == Key::Star {
            match self.current() {
                Fav::Preset(p) if self.shelf == Shelf::Favorites => self.drop_preset(p),
                _ => self.toggle_favorite(self.voice),
            }
            return KeyAction::Handled;
        }
        // On another control the rest would pick a voice, and lose the pitch, out of sight. One
        // that is gone, such as the save button once it is pressed, holds no key back.
        if self.keyboard && self.focus != Hit::Gallery && self.stops.iter().any(|(_, h)| *h == self.focus) {
            return KeyAction::Ignored;
        }
        let list = self.filtered();
        if list.is_empty() {
            return KeyAction::Ignored;
        }
        let (cols, last) = (self.lay.cols, list.len() - 1);
        let pos = list.iter().position(|f| self.is_chosen(*f));
        let next = match (key, pos) {
            (Key::Home, _) => 0,
            (Key::End, _) => last,
            (Key::Left | Key::Right | Key::Up | Key::Down, None) => 0,
            // Past the tiles that would change nothing: from one of those the way on is the same.
            (Key::Left, Some(p)) => (0..p).rev().find(|n| !self.plays(list[*n])).unwrap_or(p),
            (Key::Right, Some(p)) => (p + 1..=last).find(|n| !self.plays(list[*n])).unwrap_or(p),
            (Key::Up, Some(p)) => p.checked_sub(cols).unwrap_or(p),
            // From above the gap in a last row that is not full, to that row's last tile.
            (Key::Down, Some(p)) if p / cols < last / cols => (p + cols).min(last),
            (Key::Down, Some(p)) => p,
            _ => return KeyAction::Ignored,
        };
        // Picking a voice puts its pitch back; an arrow that has nowhere to go must not.
        if Some(next) != pos {
            self.choose(list[next], false);
        }
        self.reveal_tile(next);
        KeyAction::Handled
    }

    /// Scrolls the gallery until its tile `n` is in view.
    fn reveal_tile(&mut self, n: usize) {
        let row = (n / self.lay.cols) as f32 * (TILE_H + TILE_GAP);
        let a = &mut self.gallery_scroll;
        if row < a.target {
            a.target = row;
        } else if row + TILE_H > a.target + self.lay.gallery.h() {
            a.target = (row + TILE_H - self.lay.gallery.h()).min(self.gallery_max);
        }
    }

    pub fn hotkey(&mut self, action: Hotkey) {
        let step = match action {
            Hotkey::Toggle => {
                self.settings.enabled = !self.settings.enabled;
                self.apply();
                self.save();
                self.dirty = true;
                return;
            }
            Hotkey::Next => 1,
            Hotkey::Previous => -1,
            Hotkey::Picker => return self.picker_event(PickerEvent::Toggle),
            Hotkey::Digit(d) => return self.picker_event(PickerEvent::Digit(d)),
            Hotkey::Dismiss => return self.picker_event(PickerEvent::Dismiss),
            Hotkey::Random => return self.play_any(),
        };
        // Favourites when there are any, otherwise every voice but Off, which the toggle covers.
        let mut list = self.favorites();
        if list.is_empty() {
            list = (1..voices::ALL.len()).map(Fav::Voice).collect();
        }
        // Past the ones that would change nothing: from one of those the next step is the same.
        let mut at = self.current();
        for _ in 0..list.len() {
            let Some(f) = step_in(&list, Some(at), step) else { return };
            at = f;
            if !self.plays(f) {
                break;
            }
        }
        self.choose(at, true);
    }
}

/// The entry `step` places away from `current` in `list`, wrapping around. From outside the
/// list a step forward lands on its first entry and a step back on its last.
fn step_in<T: Copy + PartialEq>(list: &[T], current: Option<T>, step: isize) -> Option<T> {
    if list.is_empty() {
        return None;
    }
    let len = list.len() as isize;
    let at = match current.and_then(|c| list.iter().position(|x| *x == c)) {
        Some(pos) => (pos as isize + step).rem_euclid(len),
        None if step > 0 => 0,
        None => len - 1,
    };
    Some(list[at as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepping_wraps_around_and_enters_from_either_end() {
        let list = [1, 2, 3, 4];
        assert_eq!(step_in(&list, Some(1), 1), Some(2));
        assert_eq!(step_in(&list, Some(4), 1), Some(1));
        assert_eq!(step_in(&list, Some(1), -1), Some(4));
        assert_eq!(step_in(&list, Some(0), 1), Some(1));
        assert_eq!(step_in(&list, Some(0), -1), Some(4));
        assert_eq!(step_in(&list, None, 1), Some(1));
        assert_eq!(step_in::<usize>(&[], Some(1), 1), None);
    }
}
