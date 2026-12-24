//! The voices at the rates the devices hand out: the pitch a recipe asks for and the corner
//! of its filters are in hertz, so they must come out the same at 44.1, 48 and 96 kHz. How
//! long a sound takes to come and go is in milliseconds, and holds down to 8 kHz.

use goby_dsp::dsp::{Recipe, Voice};
use goby_dsp::fx::{Biquad, Noise, Shape};
use goby_dsp::mic::Mic;

#[path = "support/voices.rs"]
mod voices;
use voices::CASES;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];
const TIMED_RATES: [u32; 4] = [8_000, 44_100, 48_000, 96_000];

fn sine(rate: u32, hz: f32, amplitude: f32, seconds: f32) -> Vec<f32> {
    (0..(seconds * rate as f32) as usize)
        .map(|i| amplitude * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin())
        .collect()
}

fn run(recipe: &Recipe, rate: u32, input: &[f32], block: usize) -> Vec<f32> {
    let mut voice = Voice::new(rate);
    voice.set(recipe, 0.0, 1.0);
    let mut x = input.to_vec();
    for part in x.chunks_mut(block) {
        voice.process(part);
    }
    x
}

/// The frequency of the last half of `x`, from its rising zero crossings.
fn frequency(x: &[f32], rate: u32) -> f32 {
    let x = &x[x.len() / 2..];
    let crossings: Vec<usize> = (1..x.len()).filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0).collect();
    let (first, last) = (crossings[0], crossings[crossings.len() - 1]);
    (crossings.len() - 1) as f32 * rate as f32 / (last - first) as f32
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
}

#[test]
fn a_shifted_voice_lands_on_the_same_pitch_at_every_rate() {
    let recipes = [
        ("up a fifth", Recipe { pitch: 7.0, ..Recipe::DRY }),
        ("down an octave", Recipe { pitch: -12.0, ..Recipe::DRY }),
        ("up an octave", Recipe { pitch: 12.0, ..Recipe::DRY }),
    ];
    for (name, recipe) in recipes {
        let want = 220.0 * 2.0f32.powf(recipe.pitch / 12.0);
        for rate in RATES {
            let out = run(&recipe, rate, &sine(rate, 220.0, 0.4, 1.5), 480);
            let got = frequency(&out, rate);
            assert!((got / want - 1.0).abs() < 0.01, "{name} at {rate} Hz: {got} Hz, wanted {want}");
        }
    }
}

/// A pulse for every closing of the vocal folds, rung through two resonances, at `rate`.
fn vowel(rate: u32, pitch_hz: f32, seconds: f32) -> Vec<f32> {
    let sr = rate as f32;
    let mut first = Biquad::new(Shape::Band, sr, 700.0, 6.0);
    let mut second = Biquad::new(Shape::Band, sr, 1200.0, 8.0);
    let mut phase = 0.0f32;
    (0..(sr * seconds) as usize)
        .map(|_| {
            phase += pitch_hz / sr;
            let pulse = if phase >= 1.0 {
                phase -= 1.0;
                1.0
            } else {
                0.0
            };
            (first.process(pulse) + 0.7 * second.process(pulse)) * 4.0
        })
        .collect()
}

/// The shortest lag whose autocorrelation is nearly the best, between 60 and 500 Hz.
fn pitch_of(x: &[f32], rate: u32) -> f32 {
    let x = &x[x.len() / 2..];
    let n = x.len() - rate as usize / 60;
    let scores: Vec<f32> =
        (rate as usize / 500..rate as usize / 60).map(|lag| (0..n).map(|i| x[i] * x[i + lag]).sum()).collect();
    let best = scores.iter().cloned().fold(f32::MIN, f32::max);
    let first = scores.iter().position(|&s| s > 0.9 * best).unwrap();
    let top = (first..(first + rate as usize / 1600).min(scores.len()))
        .fold(first, |b, l| if scores[l] > scores[b] { l } else { b });
    rate as f32 / (top + rate as usize / 500) as f32
}

#[test]
fn a_voice_with_moved_formants_lands_on_the_same_pitch_at_every_rate() {
    let recipe = Recipe { pitch: 5.0, formant: 1.15, ..Recipe::DRY };
    let want = 130.0 * 2.0f32.powf(5.0 / 12.0);
    for rate in RATES {
        let out = run(&recipe, rate, &vowel(rate, 130.0, 1.5), 480);
        let got = pitch_of(&out, rate);
        assert!((got / want - 1.0).abs() < 0.02, "at {rate} Hz: {got} Hz, wanted {want}");
    }
}

#[test]
fn a_filter_corner_stays_at_its_frequency_at_every_rate() {
    let cases = [
        ("high-pass", Recipe { highpass_hz: 1000.0, ..Recipe::DRY }),
        ("low-pass", Recipe { lowpass_hz: 1000.0, ..Recipe::DRY }),
    ];
    for (name, recipe) in cases {
        for rate in RATES {
            let level = |hz: f32| rms(&run(&recipe, rate, &sine(rate, hz, 0.3, 1.0), 480)[rate as usize / 2..]);
            let (low, high) = (level(100.0), level(8000.0));
            let pass = if name == "high-pass" { high } else { low };
            let ratio = level(1000.0) / pass;
            assert!((ratio - 0.707).abs() < 0.06, "{name} at {rate} Hz: {ratio} at the corner");
        }
    }
}

#[test]
fn every_voice_is_independent_of_the_block_size_at_every_rate() {
    for rate in RATES {
        let mut x = sine(rate, 180.0, 0.4, 0.6);
        x.extend(sine(rate, 1500.0, 0.2, 0.3));
        for (name, recipe, _) in CASES {
            let whole = run(recipe, rate, &x, 480);
            for block in [1, 7, 4096] {
                let other = run(recipe, rate, &x, block);
                assert!(
                    whole.iter().zip(&other).all(|(a, b)| a.to_bits() == b.to_bits()),
                    "{name} at {rate} Hz changes with blocks of {block}"
                );
            }
        }
    }
}

/// Milliseconds from `from` until the level, taken over `window` ms, is 20 dB under what it was
/// just before.
fn fall_ms(out: &[f32], rate: u32, from: usize, window: f32) -> f32 {
    let n = (window * rate as f32 / 1000.0) as usize;
    let before = rms(&out[from - 4 * n..from]);
    let windows = out[from..].windows(n).position(|w| rms(w) < 0.1 * before);
    windows.expect("the level never falls by 20 dB") as f32 * 1000.0 / rate as f32
}

/// Half a second of a loud tone, then a second of silence, and where the silence starts.
fn word(rate: u32, hz: f32) -> (Vec<f32>, usize) {
    let mut x = sine(rate, hz, 0.2, 0.5);
    let end = x.len();
    x.resize(end + rate as usize, 0.0);
    (x, end)
}

#[test]
fn a_vocoder_band_falls_silent_in_the_same_time_at_every_rate() {
    // A band high enough that its filter rings for a millisecond, not for longer than the follower.
    let recipe = Recipe { vocoder_hz: 1000.0, gain: 0.2, ..Recipe::DRY };
    for rate in TIMED_RATES {
        let (x, end) = word(rate, 2000.0);
        let got = fall_ms(&run(&recipe, rate, &x, 480), rate, end, 2.0);
        assert!((got - 24.0).abs() < 3.0, "at {rate} Hz the band falls 20 dB in {got} ms");
    }
}

#[test]
fn radio_hiss_and_keying_follow_speech_alike_at_every_rate() {
    let hiss = Recipe { hiss: 0.04, ..Recipe::DRY };
    let roger = Recipe { roger: 0.5, ..Recipe::DRY };
    for rate in TIMED_RATES {
        let (x, end) = word(rate, 200.0);
        // Measured from 40 ms into the silence, where the hiss is all there is.
        let hiss_ms = fall_ms(&run(&hiss, rate, &x, 480), rate, end + rate as usize / 25, 10.0);
        assert!((60.0..80.0).contains(&hiss_ms), "at {rate} Hz the hiss falls 20 dB in {hiss_ms} ms");
        // The tail comes 350 ms after the speaker has gone quiet.
        let out = run(&roger, rate, &x, 480);
        let tail = out[end..].iter().position(|s| s.abs() > 1e-3).expect("no tail") as f32 * 1000.0 / rate as f32;
        assert!((470.0..500.0).contains(&tail), "at {rate} Hz the tail comes {tail} ms after the word");
    }
}

#[test]
fn a_change_of_voice_dips_for_as_long_at_every_rate() {
    for rate in TIMED_RATES {
        let mut voice = Voice::new(rate);
        voice.set(&Recipe { gain: 0.5, ..Recipe::DRY }, 0.0, 1.0);
        let mut out = vec![0.5; rate as usize / 10];
        voice.process(&mut out);
        let ms = |samples: usize| samples as f32 * 1000.0 / rate as f32;
        let bottom = out.iter().position(|&s| s == 0.0).expect("no dip") + 1;
        let back = out[bottom..].iter().position(|s| s == out.last().unwrap()).unwrap() + 1;
        assert!((ms(bottom) - 5.0).abs() < 0.2, "at {rate} Hz the old voice fades in {} ms", ms(bottom));
        assert!((ms(back) - 5.0).abs() < 0.2, "at {rate} Hz the new voice fades in {} ms", ms(back));
    }
}

#[test]
fn the_noise_gate_closes_in_the_same_time_at_every_rate() {
    let close_ms = |rate: u32| {
        // Speech at -20 dB, then a steady murmur under the threshold that shows how far open it is.
        let mut x = sine(rate, 200.0, 0.1, 0.5);
        let end = x.len();
        x.resize(end + rate as usize, 0.001);
        Mic::new(rate).process(&mut x, 0.0, Some(-40.0));
        x[end..].iter().position(|&s| s < 0.0001).expect("it stays open") as f32 * 1000.0 / rate as f32
    };
    let want = close_ms(48_000);
    for rate in [8_000, 44_100, 96_000, 192_000] {
        let got = close_ms(rate);
        assert!((got - want).abs() < 2.0, "closes in {got} ms at {rate} Hz, in {want} at 48 kHz");
    }
}

#[test]
fn a_reverb_tail_darkens_as_fast_at_every_rate() {
    let recipe = Recipe { reverb_size: 0.95, reverb_damp: 0.45, reverb_mix: 0.5, ..Recipe::DRY };
    // How many decibels a second the tail loses around 4 kHz, where the damping works.
    let loss = |rate: u32| {
        let mut noise = Noise::default();
        let mut band = Biquad::new(Shape::Band, rate as f32, 4000.0, 3.0);
        let x: Vec<f32> = (0..rate).map(|i| if i < rate / 5 { band.process(noise.next()) } else { 0.0 }).collect();
        let out = run(&recipe, rate, &x, 480);
        let level = |s: f32| rms(&out[(s * rate as f32) as usize..((s + 0.1) * rate as f32) as usize]);
        20.0 * (level(0.25) / level(0.45)).log10() / 0.2
    };
    let want = loss(48_000);
    for rate in [44_100, 96_000] {
        let got = loss(rate);
        assert!((got / want - 1.0).abs() < 0.15, "{got} dB a second at {rate} Hz, {want} at 48 kHz");
    }
}
