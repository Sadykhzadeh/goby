//! The soundboard's mixer: up to four clips laid over the voice on the audio thread. It never
//! allocates, and as long as whoever sends the clips keeps a handle on each of them until the
//! mixer has let go of it, it never frees either.

use std::sync::Arc;

/// Clips that can sound at once; one more takes the place of the oldest.
pub const VOICES: usize = 4;

/// Where the limiter starts to bend: below it the mix is a plain sum.
const KNEE: f32 = 0.8;

/// What the window asks of the mixer.
#[derive(Debug)]
pub enum Command {
    /// Play `clip`. One with the same `id` that is still sounding starts over.
    Play { id: u64, clip: Arc<[f32]> },
    /// Fade every clip out.
    Stop,
}

struct Playing {
    id: u64,
    clip: Arc<[f32]>,
    at: usize,
    started: u64,
    /// Frames left of the fade after a stop; `None` while it plays on.
    fading: Option<u32>,
}

pub struct Board {
    playing: [Option<Playing>; VOICES],
    starts: u64,
    fade: u32,
}

/// Keeps `x` inside -1..1: untouched up to the knee, then bent ever flatter.
fn limit(x: f32) -> f32 {
    let size = x.abs();
    if size <= KNEE {
        return x;
    }
    let over = (size - KNEE) / (1.0 - KNEE);
    (KNEE + (1.0 - KNEE) * over / (1.0 + over)).copysign(x)
}

impl Board {
    pub fn new(sample_rate: u32) -> Board {
        Board { playing: [None, None, None, None], starts: 0, fade: (sample_rate / 200).max(1) }
    }

    pub fn apply(&mut self, command: Command) {
        match command {
            Command::Play { id, clip } => {
                self.starts += 1;
                let same = self.playing.iter().position(|p| p.as_ref().is_some_and(|p| p.id == id));
                let free = self.playing.iter().position(Option::is_none);
                // With neither, the one started first makes room.
                let oldest = || (0..VOICES).min_by_key(|&i| self.playing[i].as_ref().map_or(0, |p| p.started));
                let Some(at) = same.or(free).or_else(oldest) else { return };
                self.playing[at] = Some(Playing { id, clip, at: 0, started: self.starts, fading: None });
            }
            Command::Stop => {
                for p in self.playing.iter_mut().flatten() {
                    p.fading.get_or_insert(self.fade);
                }
            }
        }
    }

    /// Adds what is playing, at `volume`, to `block`. With nothing playing the block is left
    /// bit for bit as it was.
    pub fn mix(&mut self, block: &mut [f32], volume: f32) {
        if self.playing.iter().all(Option::is_none) {
            return;
        }
        for s in block.iter_mut() {
            let mut sum = 0.0;
            for slot in &mut self.playing {
                let Some(p) = slot else { continue };
                let Some(&x) = p.clip.get(p.at) else {
                    *slot = None;
                    continue;
                };
                p.at += 1;
                match &mut p.fading {
                    None => sum += x,
                    Some(left) => {
                        *left -= 1;
                        sum += x * *left as f32 / self.fade as f32;
                        if *left == 0 {
                            *slot = None;
                        }
                    }
                }
            }
            *s = limit(*s + sum * volume);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(value: f32, frames: usize) -> Arc<[f32]> {
        vec![value; frames].into()
    }

    fn play(board: &mut Board, id: u64, clip: &Arc<[f32]>) {
        board.apply(Command::Play { id, clip: clip.clone() });
    }

    fn mixed(board: &mut Board, voice: f32, frames: usize) -> Vec<f32> {
        let mut block = vec![voice; frames];
        board.mix(&mut block, 1.0);
        block
    }

    #[test]
    fn a_silent_board_leaves_the_voice_bit_for_bit() {
        let mut board = Board::new(48_000);
        let voice = [0.0, -0.0, 0.93, -1.5, f32::MIN_POSITIVE, 0.25];
        let mut block = voice;
        board.mix(&mut block, 2.0);
        assert_eq!(block.map(f32::to_bits), voice.map(f32::to_bits));
        // And again once a clip has run out.
        play(&mut board, 1, &clip(0.1, 4));
        mixed(&mut board, 0.0, 8);
        let mut block = voice;
        board.mix(&mut block, 2.0);
        assert_eq!(block.map(f32::to_bits), voice.map(f32::to_bits));
    }

    #[test]
    fn clips_add_to_the_voice_at_the_volume_and_end() {
        let mut board = Board::new(48_000);
        play(&mut board, 1, &clip(0.2, 3));
        play(&mut board, 2, &clip(0.1, 2));
        let mut block = [0.1f32; 4];
        board.mix(&mut block, 0.5);
        for (got, want) in block.iter().zip([0.25, 0.25, 0.2, 0.1]) {
            assert!((got - want).abs() < 1e-6, "{block:?}");
        }
    }

    #[test]
    fn a_loud_mix_never_reaches_past_one_nor_turns_over() {
        let mut board = Board::new(48_000);
        for id in 0..4 {
            play(&mut board, id, &clip(0.8, 16));
        }
        for voice in [1.0, 0.0, 100.0] {
            assert!(mixed(&mut board, voice, 2).iter().all(|s| (0.8..=1.0).contains(s)));
        }
        assert!(mixed(&mut board, -100.0, 2).iter().all(|s| (-1.0..=-0.8).contains(s)));
        let mut last = -1.1;
        for i in -400..=400 {
            let y = limit(i as f32 / 100.0);
            assert!(y >= last && y.abs() <= 1.0, "{i}: {y} after {last}");
            last = y;
        }
    }

    #[test]
    fn four_sound_at_once_and_a_fifth_takes_the_oldest_place() {
        let mut board = Board::new(48_000);
        let clips: Vec<_> = [0.01, 0.02, 0.04, 0.08, 0.16].map(|v| clip(v, 100)).into();
        for (id, c) in clips.iter().enumerate() {
            play(&mut board, id as u64, c);
        }
        let sum = mixed(&mut board, 0.0, 1)[0];
        assert!((sum - 0.30).abs() < 1e-6, "{sum}");
        assert_eq!(Arc::strong_count(&clips[0]), 1, "the first one made room");
    }

    #[test]
    fn a_clip_pressed_again_starts_over() {
        let mut board = Board::new(48_000);
        let ramp: Arc<[f32]> = vec![0.1, 0.2, 0.3].into();
        play(&mut board, 7, &ramp);
        mixed(&mut board, 0.0, 2);
        play(&mut board, 7, &ramp);
        assert_eq!(mixed(&mut board, 0.0, 4), [0.1, 0.2, 0.3, 0.0]);
    }

    #[test]
    fn stop_fades_everything_out_and_lets_go_of_the_clips() {
        let mut board = Board::new(1000);
        let long = clip(0.5, 100);
        play(&mut board, 1, &long);
        board.apply(Command::Stop);
        let out = mixed(&mut board, 0.0, 10);
        assert!(out[0] < 0.5 && out[..5].windows(2).all(|w| w[1] < w[0]), "{out:?}");
        assert_eq!(&out[4..], [0.0; 6]);
        assert_eq!(Arc::strong_count(&long), 1);
    }
}
