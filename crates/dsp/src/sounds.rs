//! The soundboard's built-in sounds. All of them are synthesised, so the program ships no
//! audio files: each is a score of short notes, and a note is one of a handful of timbres.
//! Rendering allocates and takes a few milliseconds, so not in the audio callback.

use std::f32::consts::{PI, TAU};

use crate::fx::{Noise, clamp};

const KEYS: [&str; 12] = [
    "airhorn",
    "badumtss",
    "sadtrombone",
    "buzzer",
    "ding",
    "crickets",
    "drumroll",
    "boing",
    "laser",
    "quack",
    "whistle",
    "applause",
];

pub const COUNT: usize = KEYS.len();

/// What evens out the loudness of the sounds: each one's peak in percent, and how hard its
/// peaks are squeezed first, in halves. Set by measurement; a test holds them within 3 dB.
const LEVELS: [(u8, u8); COUNT] =
    [(31, 0), (80, 6), (80, 0), (37, 0), (80, 0), (45, 0), (80, 10), (80, 0), (54, 0), (80, 3), (33, 0), (62, 6)];

/// A short id of the sound, empty when there is no such sound.
pub fn key(index: usize) -> &'static str {
    KEYS.get(index).copied().unwrap_or("")
}

#[derive(Clone, Copy)]
enum Wave {
    /// Detuned saws scooping up into the note, pushed into clipping.
    Horn,
    /// Saws through a low-pass that opens and shuts: the muted trombone's "wah".
    Brass,
    /// A held "wah" that keeps wobbling, with vibrato.
    Wail,
    Buzz,
    /// A struck bar: partials that are not harmonics, the high ones dying first.
    Bell,
    /// One pulse of a cricket's wing.
    Chirp,
    Snare,
    /// A drum skin, also the kick: a sine that drops in pitch.
    Drum,
    Cymbal,
    Spring,
    Zap,
    /// A nasal buzz through two formants that open.
    Duck,
    /// A slide whistle: a breathy sine.
    Slide,
    Clap,
}

/// `at` and `len` in milliseconds, the pitch glides `from` to `to` in Hz, `gain` in percent.
#[derive(Clone, Copy)]
struct Note {
    wave: Wave,
    at: u16,
    len: u16,
    from: u16,
    to: u16,
    gain: u8,
}

const fn n(wave: Wave, at: u16, len: u16, from: u16, to: u16, gain: u8) -> Note {
    Note { wave, at, len, from, to, gain }
}

const AIRHORN: &[Note] = &[
    n(Wave::Horn, 0, 130, 466, 466, 100),
    n(Wave::Horn, 180, 130, 466, 466, 100),
    n(Wave::Horn, 360, 130, 466, 466, 100),
    n(Wave::Horn, 540, 900, 466, 460, 100),
];

const BADUMTSS: &[Note] = &[
    n(Wave::Snare, 0, 160, 220, 180, 80),
    n(Wave::Drum, 0, 180, 210, 150, 70),
    n(Wave::Drum, 190, 260, 140, 90, 100),
    n(Wave::Drum, 520, 300, 120, 45, 100),
    n(Wave::Snare, 520, 140, 220, 180, 60),
    n(Wave::Cymbal, 520, 1400, 3400, 3400, 100),
];

// D, C sharp, C and a long sagging B.
const SADTROMBONE: &[Note] = &[
    n(Wave::Brass, 0, 380, 294, 294, 90),
    n(Wave::Brass, 420, 380, 277, 277, 90),
    n(Wave::Brass, 840, 380, 262, 262, 90),
    n(Wave::Wail, 1260, 1400, 247, 233, 100),
];

const BUZZER: &[Note] = &[n(Wave::Buzz, 0, 220, 110, 110, 100), n(Wave::Buzz, 300, 600, 110, 110, 100)];

const DING: &[Note] = &[n(Wave::Bell, 0, 1500, 1319, 1319, 100)];

const BOING: &[Note] = &[n(Wave::Spring, 0, 1100, 130, 520, 100)];

const LASER: &[Note] = &[
    n(Wave::Zap, 0, 220, 2600, 180, 100),
    n(Wave::Zap, 260, 220, 2600, 180, 90),
    n(Wave::Zap, 520, 380, 2900, 140, 100),
];

const QUACK: &[Note] = &[n(Wave::Duck, 0, 220, 430, 300, 100), n(Wave::Duck, 300, 300, 410, 270, 100)];

const WHISTLE: &[Note] = &[n(Wave::Slide, 0, 1500, 1900, 450, 100)];

const DRUMROLL_END: &[Note] = &[
    n(Wave::Drum, 1840, 320, 120, 45, 110),
    n(Wave::Snare, 1840, 220, 220, 180, 130),
    n(Wave::Cymbal, 1840, 1100, 3400, 3400, 150),
];

#[inline(never)]
fn add(notes: &mut Vec<Note>, note: Note) {
    notes.push(note);
}

fn score(index: usize) -> Vec<Note> {
    let mut noise = Noise::default();
    let mut unit = move || noise.next() * 0.5 + 0.5;
    let mut notes = Vec::new();
    let fixed = match index {
        0 => AIRHORN,
        1 => BADUMTSS,
        2 => SADTROMBONE,
        3 => BUZZER,
        4 => DING,
        // Crickets: five chirps of four pulses each.
        5 => {
            for chirp in 0..5 {
                for pulse in 0..4 {
                    let gain = if pulse == 0 { 60 } else { 100 };
                    add(&mut notes, n(Wave::Chirp, chirp * 480 + pulse * 32, 20, 4300, 4300, gain));
                }
            }
            return notes;
        }
        // A roll of 30 strokes a second growing louder, then the hit.
        6 => {
            for stroke in 0..54 {
                let gain = 14 + (stroke * 3 / 2) as u8 + (unit() * 8.0) as u8;
                add(&mut notes, n(Wave::Snare, stroke * 33 + (unit() * 5.0) as u16, 70, 200, 180, gain));
            }
            for hit in DRUMROLL_END {
                add(&mut notes, *hit);
            }
            return notes;
        }
        7 => BOING,
        8 => LASER,
        9 => QUACK,
        10 => WHISTLE,
        // Applause: many hands, each at its own pitch, swelling and thinning out.
        11 => {
            for _ in 0..520 {
                let at = unit() * 2700.0;
                let swell = clamp(at / 350.0, 0.15, 1.0).min((2750.0 - at) / 1100.0);
                let gain = (swell * (25.0 + 75.0 * unit())) as u8;
                let pitch = 800.0 + 1800.0 * unit();
                let len = 14 + (unit() * 22.0) as u16;
                add(&mut notes, n(Wave::Clap, at as u16, len, pitch as u16, pitch as u16, gain));
            }
            return notes;
        }
        _ => return notes,
    };
    notes.extend_from_slice(fixed);
    notes
}

/// White noise drawn 48 000 times a second whatever the device's rate, so that the drums
/// and the claps keep their colour and length at every rate.
struct Hiss {
    noise: Noise,
    phase: f32,
    value: f32,
}

impl Hiss {
    #[inline(never)]
    fn next(&mut self, step: f32) -> f32 {
        self.phase += step;
        while self.phase >= 1.0 {
            self.value = self.noise.next();
            self.phase -= 1.0;
        }
        self.value
    }
}

/// State variable filter (trapezoidal), which stays stable while its cutoff sweeps.
#[derive(Default)]
struct Svf(f32, f32);

impl Svf {
    /// The low, band and high outputs; `k` is 1/Q.
    #[inline(never)]
    fn run(&mut self, x: f32, hz: f32, k: f32, rate: f32) -> (f32, f32, f32) {
        let (sin, cos) = (PI * (hz / rate).min(0.45)).sin_cos();
        let g = sin / cos;
        let band = (self.0 + g * (x - self.1)) / (1.0 + g * (g + k));
        let low = self.1 + g * band;
        self.0 = 2.0 * band - self.0;
        self.1 = 2.0 * low - self.1;
        (low, band, x - k * band - low)
    }
}

/// An oscillator's phase in 0..1.
#[derive(Clone, Copy, Default)]
struct Osc(f32);

impl Osc {
    fn step(&mut self, hz: f32, rate: f32) -> (f32, f32) {
        let dt = (hz / rate).min(0.45);
        self.0 = (self.0 + dt).fract();
        (self.0, dt)
    }

    #[inline(never)]
    fn sine(&mut self, hz: f32, rate: f32) -> f32 {
        (self.step(hz, rate).0 * TAU).sin()
    }

    /// Sawtooth with its step rounded off (polyBLEP), to keep aliases down.
    #[inline(never)]
    fn saw(&mut self, hz: f32, rate: f32) -> f32 {
        let (t, dt) = self.step(hz, rate);
        let blep = if t < dt {
            let x = t / dt;
            x + x - x * x - 1.0
        } else if t > 1.0 - dt {
            let x = (t - 1.0) / dt;
            x * x + x + x + 1.0
        } else {
            0.0
        };
        2.0 * t - 1.0 - blep
    }
}

/// The sum of one saw each at `hz` times each of `ratios`.
#[inline(never)]
fn saws(osc: &mut [Osc; 4], ratios: &[f32], hz: f32, rate: f32) -> f32 {
    osc.iter_mut().zip(ratios).map(|(o, ratio)| o.saw(hz * ratio, rate)).sum()
}

fn drive(x: f32) -> f32 {
    x / (1.0 + x.abs())
}

/// Adds one note to `out`, which holds the whole of it.
fn play(note: Note, rate: f32, hiss: &mut Hiss, out: &mut [f32]) {
    let secs = f32::from(note.len) * 0.001;
    // Attack and release in milliseconds, and how many e-folds the note decays by.
    let (attack, release, decay) = match note.wave {
        Wave::Horn => (6.0, 25.0, 0.0),
        Wave::Brass => (35.0, 60.0, 0.3),
        Wave::Wail => (35.0, 350.0, 0.5),
        Wave::Buzz => (4.0, 15.0, 0.0),
        Wave::Bell => (1.0, 100.0, 4.5),
        Wave::Chirp => (7.0, 7.0, 0.0),
        Wave::Snare => (2.0, 10.0, 4.0),
        Wave::Drum => (2.0, 20.0, 4.0),
        Wave::Cymbal => (2.0, 100.0, 4.5),
        Wave::Spring => (3.0, 100.0, 3.0),
        Wave::Zap => (2.0, 20.0, 2.0),
        Wave::Duck => (12.0, 60.0, 1.0),
        Wave::Slide => (30.0, 120.0, 0.0),
        Wave::Clap => (0.5, 4.0, 5.0),
    };
    let (from, to) = (f32::from(note.from), f32::from(note.to));
    let gain = f32::from(note.gain) * 0.01;
    let step = 48_000.0 / rate;
    let mut osc = [Osc::default(); 4];
    let (mut a, mut b) = (Svf::default(), Svf::default());
    let len = (secs * rate) as usize;
    for (i, y) in out.iter_mut().take(len).enumerate() {
        let t = i as f32 / rate;
        let p = t / secs;
        let mut hz = from * (to / from).powf(p);
        let x = match note.wave {
            Wave::Horn => {
                // The reeds catch a little flat.
                hz *= 1.0 - 0.07 * (-t * 45.0).exp();
                let sum = saws(&mut osc, &[1.0, 1.011, 0.991, 1.498], hz, rate);
                let (_, band, _) = a.run(sum, 1900.0, 1.0, rate);
                drive(sum * 1.5 + band * 2.0)
            }
            Wave::Brass | Wave::Wail => {
                let mut open = (PI * (p * 1.4).min(1.0)).sin();
                if matches!(note.wave, Wave::Wail) {
                    let swing = (TAU * 4.5 * t).sin();
                    hz *= 1.0 + 0.025 * swing * (p * 3.0).min(1.0);
                    open = 0.5 - 0.4 * (TAU * 4.5 * t).cos();
                }
                let sum = saws(&mut osc, &[1.0, 1.004], hz, rate);
                a.run(sum, 320.0 + 1300.0 * open, 0.35, rate).0
            }
            Wave::Buzz => {
                let sum = saws(&mut osc, &[1.0, 1.03, 2.01], hz, rate);
                a.run(drive(sum * 4.0), 2500.0, 1.4, rate).0
            }
            Wave::Bell => {
                let mut sum = 0.0;
                for (k, (o, (ratio, level))) in
                    osc.iter_mut().zip([(1.0, 1.0), (2.0, 0.25), (2.76, 0.4), (5.4, 0.2)]).enumerate()
                {
                    // A partial the rate cannot hold is left out rather than aliased.
                    if hz * ratio < rate * 0.45 {
                        sum += o.sine(hz * ratio, rate) * level * (-p * 3.0 * k as f32).exp();
                    }
                }
                sum
            }
            Wave::Chirp => osc[0].sine(hz, rate),
            Wave::Snare => {
                let high = a.run(hiss.next(step), 1200.0, 1.4, rate).2;
                let wires = b.run(high, 6500.0, 1.4, rate).0;
                wires * 0.8 + osc[0].sine(hz, rate) * 0.7 * (-p * 3.0).exp()
            }
            Wave::Drum => {
                let click = hiss.next(step) * (-t * 400.0).exp();
                osc[0].sine(hz, rate) * 1.2 + click * 0.4
            }
            Wave::Cymbal => {
                let metal = saws(&mut osc, &[0.63, 0.81, 1.17, 1.43], hz, rate);
                let high = a.run(hiss.next(step) + metal * 0.3, hz, 1.2, rate).2;
                b.run(high, hz * 2.4, 1.4, rate).0 * 0.6
            }
            Wave::Spring => {
                // The coil wobbles fast at first and settles as the pitch climbs.
                hz *= 1.0 + 0.3 * (-p * 2.5).exp() * (TAU * 15.0 * t).sin();
                let (phase, _) = osc[0].step(hz, rate);
                let w = phase * TAU;
                w.sin() + 0.5 * (2.0 * w).sin() + 0.25 * (3.0 * w).sin()
            }
            Wave::Zap => drive(osc[0].sine(hz, rate) * 5.0) + 0.3 * osc[1].saw(hz * 1.5, rate),
            Wave::Duck => {
                let open = (PI * p.sqrt()).sin();
                // The rasp in a quack: the buzz is roughened 70 times a second.
                let rasp = 0.7 + 0.3 * osc[1].sine(70.0, rate);
                let buzz = osc[0].saw(hz, rate) * rasp;
                let low = a.run(buzz, 600.0 + 700.0 * open, 0.2, rate).1;
                let high = b.run(buzz, 1700.0 + 900.0 * open, 0.15, rate).1;
                low * 0.4 + high * 0.35
            }
            Wave::Slide => {
                hz *= 1.0 + 0.012 * (TAU * 6.0 * t).sin();
                let breath = a.run(hiss.next(step), hz, 0.08, rate).1;
                osc[0].sine(hz, rate) + 0.08 * osc[1].sine(hz * 2.0, rate) + 0.03 * breath
            }
            Wave::Clap => a.run(hiss.next(step), hz, 0.7, rate).1,
        };
        let env = (t * 1000.0 / attack).min(1.0) * ((secs - t) * 1000.0 / release).min(1.0);
        *y += x * env.max(0.0) * (-decay * p).exp() * gain;
    }
}

/// The sound at `index` as mono samples at `rate` Hz, peaking at 0.8 or below so that all are
/// about as loud, and silent at both ends.
/// Empty when there is no such sound. The same call always gives the same samples.
pub fn render(index: usize, rate: u32) -> Vec<f32> {
    let notes = score(index);
    let sr = rate as f32;
    let samples = |ms: u16| (f32::from(ms) * 0.001 * sr) as usize;
    let end = notes.iter().map(|note| samples(note.at) + samples(note.len)).max();
    let Some(end) = end else { return Vec::new() };
    let mut out = vec![0.0; end + samples(10)];
    let mut hiss = Hiss { noise: Noise::default(), phase: 1.0, value: 0.0 };
    for note in notes {
        if let Some(rest) = out.get_mut(samples(note.at)..) {
            play(note, sr, &mut hiss, rest);
        }
    }
    let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    if peak > 0.0 {
        // Drums and claps are all peaks: squeezed, so they are not lost next to the horn.
        let (percent, halves) = LEVELS.get(index).copied().unwrap_or_default();
        let (top, squeeze) = (f32::from(percent) * 0.01, f32::from(halves) * 0.5);
        for x in &mut out {
            let v = *x / peak;
            *x = top * v * (1.0 + squeeze) / (1.0 + squeeze * v.abs());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::{Biquad, Shape};

    const ID: [&str; COUNT] = KEYS;
    const RATES: [u32; 7] = [8000, 11_025, 22_050, 44_100, 48_000, 96_000, 192_000];

    fn at(name: &str, rate: u32) -> Vec<f32> {
        render(ID.iter().position(|k| *k == name).unwrap(), rate)
    }

    fn sound(name: &str) -> Vec<f32> {
        at(name, 48_000)
    }

    /// The stretch from `from` to `to` seconds.
    fn cut(x: &[f32], rate: u32, from: f32, to: f32) -> &[f32] {
        &x[(from * rate as f32) as usize..((to * rate as f32) as usize).min(x.len())]
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    /// The strongest frequency between `lo` and `hi` Hz, in steps of 2 Hz (Goertzel).
    fn dominant(x: &[f32], rate: u32, lo: u32, hi: u32) -> f32 {
        let power = |hz: u32| {
            let c = 2.0 * (std::f64::consts::TAU * f64::from(hz) / f64::from(rate)).cos();
            let (mut a, mut b) = (0.0f64, 0.0f64);
            for (i, v) in x.iter().enumerate() {
                let window = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
                (a, b) = (f64::from(*v) * window + c * a - b, a);
            }
            a * a + b * b - c * a * b
        };
        (lo..=hi).step_by(2).map(|hz| (power(hz), hz)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1 as f32
    }

    /// Times in seconds at which the level, in 5 ms blocks, climbs over `high` of the
    /// loudest block after having been under `low` of it.
    fn onsets(x: &[f32], rate: u32, low: f32, high: f32) -> Vec<f32> {
        let blocks: Vec<f32> = x.chunks(rate as usize / 200).map(rms).collect();
        let max = blocks.iter().fold(0.0f32, |m, v| m.max(*v));
        let (mut on, mut found) = (false, Vec::new());
        for (i, level) in blocks.iter().enumerate() {
            if !on && *level > high * max {
                found.push(i as f32 * 0.005);
                on = true;
            } else if on && *level < low * max {
                on = false;
            }
        }
        found
    }

    /// Share of the energy above `hz`.
    fn above(x: &[f32], rate: u32, hz: f32) -> f32 {
        let mut f = Svf::default();
        let high: Vec<f32> = x.iter().map(|v| f.run(*v, hz, 1.4, rate as f32).2).collect();
        (rms(&high) / rms(x)).powi(2)
    }

    #[test]
    fn every_sound_has_a_short_id_and_nothing_else_does() {
        assert_eq!(COUNT, 12);
        for (i, name) in ID.iter().enumerate() {
            assert_eq!(key(i), *name);
            assert!(!name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase()));
            assert!(!ID[..i].contains(name));
        }
        assert_eq!(key(COUNT), "");
        assert!(render(COUNT, 48_000).is_empty());
    }

    #[test]
    fn every_sound_is_clean_and_as_long_at_every_rate() {
        for (i, name) in ID.iter().enumerate() {
            let seconds = render(i, 48_000).len() as f32 / 48_000.0;
            assert!((0.5..=3.0).contains(&seconds), "{name} lasts {seconds}");
            for rate in RATES {
                let x = render(i, rate);
                assert!((x.len() as f32 / rate as f32 - seconds).abs() < 0.002, "{name} at {rate}");
                assert!(x.iter().all(|v| v.is_finite()), "{name} at {rate}");
                let peak = peak(&x);
                assert!((0.25..=0.8001).contains(&peak), "{name} at {rate} peaks at {peak}");
                assert_eq!((x[0], x[x.len() - 1]), (0.0, 0.0), "{name} at {rate}");
                // No step out of silence, and the end has died down.
                assert!(cut(&x, rate, 0.0, 0.0005).iter().all(|v| v.abs() < 0.4), "{name} at {rate} clicks");
                let tail = &x[x.len() - rate as usize / 200..];
                assert!(tail.iter().all(|v| v.abs() < 0.01), "{name} at {rate} is cut off");
            }
        }
    }

    /// How loud the sounding part is, in dB: mean square over the 50 ms stretches within
    /// 20 dB of the loudest, weighted roughly as the ear hears (ITU-R BS.1770's K).
    fn loudness(x: &[f32], rate: u32) -> f32 {
        let mut shelf = Biquad::high_shelf(rate as f32, 1500.0, 4.0);
        let mut low = Biquad::new(Shape::High, rate as f32, 38.0, 0.5);
        let heard: Vec<f32> = x.iter().map(|v| low.process(shelf.process(*v))).collect();
        let power: Vec<f32> = heard.chunks(rate as usize / 20).map(|c| rms(c).powi(2)).collect();
        let max = power.iter().fold(0.0f32, |m, v| m.max(*v));
        let (sum, n) = power.iter().filter(|v| **v > max / 100.0).fold((0.0, 0), |(s, n), v| (s + v, n + 1));
        10.0 * (sum / n as f32).log10()
    }

    #[test]
    fn no_sound_is_much_louder_than_another() {
        for rate in [44_100, 48_000, 96_000] {
            let levels: Vec<f32> = (0..COUNT).map(|i| loudness(&render(i, rate), rate)).collect();
            let (low, high) = levels.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            assert!(high - low < 3.0, "{rate}: {levels:?}");
        }
    }

    #[test]
    fn a_sound_comes_out_the_same_every_time() {
        for i in 0..COUNT {
            let bits = |x: Vec<f32>| x.into_iter().map(f32::to_bits).collect::<Vec<_>>();
            assert_eq!(bits(render(i, 44_100)), bits(render(i, 44_100)), "{}", key(i));
        }
    }

    #[test]
    fn the_pitch_is_the_same_at_every_rate() {
        for (name, from, to, lo, hi) in [
            ("airhorn", 0.6, 1.2, 300, 700),
            ("sadtrombone", 0.05, 0.35, 200, 400),
            ("buzzer", 0.35, 0.85, 60, 180),
            ("ding", 0.0, 0.5, 600, 3000),
            ("crickets", 0.0, 0.12, 2000, 5400),
            ("whistle", 0.6, 0.7, 300, 2000),
        ] {
            let reference = dominant(cut(&sound(name), 48_000, from, to), 48_000, lo, hi);
            // The crickets sit above what 8 kHz can carry.
            for rate in RATES.into_iter().filter(|r| *r > 8000) {
                let hz = dominant(cut(&at(name, rate), rate, from, to), rate, lo, hi);
                assert!((hz / reference - 1.0).abs() < 0.02, "{name} at {rate}: {hz} for {reference}");
            }
        }
    }

    #[test]
    fn the_airhorn_blasts_three_short_and_one_long() {
        let x = sound("airhorn");
        assert_eq!(onsets(&x, 48_000, 0.2, 0.5).len(), 4);
        assert!(rms(cut(&x, 48_000, 0.6, 1.4)) > 0.45 * peak(&x));
        let hz = dominant(cut(&x, 48_000, 0.6, 1.3), 48_000, 300, 600);
        assert!((440.0..490.0).contains(&hz), "{hz}");
    }

    #[test]
    fn the_rimshot_is_ba_dum_and_a_crash() {
        let x = sound("badumtss");
        let hits = onsets(&x, 48_000, 0.25, 0.5);
        assert_eq!(hits.len(), 3, "{hits:?}");
        assert!((hits[1] - 0.19).abs() < 0.03 && (hits[2] - 0.52).abs() < 0.03, "{hits:?}");
        // The cymbal rings on, bright, after the drums have stopped.
        let tail = cut(&x, 48_000, 0.9, 1.4);
        assert!(rms(tail) > 0.02 && above(tail, 48_000, 2500.0) > 0.7);
    }

    #[test]
    fn the_trombone_falls_note_by_note() {
        let x = sound("sadtrombone");
        let notes = [(0.05, 0.35), (0.47, 0.77), (0.89, 1.19), (1.4, 2.4)]
            .map(|(from, to)| dominant(cut(&x, 48_000, from, to), 48_000, 200, 400));
        assert!(notes.windows(2).all(|w| w[1] < w[0] * 0.97), "{notes:?}");
        // The last one is held and wobbles: louder and quieter four or five times a second.
        let wahs = onsets(cut(&x, 48_000, 1.3, 2.3), 48_000, 0.5, 0.7).len();
        assert!((3..=6).contains(&wahs), "wahs {wahs}");
    }

    #[test]
    fn the_buzzer_buzzes_low_twice() {
        let x = sound("buzzer");
        assert_eq!(onsets(&x, 48_000, 0.2, 0.5).len(), 2);
        let long = cut(&x, 48_000, 0.35, 0.85);
        let hz = dominant(long, 48_000, 60, 180);
        assert!((100.0..125.0).contains(&hz), "{hz}");
        assert!(rms(long) > 0.5 * peak(&x) && above(long, 48_000, 600.0) > 0.03);
    }

    #[test]
    fn the_ding_is_one_bell_dying_away() {
        let x = sound("ding");
        assert_eq!(onsets(&x, 48_000, 0.05, 0.5).len(), 1);
        assert!((dominant(cut(&x, 48_000, 0.0, 0.5), 48_000, 600, 4000) - 1319.0).abs() < 6.0);
        assert!(rms(cut(&x, 48_000, 1.0, 1.1)) < 0.15 * rms(cut(&x, 48_000, 0.0, 0.1)));
    }

    #[test]
    fn the_crickets_chirp_twice_a_second() {
        let x = sound("crickets");
        let pulses = onsets(&x, 48_000, 0.2, 0.5);
        assert_eq!(pulses.len(), 20, "{pulses:?}");
        let chirps: Vec<f32> = pulses.iter().copied().step_by(4).collect();
        assert!(chirps.windows(2).all(|w| (w[1] - w[0] - 0.48).abs() < 0.011), "{chirps:?}");
        let hz = dominant(cut(&x, 48_000, 0.0, 0.12), 48_000, 2000, 8000);
        assert!((4000.0..5000.0).contains(&hz), "{hz}");
    }

    #[test]
    fn the_drumroll_swells_into_a_hit() {
        let x = sound("drumroll");
        let level = |from: f32, to: f32| rms(cut(&x, 48_000, from, to));
        assert!(level(1.4, 1.8) > 1.6 * level(0.0, 0.4));
        assert!(level(1.84, 1.9) > 1.5 * level(1.4, 1.8));
        // A roll, not separate knocks: no 50 ms of it is near silent.
        assert!(cut(&x, 48_000, 0.05, 1.8).chunks(2400).all(|c| rms(c) > 0.2 * level(0.0, 0.4)));
        assert!(level(2.5, 2.7) < 0.3 * level(1.84, 1.9));
    }

    #[test]
    fn the_boing_climbs() {
        let x = sound("boing");
        let pitch = |from: f32, to: f32| dominant(cut(&x, 48_000, from, to), 48_000, 60, 700);
        let (start, middle, end) = (pitch(0.0, 0.15), pitch(0.4, 0.55), pitch(0.75, 0.9));
        assert!(start * 1.4 < middle && middle * 1.3 < end, "{start} {middle} {end}");
    }

    #[test]
    fn the_laser_shoots_three_times_downwards() {
        let x = sound("laser");
        assert_eq!(onsets(&x, 48_000, 0.2, 0.5).len(), 3);
        for from in [0.0, 0.26, 0.52] {
            let head = dominant(cut(&x, 48_000, from, from + 0.03), 48_000, 100, 4000);
            let tail = dominant(cut(&x, 48_000, from + 0.17, from + 0.21), 48_000, 100, 4000);
            assert!(head > 2.5 * tail, "{head} {tail}");
        }
    }

    #[test]
    fn the_duck_quacks_twice_through_its_nose() {
        let x = sound("quack");
        assert_eq!(onsets(&x, 48_000, 0.2, 0.5).len(), 2);
        // Most of it sits in the formants, well over the 300 to 430 Hz of the buzz itself.
        assert!(above(&x, 48_000, 700.0) > 0.7 && above(&x, 48_000, 4000.0) < 0.15);
    }

    #[test]
    fn the_whistle_slides_down() {
        let x = sound("whistle");
        let notes =
            [0.05, 0.35, 0.65, 0.95, 1.25].map(|from| dominant(cut(&x, 48_000, from, from + 0.1), 48_000, 300, 2500));
        assert!(notes.windows(2).all(|w| w[1] < w[0] * 0.9), "{notes:?}");
        assert!(notes[0] > 1500.0 && notes[4] < 650.0, "{notes:?}");
    }

    #[test]
    fn the_applause_is_a_crowd_of_claps_that_swells_and_thins() {
        let x = sound("applause");
        let level = |from: f32, to: f32| rms(cut(&x, 48_000, from, to));
        assert!(level(0.8, 1.3) > 1.5 * level(0.0, 0.2) && level(0.8, 1.3) > 2.0 * level(2.4, 2.7));
        assert!(cut(&x, 48_000, 0.4, 1.8).chunks(2400).all(|c| rms(c) > 0.35 * level(0.8, 1.3)));
        // Claps, not a hiss: the level jumps about from one 5 ms to the next.
        let blocks: Vec<f32> = cut(&x, 48_000, 0.5, 1.5).chunks(240).map(rms).collect();
        let mean = blocks.iter().sum::<f32>() / blocks.len() as f32;
        let jumps = blocks.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / (blocks.len() - 1) as f32;
        assert!(jumps > 0.15 * mean, "{jumps} {mean}");
        assert!(above(&x, 48_000, 700.0) > 0.85);
    }

    /// `GOBY_RENDER_OUT=out cargo test -p goby-dsp --release render_sounds -- --ignored`
    #[test]
    #[ignore = "tool"]
    fn render_sounds() {
        let Ok(to) = std::env::var("GOBY_RENDER_OUT") else {
            panic!("set GOBY_RENDER_OUT to a folder");
        };
        std::fs::create_dir_all(&to).unwrap();
        for index in 0..COUNT {
            let out = render(index, 48_000);
            let bytes = out.len() as u32 * 2;
            let mut file = b"RIFF".to_vec();
            file.extend((36 + bytes).to_le_bytes());
            file.extend(b"WAVEfmt ");
            // 16 bytes of format: PCM, one channel, 48 kHz, 16 bits.
            for word in [16u32, 0x0001_0001, 48_000, 96_000, 0x0010_0002] {
                file.extend(word.to_le_bytes());
            }
            file.extend(b"data");
            file.extend(bytes.to_le_bytes());
            for s in out {
                file.extend(((s * 32767.0) as i16).to_le_bytes());
            }
            std::fs::write(std::path::Path::new(&to).join(format!("{}.wav", key(index))), file).unwrap();
        }
    }
}
