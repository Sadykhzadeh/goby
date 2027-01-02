//! The soundboard: its page, and which nine sounds the digits stand for.

use super::*;

/// The digits that play a sound, 1 to 9.
const DIGITS: usize = 9;
const SOUND_H: f32 = 56.0;

/// How long the in-game picker waits for a key.
const PICKER_OPEN_FOR: Duration = Duration::from_secs(4);

/// Whether the in-game picker is open, and until when.
#[derive(Default)]
pub(super) struct Picker {
    until: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PickerEvent {
    /// Its own shortcut.
    Toggle,
    Digit(u8),
    Dismiss,
    /// Time has passed.
    Tick,
}

/// What an event asks of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PickerStep {
    Nothing,
    Open,
    Close,
    /// Close, and play what is on this digit; 0 for any sound.
    Choose(u8),
}

impl Picker {
    pub fn is_open(&self) -> bool {
        self.until.is_some()
    }

    pub fn on(&mut self, event: PickerEvent, now: Duration) -> PickerStep {
        let Some(until) = self.until else {
            if event != PickerEvent::Toggle {
                return PickerStep::Nothing;
            }
            self.until = Some(now + PICKER_OPEN_FOR);
            return PickerStep::Open;
        };
        let step = match event {
            PickerEvent::Toggle | PickerEvent::Dismiss => PickerStep::Close,
            PickerEvent::Digit(d) => PickerStep::Choose(d),
            PickerEvent::Tick if now >= until => PickerStep::Close,
            PickerEvent::Tick => return PickerStep::Nothing,
        };
        self.until = None;
        step
    }
}

/// A sound to play: how settings.ini and the host know it, and what its tile says.
pub(super) struct Sound {
    pub key: String,
    pub name: String,
}

/// What a built-in sound is called. One this list does not know goes by its id.
fn title(key: &str) -> String {
    let name = match key {
        "airhorn" => tr!("sound.airhorn"),
        "badumtss" => tr!("sound.badumtss"),
        "sadtrombone" => tr!("sound.sadtrombone"),
        "buzzer" => tr!("sound.buzzer"),
        "ding" => tr!("sound.ding"),
        "crickets" => tr!("sound.crickets"),
        "drumroll" => tr!("sound.drumroll"),
        "boing" => tr!("sound.boing"),
        "laser" => tr!("sound.laser"),
        "quack" => tr!("sound.quack"),
        "whistle" => tr!("sound.whistle"),
        "applause" => tr!("sound.applause"),
        _ => key,
    };
    name.into()
}

impl<H: Host> App<H> {
    /// Lists the sounds there are to play.
    pub(super) fn list_sounds(&mut self) {
        let mut sounds: Vec<Sound> = (0..crate::sounds::COUNT)
            .map(|i| Sound { key: crate::sounds::key(i).into(), name: title(crate::sounds::key(i)) })
            .collect();
        let own = self.host.own_sounds();
        self.own_folder = own.is_some();
        // A file is known by its whole name, which no built-in's id can be, and shown without its ending.
        sounds.extend(own.unwrap_or_default().into_iter().map(|key| {
            let name = key.rsplit_once('.').map_or(key.as_str(), |(name, _)| name).to_string();
            Sound { key, name }
        }));
        self.dirty |= !sounds.iter().map(|s| &s.key).eq(self.sounds.iter().map(|s| &s.key));
        self.sounds = sounds;
    }

    /// What each digit plays, as keys, empty for a digit with nothing on it. With nothing
    /// chosen yet these are the first nine sounds.
    pub(super) fn slots(&self) -> Vec<String> {
        let chosen = &self.settings.sound_slots;
        let mut slots: Vec<String> = match chosen.is_empty() {
            true => self.sounds.iter().take(DIGITS).map(|s| s.key.clone()).collect(),
            false => chosen.clone(),
        };
        slots.resize(DIGITS, String::new());
        slots
    }

    /// The digit that plays `key`.
    pub(super) fn digit_of(&self, key: &str) -> Option<usize> {
        self.slots().iter().position(|k| k == key).map(|at| at + 1)
    }

    /// Puts `key` on `digit`, or on none for 0. A sound has one digit and a digit one sound.
    fn assign(&mut self, key: &str, digit: usize) {
        let mut slots = self.slots();
        slots.iter_mut().filter(|k| *k == key).for_each(String::clear);
        if let Some(slot) = digit.checked_sub(1).and_then(|at| slots.get_mut(at)) {
            *slot = key.into();
        }
        // Back to what nobody chose: nothing to keep.
        self.settings.sound_slots.clear();
        if slots != self.slots() {
            self.settings.sound_slots = slots;
        }
        self.save();
        self.dirty = true;
    }

    pub(super) fn play_sound(&mut self, i: usize) {
        if let Some(sound) = self.sounds.get(i) {
            self.dirty |= self.unreadable.take().is_some();
            self.host.play(&sound.key);
        }
    }

    pub(super) fn picker_event(&mut self, event: PickerEvent) {
        // With no voice running nothing would sound: not worth taking the digits for.
        if event == PickerEvent::Toggle && !self.picker.is_open() && !(self.healthy && self.host.running()) {
            return;
        }
        match self.picker.on(event, self.host.now()) {
            PickerStep::Nothing => {}
            PickerStep::Open => {
                // The folder may have changed since the page was last looked at.
                self.list_sounds();
                let lines = self.picker_lines();
                self.host.picker(Some(&lines));
            }
            PickerStep::Close => self.host.picker(None),
            PickerStep::Choose(digit) => {
                self.host.picker(None);
                match usize::from(digit).checked_sub(1) {
                    None => self.play_any(),
                    Some(at) => {
                        let slot = self.slots().swap_remove(at);
                        if let Some(i) = self.sounds.iter().position(|s| s.key == slot) {
                            self.play_sound(i);
                        }
                    }
                }
            }
        }
    }

    /// The digits that have a sound, and 0 for any.
    fn picker_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = (1..)
            .zip(self.slots())
            .filter_map(|(digit, key)| {
                self.sounds.iter().find(|s| s.key == key).map(|s| format!("{digit}   {}", s.name))
            })
            .collect();
        lines.push(format!("0   {}", tr!("sounds.random")));
        lines
    }

    /// Plays any of the sounds.
    pub(super) fn play_any(&mut self) {
        // Xorshift, stirred with the clock: nothing here needs better than that.
        let mut x = self.random ^ self.host.now().as_nanos() as u64 | 1;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.random = x;
        if let Some(i) = x.checked_rem(self.sounds.len() as u64) {
            self.play_sound(i as usize);
        }
    }

    /// The menu of a sound's tile: which digit plays it.
    pub(super) fn digit_popup(&mut self, i: usize) -> Option<Popup> {
        let at = self.under(Hit::Sound(i))?;
        let key = self.sounds.get(i)?.key.clone();
        let slots = self.slots();
        let mut labels: Vec<String> = (1..=DIGITS)
            .map(|d| match self.sounds.iter().find(|s| s.key == slots[d - 1]) {
                Some(held) => trf!("sounds.digit.held", &[("digit", &d.to_string()), ("sound", &held.name)]),
                None => trf!("sounds.digit", &[("digit", &d.to_string())]),
            })
            .collect();
        labels.push(tr!("sounds.digit.none").into());
        let checked = Some(self.digit_of(&key).map_or(DIGITS, |d| d - 1));
        let keys = (1..=DIGITS).chain([0]).map(|d| d.to_string()).collect();
        self.slotting = key;
        Some(Popup { pick: Some(Pick::Slot), labels, keys, checked, browse: None, at })
    }

    /// The answer of `digit_popup`.
    pub(super) fn digit_chosen(&mut self, digit: &str) {
        let key = std::mem::take(&mut self.slotting);
        if let Some(digit) = crate::settings::whole(digit) {
            self.assign(&key, digit as usize);
        }
    }

    pub(super) fn draw_sounds(&mut self, g: &dyn Canvas) {
        let th = self.theme;
        g.text(tr!("page.sounds"), Font::Title, self.lay.title, Align::Start, th.text());
        let scroll = self.settings_scroll.value.min(self.settings_max);
        let (x, w) = (self.lay.pane.l, self.lay.pane.w() - GUTTER);
        let mut y = self.lay.pane.t - scroll;
        g.clip(self.lay.pane);

        // A file that did not play is named where the eye goes for what a click does.
        let (help, color) = match &self.unreadable {
            Some(key) => {
                let name = self.sounds.iter().find(|s| s.key == *key).map_or(key.as_str(), |s| &s.name);
                (trf!("sounds.unreadable", &[("sound", name)]), th.accent())
            }
            // Where there is no folder there is no picker to open in a game either.
            None if !self.own_folder => (tr!("sounds.help.web").into(), th.text_secondary()),
            None => (tr!("sounds.help").into(), th.text_secondary()),
        };
        g.text(&help, Font::Caption, R::new(x + 2.0, y, w, 18.0), Align::Start, color);
        y += 30.0;
        self.slider_card(g, &mut y, Knob::Sound, glyph::VOLUME, tr!("sounds.volume"));
        let (stop, stop_desc) = (tr!("sounds.stop"), tr!("sounds.stop.desc"));
        self.row_card(g, &mut y, Hit::StopSounds, glyph::REMOVE, stop, stop_desc);
        if self.own_folder {
            let (add, add_desc) = (tr!("sounds.add"), tr!("sounds.add.desc"));
            self.row_card(g, &mut y, Hit::AddSounds, glyph::ADD, add, add_desc);
        }
        y += 16.0;

        let cols = (((w + TILE_GAP) / (TILE_MIN_W + TILE_GAP)) as usize).max(1);
        let tile_w = (w - TILE_GAP * (cols - 1) as f32) / cols as f32;
        let slots = self.slots();
        for (i, sound) in self.sounds.iter().enumerate() {
            let (row, col) = (i / cols, i % cols);
            let (l, t) = (x + col as f32 * (tile_w + TILE_GAP), y + row as f32 * (SOUND_H + TILE_GAP));
            let r = R::new(l, t, tile_w, SOUND_H);
            let hit = Hit::Sound(i);
            self.stops.push((r, hit));
            if !r.intersects(&self.lay.pane) {
                continue;
            }
            g.fill(r, 4.0, if self.hover == hit { th.control_hover() } else { th.card() });
            g.stroke(r, 4.0, th.card_stroke(), 1.0);
            let digit = slots.iter().position(|k| *k == sound.key);
            let name = R::new(r.l + 14.0, r.t, tile_w - if digit.is_some() { 48.0 } else { 28.0 }, SOUND_H);
            g.text(&sound.name, Font::Body, name, Align::Start, th.text());
            if let Some(at) = digit {
                let mark = R::new(r.r - 30.0, r.t, 16.0, SOUND_H);
                g.text(&(at + 1).to_string(), Font::Strong, mark, Align::End, th.accent());
            }
            let visible = R { t: r.t.max(self.lay.pane.t), b: r.b.min(self.lay.pane.b), ..r };
            self.hits.push((visible, hit));
        }
        y += self.sounds.len().div_ceil(cols) as f32 * (SOUND_H + TILE_GAP);

        g.unclip();
        let content = y + scroll - self.lay.pane.t;
        self.settings_max = (content - self.lay.pane.h()).max(0.0);
        self.settings_scroll.target = self.settings_scroll.target.min(self.settings_max);
        self.scrollbar(g, self.lay.pane, scroll, self.settings_max, Pane::Settings);
    }
}
