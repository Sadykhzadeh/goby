//! The voices at the rates the devices hand out: the pitch a recipe asks for and the corner
//! of its filters are in hertz, so they must come out the same at 44.1, 48 and 96 kHz.

use goby_dsp::dsp::{Recipe, Voice};
use goby_dsp::fx::{Biquad, Shape};

#[path = "support/voices.rs"]
mod voices;
use voices::CASES;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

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
