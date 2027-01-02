//! The block path must not touch the heap: once a voice is set up, processing blocks
//! allocates nothing. Counted with a global allocator that only counts on this thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use goby_dsp::fx::Noise;

#[path = "support/voices.rs"]
mod voices;

struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

const SR: u32 = 48_000;
const BLOCK: usize = 480;

fn allocations() -> usize {
    ALLOCATIONS.with(Cell::get)
}

#[test]
fn voices_do_not_allocate_per_block() {
    let mut noise = Noise::default();
    let mut block = vec![0.0f32; BLOCK];
    for (name, recipe, _) in voices::CASES {
        let mut voice = goby_dsp::dsp::Voice::new(SR);
        voice.set(recipe, 0.0, 1.0);
        for _ in 0..20 {
            block.iter_mut().for_each(|s| *s = 0.3 * noise.next());
            voice.process(&mut block);
        }
        let before = allocations();
        for _ in 0..50 {
            block.iter_mut().for_each(|s| *s = 0.3 * noise.next());
            voice.process(&mut block);
        }
        let made = allocations() - before;
        assert_eq!(made, 0, "{name} allocated {made} times in 50 blocks");
    }
}

/// Switching voices happens in the audio thread too: the next recipe's filters are built and
/// the old one's tails cleared at the bottom of a fade, and none of it may allocate. Every
/// voice is stepped through in both directions with a changing tone, so each recipe is both
/// switched into and out of.
#[test]
fn switching_voices_and_tones_does_not_allocate() {
    let mut noise = Noise::default();
    let mut block = vec![0.0f32; BLOCK];
    let mut voice = goby_dsp::dsp::Voice::new(SR);
    let order: Vec<usize> = (0..voices::CASES.len()).chain((0..voices::CASES.len()).rev()).collect();
    let before = allocations();
    for (n, &k) in order.iter().enumerate() {
        let (name, recipe, _) = &voices::CASES[k];
        voice.set(recipe, (n % 25) as f32 - 12.0, 1.0);
        for _ in 0..12 {
            block.iter_mut().for_each(|s| *s = 0.3 * noise.next());
            voice.process(&mut block);
        }
        let made = allocations() - before;
        assert_eq!(made, 0, "{name} allocated {made} times while it was switched in");
    }
}

/// The soundboard runs on the same thread as the voices.
#[test]
fn the_soundboard_does_not_allocate() {
    use goby_dsp::board::{Board, Command};
    let clip: std::sync::Arc<[f32]> = vec![0.5f32; 3 * BLOCK].into();
    let mut board = Board::new(SR);
    let mut block = vec![0.0f32; BLOCK];
    let before = allocations();
    for id in 0..6 {
        board.apply(Command::Play { id, clip: clip.clone() });
    }
    board.mix(&mut block, 1.0);
    board.apply(Command::Stop);
    for _ in 0..4 {
        board.mix(&mut block, 1.0);
    }
    assert_eq!(allocations(), before);
}
