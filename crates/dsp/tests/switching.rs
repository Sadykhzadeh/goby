//! Changing voice while sound plays, as the hotkeys do: the output stays finite and inside
//! full scale across every change.

use goby_dsp::dsp::Voice;
use goby_dsp::fx::Noise;

#[path = "support/voices.rs"]
mod voices;
use voices::CASES;

const SR: u32 = 48_000;

fn voiced(seconds: f32) -> Vec<f32> {
    let mut noise = Noise::default();
    (0..(seconds * SR as f32) as usize)
        .map(|i| {
            let t = i as f32 / SR as f32;
            let burst = if (t % 1.0) < 0.3 { 0.3 * noise.next() } else { 0.0 };
            let phase = std::f32::consts::TAU * (100.0 * t + 975.0 * (t % 1.0) * (t % 1.0));
            burst + 0.4 * phase.sin()
        })
        .collect()
}

#[test]
fn stepping_through_every_voice_while_playing_stays_finite_and_within_full_scale() {
    // A voice every 150 ms, in the table's order and then backwards, in blocks of 480.
    let mut order: Vec<usize> = (0..CASES.len()).collect();
    order.extend((0..CASES.len()).rev());
    let input = voiced(order.len() as f32 * 0.15);
    let mut voice = Voice::new(SR);
    let mut out = input.clone();
    let per = SR as usize * 15 / 100;
    for (n, block) in out.chunks_mut(480).enumerate() {
        let (name, recipe, _) = &CASES[order[(n * 480 / per).min(order.len() - 1)]];
        voice.set(recipe, 0.0, 1.0);
        voice.process(block);
        assert!(block.iter().all(|s| s.is_finite() && s.abs() <= 1.0), "{name}, block {n}");
    }
}
