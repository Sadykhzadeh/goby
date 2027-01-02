//! Remembers the last devices and voice in %APPDATA%\Goby\settings.ini (plain key=value).

use std::io;
use std::time::Duration;

// The website builds this file too; it keeps its settings in the page, not in files.
#[cfg(windows)]
use crate::files;

/// The most that is kept of settings this version does not know. A damaged file is read as
/// such too, and what it holds should not be carried along without end.
const UNKNOWN_MAX: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub input: String,
    pub output: String,
    /// Voice id from the catalog; ids are stable across versions.
    pub voice: String,
    pub semitones: f32,
    pub volume: f32,
    pub monitor: bool,
    /// Effect on; off sends your own voice (still gained and gated).
    pub enabled: bool,
    pub mic_gain_db: f32,
    pub gate: bool,
    pub gate_db: f32,
    /// Share of the original voice mixed back in, 0..1.
    pub dry_mix: f32,
    /// Take the mic in exclusive mode for shorter packets (falls back if refused). Off by
    /// default: while on, no other program can record from that mic. Saved as
    /// `exclusive_mic`; the old `exclusive` key was on by default and is ignored.
    pub exclusive: bool,
    /// Programs (lower-case exe names) whose microphone is pinned to Goby.
    pub routed: Vec<String>,
    /// Programs to hand back to the default mic the next time they run.
    pub unroute: Vec<String>,
    /// The cable was offered a rename once; never prompt for it again.
    pub cable_named_tried: bool,
    /// Closing the window leaves Goby running in the notification area.
    pub tray: bool,
    /// The first close to the tray said where Goby went; it says so only once.
    pub tray_told: bool,
    /// Ctrl+Alt+G and Ctrl+Alt+Page Up/Down work from inside other programs.
    pub hotkeys: bool,
    /// Starred voice ids, in the order they were starred.
    pub favorites: Vec<String>,
    /// Voices saved with their own pitch, volume and mix, in the order they were saved.
    pub presets: Vec<Preset>,
    /// Look for a newer signed release once a day.
    pub updates: bool,
    /// How loud the soundboard plays.
    pub sound_volume: f32,
    /// The sounds on the digits 1 to 9, empty for a digit with none. No entries at all
    /// means nothing was chosen.
    pub sound_slots: Vec<String>,
    /// When that was last done, in seconds since 1970.
    pub update_checked: u64,
    /// A language code from `lang::LANGUAGES`, or "auto" for the system's.
    pub lang: String,
    /// Where the window was when it was last hidden or closed; `None` lets Windows choose.
    pub window: Option<Placement>,
    /// Lines with keys this version does not know, from a newer one: saved as they were read.
    pub unknown: String,
    /// There is a settings.ini, but it could not be read. These are the defaults then, and
    /// saving them would replace what it holds.
    pub unread: bool,
}

/// The window's normal (not maximised) rectangle in screen pixels, and whether it was
/// maximised. Saved as `x,y,w,h,max`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}

/// `x,y,w,h,max` with the maximised flag as 0 or 1. Anything else, or a window with no
/// area, is dropped: the window then opens where Windows puts it.
#[inline(never)]
fn placement(dst: &mut Option<Placement>, v: &str) {
    let int = |s: &str| {
        let s = s.trim();
        let (neg, digits) = s.strip_prefix('-').map_or((false, s), |d| (true, d));
        let n = i32::try_from(whole(digits)?).ok()?;
        Some(if neg { -n } else { n })
    };
    let mut parts = v.split(',');
    *dst = (|| {
        let (x, y, w, h) = (int(parts.next()?)?, int(parts.next()?)?, int(parts.next()?)?, int(parts.next()?)?);
        let maximized = match parts.next()?.trim() {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        (parts.next().is_none() && w > 0 && h > 0).then_some(Placement { x, y, w, h, maximized })
    })();
}

/// A voice as someone tuned it, saved under the name of the voice and its changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub voice: String,
    pub semitones: f32,
    pub dry_mix: f32,
    pub volume: f32,
}

impl Preset {
    /// Whether the voice is set exactly like this now.
    pub fn matches(&self, voice: &str, semitones: f32, dry_mix: f32, volume: f32) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() < 0.005;
        self.voice == voice
            && near(self.semitones, semitones)
            && near(self.dry_mix, dry_mix)
            && near(self.volume, volume)
    }
}

/// `voice:semitones:mix:volume` entries separated by `;`; malformed ones are dropped.
/// Out of line, like `number` and `parse`: inlined, each copy costs more than the call.
#[inline(never)]
fn presets(dst: &mut Vec<Preset>, v: &str) {
    *dst = v
        .split(';')
        .filter_map(|entry| {
            let mut parts = entry.trim().split(':');
            let voice = parts.next()?.trim().to_ascii_lowercase();
            let mut number = || parse_decimal(parts.next()?.trim());
            let (semitones, dry_mix, volume) = (number()?, number()?, number()?);
            (!voice.is_empty()).then(|| Preset {
                voice,
                semitones: semitones.clamp(-12.0, 12.0),
                dry_mix: dry_mix.clamp(0.0, 1.0),
                volume: volume.clamp(0.0, 2.0),
            })
        })
        .collect();
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input: String::new(),
            output: String::new(),
            voice: "minion".into(),
            semitones: 0.0,
            volume: 1.0,
            monitor: false,
            enabled: true,
            mic_gain_db: 0.0,
            gate: false,
            gate_db: -50.0,
            dry_mix: 0.0,
            exclusive: false,
            routed: Vec::new(),
            unroute: Vec::new(),
            cable_named_tried: false,
            tray: true,
            tray_told: false,
            hotkeys: true,
            favorites: Vec::new(),
            presets: Vec::new(),
            updates: true,
            sound_volume: 1.0,
            sound_slots: Vec::new(),
            update_checked: 0,
            lang: "auto".into(),
            window: None,
            unknown: String::new(),
            unread: false,
        }
    }
}

/// Comma-separated executable names or voice ids, lower-cased, empty entries dropped and
/// repeated ones kept once. A file name can hold a comma or a percent sign, so `join` writes
/// each as `%2C` or `%25` and this reads them back.
fn list(dst: &mut Vec<String>, v: &str) {
    dst.clear();
    for s in v.split(',') {
        let s = s.trim().replace("%2C", ",").replace("%2c", ",").replace("%25", "%").to_ascii_lowercase();
        if !s.is_empty() && !dst.contains(&s) {
            dst.push(s);
        }
    }
}

fn join(items: &[String]) -> String {
    items.iter().map(|s| s.replace('%', "%25").replace(',', "%2C")).collect::<Vec<_>>().join(",")
}

/// The soundboard's digits in order, written like a list but keeping empty places and case,
/// as a sound can be a file's name.
fn slots(dst: &mut Vec<String>, v: &str) {
    dst.clear();
    if !v.is_empty() {
        let plain = |s: &str| s.trim().replace("%2C", ",").replace("%25", "%");
        dst.extend(v.split(',').take(9).map(plain));
    }
}

/// A switch: 1, true, on or yes, and 0, false, off or no, in any case. Anything else leaves
/// it as it is.
#[inline(never)]
fn switch(dst: &mut bool, v: &str) {
    let is = |words: [&str; 4]| words.iter().any(|w| v.eq_ignore_ascii_case(w));
    if is(["1", "true", "on", "yes"]) {
        *dst = true;
    } else if is(["0", "false", "off", "no"]) {
        *dst = false;
    }
}

/// A knob's value, or `default` when it is not a finite number. "NaN" parses as a float
/// and comes through `clamp` unchanged, and one NaN gain turns every sample after it to NaN.
#[inline(never)]
fn number(v: &str, default: f32, lo: f32, hi: f32) -> f32 {
    crate::fx::clamp(parse_decimal(v).unwrap_or(default), lo, hi)
}

/// What `str::parse::<u64>` reads: an optional `+`, then decimal digits that fit.
/// The std parser is generic and comes in once per integer type; this is one small copy.
pub fn whole(s: &str) -> Option<u64> {
    let d = s.strip_prefix('+').unwrap_or(s);
    if d.is_empty() {
        return None;
    }
    d.bytes().try_fold(0u64, |n, c| n.checked_mul(10)?.checked_add((c as char).to_digit(10)? as u64))
}

/// What `str::parse::<f32>` reads, kept only when finite: a sign, digits with an optional
/// fraction, an optional exponent. The std parser handles every corner of IEEE rounding and
/// brings 15 KB of tables with it; the numbers in settings.ini are short, and for them one
/// exact division in f64 lands on the same f32 (the tests compare the two widely).
pub fn parse_decimal(s: &str) -> Option<f32> {
    let (neg, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let (mantissa, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s, None),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    // Up to 18 digits are exact in a u64; past that they are far below an f32's precision.
    let (mut m, mut e) = (0u64, 0i32);
    for (i, c) in int.bytes().chain(frac.bytes()).enumerate() {
        let d = (c as char).to_digit(10)? as u64;
        let fraction = i >= int.len();
        if m < 100_000_000_000_000_000 {
            m = m * 10 + d;
            e -= fraction as i32;
        } else {
            e += !fraction as i32;
        }
    }
    if let Some(x) = exp {
        let (eneg, x) = match x.as_bytes().first() {
            Some(b'-') => (true, &x[1..]),
            Some(b'+') => (false, &x[1..]),
            _ => (false, x),
        };
        if x.is_empty() {
            return None;
        }
        // Far past where an f32 overflows or vanishes; saturating keeps the sum in range.
        let n = x.bytes().try_fold(0i32, |n, c| Some((n * 10 + (c as char).to_digit(10)? as i32).min(1000)))?;
        e += if eneg { -n } else { n };
    }
    // Powers of ten up to 1e22 are exact in f64, so for those m / 10^k is one rounding.
    let mut p = 1f64;
    for _ in 0..e.unsigned_abs().min(400) {
        p *= 10.0;
    }
    let v = match m {
        0 => 0.0,
        _ if e < 0 => m as f64 / p,
        _ => m as f64 * p,
    };
    let v = (if neg { -v } else { v }) as f32;
    v.is_finite().then_some(v)
}

/// A text value written on one line: a line break in it would end the line early, and the
/// rest of it would be read as a setting of its own.
fn one_line(v: &str) -> String {
    v.replace('\n', " ")
}

/// Adds a line of a setting this version does not know, unless its key is not one Goby would
/// write or there are too many.
fn keep(dst: &mut String, key: &str, v: &str) {
    let named = !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if named && dst.len() + key.len() + v.len() + 2 <= UNKNOWN_MAX {
        for part in [key, "=", v, "\n"] {
            dst.push_str(part);
        }
    }
}

/// Replaces a text value in place.
#[inline(never)]
fn set(dst: &mut String, v: &str) {
    dst.clear();
    dst.push_str(v);
}

/// `format!("{v}")` without core's float printer (Grisu with a Dragon fallback, about 15 KB
/// of the exe): the fewest decimals that read back as the same f32. `v` times 10^12 is
/// still exact in an f64, so this matches `{}` for everything with at most 12 decimals,
/// which covers every f32 from 0.001 up to 2^24; the knobs, presets and latency all stay
/// inside that. Smaller fractions come out rounded to 12 decimals instead.
pub fn write_decimal(v: f32) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    let mut out = String::new();
    if v.is_sign_negative() {
        out.push('-');
    }
    let a = v.abs();
    if a.is_infinite() {
        out.push_str("inf");
        return out;
    }
    let x = a as f64;
    let mut buf = [0u8; 48];
    let mut scale = 1.0f64;
    for places in 0..=12 {
        let scaled = x * scale;
        let low = scaled as u64;
        let frac = scaled - low as f64;
        let near = if frac >= 0.5 { [low + 1, low] } else { [low, low + 1] };
        for n in near {
            let s = fixed(&mut buf, n, places);
            if parse_decimal(s) == Some(a) {
                out.push_str(s);
                return out;
            }
            if places == 12 {
                out.push_str(s.trim_end_matches('0').trim_end_matches('.'));
                return out;
            }
        }
        scale *= 10.0;
    }
    out
}

/// `format!("{v:+}")` for a finite `v`.
pub fn signed(v: f32) -> String {
    let s = write_decimal(v);
    if v.is_sign_negative() { s } else { "+".to_string() + &s }
}

/// `n / 10^places` written out with exactly `places` decimals.
#[inline(never)]
fn fixed(buf: &mut [u8; 48], mut n: u64, places: usize) -> &str {
    let mut i = buf.len();
    let mut digits = 0;
    while n > 0 || digits <= places {
        if digits == places && places > 0 {
            i -= 1;
            buf[i] = b'.';
        }
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        digits += 1;
    }
    std::str::from_utf8(&buf[i..]).unwrap_or_default()
}

/// Tries up to `times` times, 20 ms apart, while a file is there but does not open. An antivirus
/// or a sync client looks into a file that has just changed and keeps others out meanwhile.
fn retry<T>(times: usize, mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut result = attempt();
    for _ in 1..times {
        if !result.as_ref().is_err_and(|e| e.kind() != io::ErrorKind::NotFound) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        result = attempt();
    }
    result
}

#[cfg(windows)]
fn path() -> Option<String> {
    Settings::dir().map(|d| format!("{d}\\settings.ini"))
}

impl Settings {
    /// `%APPDATA%\Goby`, where the settings live.
    #[cfg(windows)]
    pub fn dir() -> Option<String> {
        std::env::var("APPDATA").ok().map(|d| format!("{}\\Goby", d.trim_end_matches('\\')))
    }

    #[inline(never)]
    pub fn parse(text: &str) -> Settings {
        // Notepad can put a byte-order mark in front of the first key when it saves.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut s = Settings::default();
        let mut has_voice = false;
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            match k.trim() {
                "input" => set(&mut s.input, v),
                "output" => set(&mut s.output, v),
                "voice" => {
                    set(&mut s.voice, v);
                    s.voice.make_ascii_lowercase();
                    has_voice = true;
                }
                "semitones" => s.semitones = number(v, s.semitones, -12.0, 12.0),
                "volume" => s.volume = number(v, s.volume, 0.0, 2.0),
                "monitor" => switch(&mut s.monitor, v),
                "enabled" => switch(&mut s.enabled, v),
                "mic_gain_db" => s.mic_gain_db = number(v, s.mic_gain_db, -12.0, 24.0),
                "gate" => switch(&mut s.gate, v),
                "gate_db" => s.gate_db = number(v, s.gate_db, -80.0, -10.0),
                "exclusive_mic" => switch(&mut s.exclusive, v),
                "routed" => list(&mut s.routed, v),
                "unroute" => list(&mut s.unroute, v),
                "cable_named_tried" => switch(&mut s.cable_named_tried, v),
                "tray" => switch(&mut s.tray, v),
                "tray_told" => switch(&mut s.tray_told, v),
                "hotkeys" => switch(&mut s.hotkeys, v),
                "favorites" => list(&mut s.favorites, v),
                "presets" => presets(&mut s.presets, v),
                "updates" => switch(&mut s.updates, v),
                "update_checked" => s.update_checked = whole(v).unwrap_or(0),
                "dry_mix" => s.dry_mix = number(v, s.dry_mix, 0.0, 1.0),
                "sound_volume" => s.sound_volume = number(v, s.sound_volume, 0.0, 2.0),
                "sounds" => slots(&mut s.sound_slots, v),
                "lang" => {
                    let code = v.to_ascii_lowercase();
                    if crate::lang::find(&code).is_some() {
                        s.lang = code;
                    }
                }
                "window" => placement(&mut s.window, v),
                // Keys of old versions that nothing reads any more.
                "exclusive" | "preset" => {}
                key => keep(&mut s.unknown, key, v),
            }
        }
        // Files from before the voice catalog stored an absolute pitch per preset; as an
        // offset on top of a voice that would double it, so start those from zero.
        if !has_voice {
            s.semitones = 0.0;
        }
        s
    }

    pub fn render(&self) -> String {
        format!(
            "input={}\noutput={}\nvoice={}\nsemitones={}\nvolume={}\nmonitor={}\nenabled={}\nmic_gain_db={}\ngate={}\ngate_db={}\ndry_mix={}\nexclusive_mic={}\nrouted={}\nunroute={}\ncable_named_tried={}\ntray={}\ntray_told={}\nhotkeys={}\nfavorites={}\npresets={}\nupdates={}\nupdate_checked={}\nlang={}\nwindow={}\nsound_volume={}\nsounds={}\n{}",
            one_line(&self.input),
            one_line(&self.output),
            one_line(&self.voice),
            write_decimal(self.semitones),
            write_decimal(self.volume),
            self.monitor as u8,
            self.enabled as u8,
            write_decimal(self.mic_gain_db),
            self.gate as u8,
            write_decimal(self.gate_db),
            write_decimal(self.dry_mix),
            self.exclusive as u8,
            join(&self.routed),
            join(&self.unroute),
            self.cable_named_tried as u8,
            self.tray as u8,
            self.tray_told as u8,
            self.hotkeys as u8,
            join(&self.favorites),
            self.presets
                .iter()
                .map(|p| format!(
                    "{}:{}:{}:{}",
                    p.voice,
                    write_decimal(p.semitones),
                    write_decimal(p.dry_mix),
                    write_decimal(p.volume)
                ))
                .collect::<Vec<_>>()
                .join(";"),
            self.updates as u8,
            self.update_checked,
            self.lang,
            self.window.map_or(String::new(), |p| format!("{},{},{},{},{}", p.x, p.y, p.w, p.h, p.maximized as u8)),
            write_decimal(self.sound_volume),
            one_line(&join(&self.sound_slots)),
            self.unknown,
        )
    }

    /// The file as it is on disk, which need not be UTF-8: Notepad's "Unicode" is UTF-16 with a
    /// byte-order mark, and is read as that. A byte that is not valid UTF-8 costs its own
    /// line a character, not the whole file.
    pub fn parse_bytes(bytes: &[u8]) -> Settings {
        let wide = |pairs: &[u8], unit: fn([u8; 2]) -> u16| {
            let units: Vec<u16> = pairs.as_chunks::<2>().0.iter().map(|&p| unit(p)).collect();
            Settings::parse(&String::from_utf16_lossy(&units))
        };
        match bytes {
            [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
            [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
            _ => Settings::parse(&String::from_utf8_lossy(bytes)),
        }
    }

    /// The settings from what reading the file gave: the defaults when there is none yet.
    fn from_file(read: io::Result<Vec<u8>>) -> Settings {
        match read {
            Ok(bytes) => Settings::parse_bytes(&bytes),
            Err(e) => Settings { unread: e.kind() != io::ErrorKind::NotFound, ..Settings::default() },
        }
    }

    /// What to write to the file, if it may be replaced.
    fn to_file(&self) -> Option<String> {
        (!self.unread).then(|| self.render())
    }

    #[cfg(windows)]
    pub fn load() -> Settings {
        path().map_or_else(Settings::default, |p| Settings::from_file(retry(25, || files::contents(&p))))
    }

    #[cfg(windows)]
    pub fn save(&self) {
        if let Some(dir) = Settings::dir() {
            self.save_in(&dir);
        }
    }

    /// Write then rename, so a crash mid-write never leaves a half file behind. A write that
    /// fails part way, on a full disk for one, leaves no temp file either.
    #[cfg(windows)]
    fn save_in(&self, dir: &str) {
        let Some(text) = self.to_file() else { return };
        let _ = files::create_dirs(dir);
        let p = format!("{dir}\\settings.ini");
        let tmp = format!("{p}.tmp");
        if !files::write(&tmp, text.as_bytes()) || retry(4, || files::rename(&tmp, &p)).is_err() {
            files::remove_file(&tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_save_that_cannot_finish_leaves_no_temp_file() {
        let root = format!("{}goby-settings-save-{}", crate::files::temp_dir().unwrap(), std::process::id());
        let dir = format!("{root}\\Goby");
        crate::files::remove_dir_all(&root);
        crate::files::create_dirs(&format!("{dir}\\settings.ini")).unwrap();
        Settings::default().save_in(&dir);
        assert!(!crate::files::exists(&format!("{dir}\\settings.ini.tmp")));
        assert!(crate::files::exists(&format!("{dir}\\settings.ini")));
        crate::files::remove_dir_all(&root);
    }

    #[test]
    fn a_file_that_does_not_open_is_not_replaced_by_the_defaults() {
        let locked = || io::Error::from(io::ErrorKind::PermissionDenied);
        let s = Settings::from_file(Err(locked()));
        assert_eq!(s.to_file(), None, "favorites, saved voices and programs would be gone");
        assert_eq!(Settings { unread: false, ..s }, Settings::default());

        let first = Settings::from_file(Err(io::ErrorKind::NotFound.into()));
        assert_eq!(first.to_file(), Some(Settings::default().render()), "a first start saves");
        let read = Settings::from_file(Ok(b"voice=demon\n".to_vec()));
        assert_eq!(read.to_file(), Some(Settings { voice: "demon".into(), ..Settings::default() }.render()));
    }

    #[test]
    fn a_file_that_opens_a_moment_later_is_waited_for() {
        let tries = |opens_at: usize, kind: io::ErrorKind| {
            let mut n = 0;
            let result = retry(4, || {
                n += 1;
                if n == opens_at { Ok(n) } else { Err(kind.into()) }
            });
            (result.ok(), n)
        };
        assert_eq!(tries(1, io::ErrorKind::PermissionDenied), (Some(1), 1));
        assert_eq!(tries(3, io::ErrorKind::PermissionDenied), (Some(3), 3));
        assert_eq!(tries(9, io::ErrorKind::PermissionDenied), (None, 4));
        assert_eq!(tries(3, io::ErrorKind::NotFound), (None, 1), "no file yet is an answer");
    }

    #[test]
    fn round_trips() {
        let s = Settings {
            input: "{0.0.1.00000000}.{abc}".into(),
            output: "{0.0.0.00000000}.{def}".into(),
            voice: "demon".into(),
            semitones: -6.0,
            volume: 1.25,
            monitor: true,
            enabled: false,
            mic_gain_db: 6.0,
            gate: true,
            gate_db: -45.0,
            dry_mix: 0.25,
            exclusive: true,
            routed: vec!["cs2.exe".into(), "discord.exe".into()],
            unroute: vec!["obs64.exe".into()],
            cable_named_tried: true,
            tray: false,
            tray_told: true,
            hotkeys: false,
            favorites: vec!["demon".into(), "robot".into()],
            presets: vec![
                Preset { voice: "demon".into(), semitones: 3.0, dry_mix: 0.2, volume: 1.0 },
                Preset { voice: "robot".into(), semitones: -2.5, dry_mix: 0.0, volume: 1.25 },
            ],
            updates: false,
            sound_volume: 0.5,
            sound_slots: vec![String::new(), "beep".into()],
            update_checked: 1_794_000_000,
            lang: "ru".into(),
            window: Some(Placement { x: -1500, y: 40, w: 1000, h: 720, maximized: true }),
            unknown: "future=1\n".into(),
            unread: false,
        };
        assert_eq!(Settings::parse(&s.render()), s);
    }

    #[test]
    fn program_names_with_a_comma_or_percent_sign_come_back_whole() {
        let s = Settings {
            routed: vec!["my, app.exe".into(), "100%.exe".into(), "%2c.exe".into()],
            unroute: vec!["a,b,c.exe".into()],
            ..Settings::default()
        };
        let text = s.render();
        assert!(text.contains("\nrouted=my%2C app.exe,100%25.exe,%252c.exe\n"), "{text}");
        assert_eq!(Settings::parse(&text), s);
        assert_eq!(Settings::parse(&text.replace("%2C", "%2c")), s, "written by hand");
    }

    #[test]
    fn a_name_listed_twice_is_kept_once_where_it_came_first() {
        let s = Settings::parse("routed=cs2.exe,obs64.exe,CS2.exe,cs2.exe\nfavorites=robot,demon,Robot\n");
        assert_eq!(s.routed, ["cs2.exe", "obs64.exe"]);
        assert_eq!(s.favorites, ["robot", "demon"]);
    }

    #[test]
    fn the_window_place_is_read_back_and_anything_else_means_windows_chooses() {
        let place = |v: &str| Settings::parse(&format!("window={v}\n")).window;
        let at = |x, y, w, h, maximized| Some(Placement { x, y, w, h, maximized });
        assert_eq!(place("10,20,1000,720,0"), at(10, 20, 1000, 720, false));
        assert_eq!(place(" -2000 , -30 , 900 , 600 , 1 "), at(-2000, -30, 900, 600, true));
        assert_eq!(place("+5,6,7,8,0"), at(5, 6, 7, 8, false));
        for bad in [
            "",
            "1,2,3,4",
            "1,2,3,4,5",
            "1,2,3,4,0,0",
            "1,2,3,4,",
            "a,2,3,4,0",
            "1,2,3,x,0",
            "1.5,2,3,4,0",
            "1,2,0,4,0",
            "1,2,3,0,0",
            "1,2,-3,4,0",
            "1,2,3,-4,0",
            "1,2,3,4,yes",
            "--1,2,3,4,0",
            "1,2,99999999999,4,0",
            "2147483648,2,3,4,0",
            ",,,,",
        ] {
            assert_eq!(place(bad), None, "{bad:?}");
        }
        assert_eq!(Settings::parse("voice=demon\n").window, None);
        assert_eq!(Settings::default().window, None);
    }

    #[test]
    fn settings_of_a_newer_version_are_saved_again() {
        let s = Settings::parse("voice=demon\nreverb = 0.5, wide\nhotkey_mute=Ctrl+M\nvolume=1.5\n");
        assert_eq!((s.voice.as_str(), s.volume), ("demon", 1.5));
        let text = s.render();
        assert!(text.ends_with("\nreverb=0.5, wide\nhotkey_mute=Ctrl+M\n"), "{text}");
        assert_eq!(Settings::parse(&text).render(), text, "and not once more at every save");
        // A key that went out of use, and lines that are no setting.
        let s = Settings::parse("preset=1\nexclusive=1\n=1\n# note = 1\n\0\0=1\nnoise\nlang=xx\n");
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn only_so_much_of_what_is_not_known_is_kept() {
        let many: String = (0..10_000).map(|i| format!("key{i}=value\n")).collect();
        let s = Settings::parse(&format!("huge={}\n{many}voice=demon\n", "x".repeat(1 << 20)));
        assert_eq!(s.voice, "demon");
        assert!(s.unknown.starts_with("key0=value\nkey1=value\n") && s.unknown.ends_with("=value\n"));
        assert!((UNKNOWN_MAX - 20..=UNKNOWN_MAX).contains(&s.unknown.len()), "{}", s.unknown.len());
        assert_eq!(Settings::parse(&s.render()), s);
    }

    #[test]
    fn old_files_give_the_mic_back() {
        // Up to 0.3.0 exclusive mode was on by default, which kept every other program
        // off the microphone; a file saved then must not carry that on.
        assert!(!Settings::parse("exclusive=1\n").exclusive);
        assert!(!Settings::default().exclusive);
    }

    #[test]
    fn old_files_do_not_double_the_pitch() {
        let s = Settings::parse("preset=1\nsemitones=8\nvolume=1\n");
        assert_eq!(s.semitones, 0.0);
        assert_eq!(s.voice, "minion");
    }

    /// Whitespace around the key is allowed everywhere else, so it cannot make a file look like
    /// one from before the voice catalog and drop the pitch.
    #[test]
    fn spaces_around_the_voice_key_do_not_zero_the_pitch() {
        for text in
            ["voice = robot\nsemitones = 3\n", "semitones=3\n  voice\t=robot\n", "\u{feff}voice =robot\nsemitones=3\n"]
        {
            let s = Settings::parse(text);
            assert_eq!((s.voice.as_str(), s.semitones), ("robot", 3.0), "{text:?}");
        }
    }

    #[test]
    fn a_voice_is_found_whatever_its_case() {
        let s = Settings::parse("voice=Demon\nfavorites=Demon\npresets=Demon:1:0:1\n");
        assert_eq!(
            (s.voice.as_str(), s.favorites[0].as_str(), s.presets[0].voice.as_str()),
            ("demon", "demon", "demon")
        );
    }

    #[test]
    fn broken_presets_are_dropped_and_wild_values_clamped() {
        let s = Settings::parse("presets=demon:3:0.2:1;robot;:1:0:1;ghost:x:0:1;minion:40:-1:9;giant:1:0:NaN\n");
        assert_eq!(
            s.presets,
            vec![
                Preset { voice: "demon".into(), semitones: 3.0, dry_mix: 0.2, volume: 1.0 },
                Preset { voice: "minion".into(), semitones: 12.0, dry_mix: 0.0, volume: 2.0 },
            ]
        );
        assert!(s.presets[0].matches("demon", 3.001, 0.2, 1.0));
        assert!(!s.presets[0].matches("demon", 3.0, 0.3, 1.0));
    }

    #[test]
    fn numbers_that_are_not_finite_fall_back_to_defaults() {
        let s =
            Settings::parse("voice=demon\nsemitones=NaN\nvolume=nan\nmic_gain_db=-NaN\ndry_mix=inf\ngate_db=-inf\n");
        let d = Settings::default();
        assert_eq!(
            (s.semitones, s.volume, s.mic_gain_db, s.dry_mix, s.gate_db),
            (d.semitones, d.volume, d.mic_gain_db, d.dry_mix, d.gate_db)
        );
        assert_eq!(Settings::parse("volume=1e9\n").volume, 2.0, "finite but wild values are still clamped");
    }

    #[test]
    fn a_byte_order_mark_does_not_cost_the_first_line() {
        let s = Settings::parse("\u{feff}input={0.0.1.00000000}.{abc}\nvoice=demon\nsemitones=3\n");
        assert_eq!(s.input, "{0.0.1.00000000}.{abc}");
        assert_eq!((s.voice.as_str(), s.semitones), ("demon", 3.0));
        let s = Settings::parse("\u{feff}voice=demon\nsemitones=3\n");
        assert_eq!(s.semitones, 3.0, "a marked voice= line still says the file is a new one");
    }

    /// Notepad on an older Windows 10 saves in the system's code page unless told otherwise, and
    /// a name typed in Cyrillic then is not UTF-8. The settings next to it are still good.
    #[test]
    fn a_file_in_a_legacy_code_page_keeps_every_setting_its_text_does_not_touch() {
        let mut file = b"input=Mic\nvoice=demon\nsemitones=3\nrouted=discord.exe,".to_vec();
        file.extend_from_slice(&[0xc4, 0xe8, 0xf1, 0xea, 0xee, 0xf0, 0xe4]);
        file.extend_from_slice(b".exe\nvolume=1.5\nlang=ru\n");
        let s = Settings::parse_bytes(&file);
        assert_eq!((s.input.as_str(), s.voice.as_str(), s.semitones), ("Mic", "demon", 3.0));
        assert_eq!((s.volume, s.lang.as_str()), (1.5, "ru"));
        assert_eq!(s.routed.len(), 2);
        assert_eq!(s.routed[0], "discord.exe");
        assert_eq!(Settings::parse_bytes(b"voice=demon\n").voice, "demon");
        assert_eq!(Settings::parse_bytes(&[0xff, 0xfe, 0xfd]), Settings::default(), "nothing but junk is the defaults");
    }

    #[test]
    fn a_file_saved_as_utf16_with_a_byte_order_mark_is_read_like_any_other() {
        let text = "input=Микрофон\r\nvoice=demon\r\nsemitones=3\r\nvolume=1.5\r\n";
        let units: Vec<u16> = text.encode_utf16().collect();
        let le: Vec<u8> = [0xff, 0xfe].into_iter().chain(units.iter().flat_map(|u| u.to_le_bytes())).collect();
        let be: Vec<u8> = [0xfe, 0xff].into_iter().chain(units.iter().flat_map(|u| u.to_be_bytes())).collect();
        let want = Settings::parse(text);
        assert_eq!(want.voice, "demon");
        assert_eq!(Settings::parse_bytes(&le), want, "little-endian");
        assert_eq!(Settings::parse_bytes(&be), want, "big-endian");
        assert_eq!(Settings::parse_bytes(&[0xff, 0xfe, b'v']), Settings::default(), "half a unit is junk");
    }

    #[test]
    fn a_language_goby_does_not_have_is_auto() {
        assert_eq!(Settings::parse("lang=en\n").lang, "en");
        assert_eq!(Settings::parse("lang=RU\n").lang, "ru");
        assert_eq!(Settings::parse("lang=xx\n").lang, "auto");
        assert_eq!(Settings::parse("lang=auto\n").lang, "auto");
        assert_eq!(Settings::parse("").lang, "auto");
    }

    fn std_decimal(s: &str) -> Option<u32> {
        s.parse::<f32>().ok().filter(|x| x.is_finite()).map(f32::to_bits)
    }

    #[test]
    fn decimal_reads_what_std_reads() {
        let odd = [
            "",
            "+",
            "-",
            ".",
            "-.",
            "+.",
            "e",
            "e5",
            ".e5",
            "1e",
            "1e+",
            "1e-",
            "1e+-5",
            "1ee5",
            "1e5.0",
            "1.2.3",
            " 1",
            "1 ",
            "1_0",
            "0x10",
            "١",
            "+-1",
            "--1",
            "++1",
            "nan",
            "NaN",
            "-NaN",
            "inf",
            "-inf",
            "+infinity",
            "Infinity",
            "0",
            "-0",
            "+0",
            "00",
            "0.",
            ".0",
            "-.5",
            "5.",
            "1.e5",
            "1E5",
            "1e+5",
            "1e-5",
            "1e0",
            "0e999",
            "0e-999",
            "1e38",
            "3.4028235e38",
            "3.4028236e38",
            "3.5e38",
            "1e39",
            "1e400",
            "-1e400",
            "1e-45",
            "1e-46",
            "1e-400",
            "1e99999999999",
            "1e-99999999999",
            "0.000000000000000000000000000001e30",
            "123456789012345678901234567890",
            "1.23456789012345678901234567890",
            "0.30000001192092896",
            "16777217",
            "16777216.5",
            "33554433",
            "0.1",
            "0.2",
            "0.3",
            "1.1",
            "-12.000001",
            "9",
            "-80",
            "24",
        ];
        for s in odd {
            assert_eq!(parse_decimal(s).map(f32::to_bits), std_decimal(s), "{s:?}");
        }
    }

    #[test]
    fn decimal_reads_back_every_value_settings_can_hold() {
        // Every f32 in the widest knob range, gate_db's -80 up to mic_gain_db's 24, as
        // `render` writes them and in scientific form, read back to the same bits. A
        // stride keeps it quick while still crossing every exponent many times over.
        let mut checked = 0;
        for lo in [0.0f32, -0.0] {
            let mut x = lo;
            while x.abs() <= 80.0 {
                for s in [format!("{x}"), format!("{x:e}"), format!("{x:.3}")] {
                    assert_eq!(parse_decimal(&s).map(f32::to_bits), std_decimal(&s), "{s}");
                }
                checked += 1;
                x = f32::from_bits(x.to_bits() + 4099);
            }
        }
        assert!(checked > 500_000);
        // And short hand-typed decimals, which need not be any float's shortest form.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        for _ in 0..200_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let digits = (seed % 1_000_000_000_000) as i64 - 500_000_000_000;
            let point = (seed >> 40) as usize % 13;
            let mut s = digits.abs().to_string();
            while s.len() <= point {
                s.insert(0, '0');
            }
            s.insert(s.len() - point, '.');
            if digits < 0 {
                s.insert(0, '-');
            }
            assert_eq!(parse_decimal(&s).map(f32::to_bits), std_decimal(&s), "{s}");
        }
    }

    #[test]
    fn whole_reads_what_std_reads() {
        for s in [
            "",
            "+",
            "-",
            "-0",
            "0",
            "+0",
            "007",
            "+7",
            "++7",
            " 7",
            "7 ",
            "1.0",
            "1e3",
            "١",
            "18446744073709551615",
            "18446744073709551616",
            "99999999999999999999",
            "4294967295",
            "4294967296",
            "1794000000",
        ] {
            assert_eq!(whole(s), s.parse::<u64>().ok(), "{s:?}");
            assert_eq!(whole(s).and_then(|n| u32::try_from(n).ok()), s.parse::<u32>().ok(), "{s:?}");
        }
    }

    #[test]
    fn windows_line_endings_empty_values_and_huge_numbers() {
        let s = Settings::parse("voice=demon\r\nsemitones=3.5\r\nvolume=\r\nupdate_checked=17\r\nlang=ru\r\n");
        assert_eq!((s.voice.as_str(), s.semitones, s.volume), ("demon", 3.5, 1.0));
        assert_eq!((s.update_checked, s.lang.as_str()), (17, "ru"));
        let s = Settings::parse("voice=demon\nsemitones=\ngate_db=\nupdate_checked=\nmic_gain_db=-\ndry_mix=.\n");
        let d = Settings::default();
        assert_eq!((s.semitones, s.gate_db, s.update_checked), (d.semitones, d.gate_db, 0));
        assert_eq!((s.mic_gain_db, s.dry_mix), (d.mic_gain_db, d.dry_mix));
        let s = Settings::parse(
            "voice=demon\nsemitones=-1e30\nvolume=1e39\nmic_gain_db=99999999999999999999999\nupdate_checked=18446744073709551616\n",
        );
        assert_eq!((s.semitones, s.volume, s.mic_gain_db, s.update_checked), (-12.0, 1.0, 24.0, 0));
        assert_eq!(Settings::parse("update_checked=+18446744073709551615\n").update_checked, u64::MAX);
    }

    #[test]
    fn switches_read_the_usual_words_and_anything_else_is_the_default() {
        let all = |word: &str| {
            let keys = [
                "monitor",
                "enabled",
                "gate",
                "exclusive_mic",
                "cable_named_tried",
                "tray",
                "tray_told",
                "hotkeys",
                "updates",
            ];
            let s = Settings::parse(&keys.map(|k| format!("{k}={word}\n")).concat());
            let Settings { monitor, enabled, gate, exclusive, cable_named_tried, .. } = s;
            [monitor, enabled, gate, exclusive, cable_named_tried, s.tray, s.tray_told, s.hotkeys, s.updates]
        };
        for word in ["1", "true", "On", "YES"] {
            assert_eq!(all(word), [true; 9], "{word}");
        }
        for word in ["0", "False", "off", "no"] {
            assert_eq!(all(word), [false; 9], "{word}");
        }
        for word in ["", "2", "-1", "maybe"] {
            assert_eq!(all(word), [false, true, false, false, false, true, false, true, true], "{word:?}");
        }
    }

    #[test]
    fn junk_falls_back_to_defaults() {
        let s = Settings::parse("semitones=banana\nvolume=99\nnoise");
        assert_eq!(s.semitones, Settings::default().semitones);
        assert_eq!(s.volume, 2.0);
    }

    /// `decimal` against core's `{}` for `v` and `-v`, and `signed` against `{:+}`.
    fn same_as_display(v: f32) {
        for v in [v, -v] {
            assert_eq!(write_decimal(v), format!("{v}"), "bits {:#x}", v.to_bits());
            assert_eq!(signed(v), format!("{v:+}"), "bits {:#x}", v.to_bits());
        }
    }

    #[test]
    fn decimal_writes_what_display_wrote() {
        for v in [0.0, 1.0, 0.05, 0.1, 0.2, 0.3, 1.25, 2.5, 3.0, 12.0, 24.0, 50.0, 80.0, 125.0, 1e-3, 0.1 + 0.2] {
            same_as_display(v);
        }
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(write_decimal(v), format!("{v}"));
        }
        // What the sliders and presets can hold, and their percentages.
        for (lo, hi, step) in [(-12.0, 12.0, 1.0), (0.0, 2.0, 0.05), (0.0, 1.0, 0.05), (-80.0, -10.0, 1.0f32)] {
            for i in 0..=((hi - lo) / step).round() as i32 {
                let v = ((lo + i as f32 * step) / step).round() * step;
                same_as_display(v);
                same_as_display((v * 100.0).round());
            }
        }
        // Hand-edited files and smoothed latencies: every 4093rd f32 from 0.001 to 2^24.
        let mut bits = 0.001f32.to_bits();
        while bits < 16_777_216f32.to_bits() {
            same_as_display(f32::from_bits(bits));
            bits += 4093;
        }
        for i in 0..20_000 {
            same_as_display(i as f32 / 16.0);
            same_as_display(i as f32 * 0.01);
        }
    }

    #[test]
    fn decimal_rounds_tiny_fractions_to_twelve_places() {
        assert_eq!(write_decimal(1e-30), "0");
        assert_eq!(write_decimal(-1e-30), "-0");
        assert_eq!(write_decimal(1.2345678e-5), "0.000012345678");
        assert_eq!(write_decimal(1e-5), format!("{}", 1e-5f32));
    }

    /// Every f32 from 0.001 to 128 against `{}`; a few minutes in release.
    #[test]
    #[ignore]
    fn decimal_writes_what_display_wrote_everywhere() {
        let mut bits = 0.001f32.to_bits();
        while bits < 128f32.to_bits() {
            let v = f32::from_bits(bits);
            assert_eq!(write_decimal(v), format!("{v}"), "bits {bits:#x}");
            bits += 1;
        }
    }

    /// Every field set to a value that is not the default, as a file that was saved in full.
    fn full_sample() -> Settings {
        Settings {
            input: "{0.0.1.00000000}.{abc}".into(),
            output: "{0.0.0.00000000}.{def}".into(),
            voice: "demon".into(),
            semitones: -6.0,
            volume: 1.25,
            monitor: true,
            enabled: false,
            mic_gain_db: 6.0,
            gate: true,
            gate_db: -45.0,
            dry_mix: 0.25,
            exclusive: true,
            routed: vec!["cs2.exe".into(), "discord.exe".into()],
            unroute: vec!["obs64.exe".into()],
            cable_named_tried: true,
            tray: false,
            tray_told: true,
            hotkeys: false,
            favorites: vec!["demon".into(), "robot".into()],
            presets: vec![Preset { voice: "robot".into(), semitones: -2.5, dry_mix: 0.0, volume: 1.25 }],
            updates: false,
            sound_volume: 0.35,
            sound_slots: vec!["Boo, hiss 100%.mp3".into(), String::new(), "beep".into()],
            update_checked: 1_794_000_000,
            lang: "ru".into(),
            window: Some(Placement { x: -1500, y: 40, w: 1000, h: 720, maximized: true }),
            unknown: "future=1\n".into(),
            unread: false,
        }
    }

    #[test]
    fn hostile_files_never_panic_and_a_saved_file_reads_back_the_same() {
        // Deterministic: fixed seed, 100k rounds of 1 to 4 random edits to a saved file, each
        // read back into range; one round in ten is also saved and read again, and what that
        // second read keeps must come back unchanged after one more save.
        let sample = full_sample().render();
        let pool: Vec<char> = "=;:,\n\r\u{feff}\0e-+.9Nna{}[] \t_\u{1F3B5}é".chars().collect();
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut text: Vec<char> = sample.chars().collect();
        for round in 0..100_000 {
            // Most rounds start from the sample again; the rest keep the damage of the last.
            if round % 8 == 0 {
                text = sample.chars().collect();
            }
            for _ in 0..1 + next() % 4 {
                let at = next() as usize % text.len();
                match next() % 3 {
                    0 => text[at] = pool[next() as usize % pool.len()],
                    1 => text.insert(at, pool[next() as usize % pool.len()]),
                    _ => {
                        text.remove(at);
                    }
                }
            }
            let file: String = text.iter().collect();
            let read = Settings::parse(&file);
            if round % 10 == 0 {
                let once = Settings::parse(&read.render());
                assert_eq!(Settings::parse(&once.render()), once, "{file:?}");
            }
            assert!((-12.0..=12.0).contains(&read.semitones) && (0.0..=2.0).contains(&read.volume), "{file:?}");
            assert!((-12.0..=24.0).contains(&read.mic_gain_db) && (0.0..=1.0).contains(&read.dry_mix), "{file:?}");
            assert!((-80.0..=-10.0).contains(&read.gate_db), "{file:?}");
            assert!(read.window.is_none_or(|w| w.w > 0 && w.h > 0), "{file:?}");
        }
    }

    #[test]
    fn a_megabyte_line_costs_its_own_key_and_nothing_after_it() {
        let digits = "9".repeat(1 << 20);
        let s = Settings::parse(&format!("volume={digits}\nvoice=demon\nsemitones=3\n"));
        assert_eq!(s.volume, Settings::default().volume, "an absurd number is a default, not a clamp");
        assert_eq!((s.voice.as_str(), s.semitones), ("demon", 3.0));
        let s = Settings::parse(&format!("presets={}\nlang=ru\n", "ghost:1:0:1;".repeat(90_000)));
        assert_eq!(s.presets.len(), 90_000);
        assert_eq!(s.lang, "ru");
    }

    #[test]
    fn nul_bytes_and_repeated_keys_keep_one_value_per_key() {
        // A NUL is not a digit, so a number with one falls back; a name keeps it as it is.
        let s = Settings::parse("volume=1\u{0}5\nvoice=demon\0x\ngate_db=-4\0\n");
        assert_eq!(s.volume, Settings::default().volume);
        assert_eq!(s.voice, "demon\0x");
        assert_eq!(s.gate_db, Settings::default().gate_db);
        // Repeated keys: the last line wins, as in any ini reader that keeps going.
        let s = Settings::parse("volume=0.5\nvolume=1.5\nvoice=robot\nvoice=\nupdates=0\nupdates=1\n");
        assert_eq!((s.volume, s.voice.as_str(), s.updates), (1.5, "", true));
    }

    #[test]
    fn saved_voices_keep_their_odd_names_and_all_of_them() {
        // Names with `=` and `[` and emoji, a 300-character one, and the count of a long list.
        let mut presets = vec![
            Preset { voice: "a=b".into(), semitones: 1.0, dry_mix: 0.0, volume: 1.0 },
            Preset { voice: "[odd]".into(), semitones: 0.0, dry_mix: 0.5, volume: 1.0 },
            Preset { voice: "\u{1F3B5}\u{e9}".into(), semitones: 0.0, dry_mix: 0.0, volume: 0.5 },
            Preset { voice: "x".repeat(300), semitones: 0.0, dry_mix: 0.0, volume: 1.0 },
        ];
        presets.extend((0..5_000).map(|i| Preset {
            voice: format!("voice{i}"),
            semitones: (i % 25) as f32 - 12.0,
            dry_mix: 0.0,
            volume: 1.0,
        }));
        let s = Settings { presets, favorites: vec!["demon".into(), "a=b".into()], ..Settings::default() };
        let back = Settings::parse(&s.render());
        assert_eq!(back.presets, s.presets);
        assert_eq!(back.favorites, ["demon", "a=b"]);
        assert_eq!(back.voice, s.voice);
    }

    #[test]
    fn a_voice_name_with_a_line_break_must_not_eat_the_next_setting() {
        // Parsing never produces a line break in a name, but a name set by hand could carry one,
        // and written as it is it would start a line of its own.
        // `input` is written before `voice`, so a line it starts would be read after the real one.
        let s = Settings { voice: "demon\ninput=evil".into(), ..Settings::default() };
        let back = Settings::parse(&s.render());
        assert_eq!(back.input, "");
        assert_eq!(back.voice, "demon input=evil");
    }
}
