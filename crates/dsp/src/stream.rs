//! The per-sample plumbing around the voices: microphone packets into mono float, the
//! scope taps, the dry mix, and the reader that drains a ring at its output's own clock.
//! The WASAPI side, which only moves whole buffers, stays in the app.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::ring::Consumer;

/// Ring fill the outputs steer towards. Larger is safer, smaller is snappier.
const TARGET_MS: f64 = 12.0;

/// Length of the fade over a break in the audio, long enough not to be heard as a click.
const FADE_MS: u32 = 5;

/// Sample format of a stream's buffer; shared mode is always float, exclusive mode is not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sample {
    F32,
    I32,
    I16,
}

/// Turns one captured packet into mono float, whatever the stream delivers.
///
/// # Safety
/// `data` holds `frames * channels` samples in the `sample` format.
pub unsafe fn to_mono(data: *const u8, frames: usize, channels: usize, sample: Sample, out: &mut [f32]) {
    let n = frames * channels;
    let read = |i: usize| unsafe {
        match sample {
            Sample::F32 => *(data as *const f32).add(i),
            Sample::I32 => *(data as *const i32).add(i) as f32 / 2_147_483_648.0,
            Sample::I16 => *(data as *const i16).add(i) as f32 / 32_768.0,
        }
    };
    debug_assert!(out.len() >= frames && n >= frames);
    for (f, o) in out[..frames].iter_mut().enumerate() {
        *o = (0..channels).map(|c| read(f * channels + c)).sum::<f32>() / channels as f32;
    }
}

/// Writes `block` into a scope's taps from `start` on, wrapping around at the end.
pub fn tap(scope: &[AtomicU32], start: usize, block: &[f32]) {
    let mut j = start % scope.len();
    for s in block {
        scope[j].store(s.to_bits(), Relaxed);
        j += 1;
        if j == scope.len() {
            j = 0;
        }
    }
}

/// Mixes a share of the untouched `dry` signal back into the voiced block. The share follows
/// its setting with a 10 ms time constant, so a knob turned while sound plays does not jump the
/// waveform.
pub struct Blend {
    share: f32,
    ramp: f32,
}

impl Blend {
    pub fn new(sample_rate: u32) -> Self {
        Self { share: 0.0, ramp: 1.0 - (-1.0 / (0.01 * sample_rate as f32)).exp() }
    }

    pub fn process(&mut self, block: &mut [f32], dry: &[f32], share: f32) {
        for (s, d) in block.iter_mut().zip(dry) {
            self.share += (share - self.share) * self.ramp;
            *s = *s * (1.0 - self.share) + d * self.share;
        }
    }
}

/// Pulls processed audio from the ring at the output's own clock.
pub struct Reader {
    ring: Consumer,
    rate: u32,
    frac: f64,
    s0: f32,
    s1: f32,
    target: f64,
    fill: f64,
    /// Fill at which playback (re)starts, and what is kept of a backlog: the target plus half a
    /// mic packet, so the ring starts out at the top of its sawtooth rather than the bottom.
    start: f64,
    priming: bool,
    underruns: u32,
    /// The last sample played.
    last: f32,
    /// Over a break the output fades from the sample it had reached, `held`, into whatever plays
    /// next. `fade_left` counts the frames of that fade down from `fade_len`.
    held: f32,
    fade_left: u32,
    fade_len: u32,
}

impl Reader {
    pub fn new(ring: Consumer, rate: u32) -> Self {
        let target = rate as f64 * TARGET_MS / 1000.0;
        Self {
            ring,
            rate,
            frac: 0.0,
            s0: 0.0,
            s1: 0.0,
            target,
            fill: target,
            start: target,
            priming: true,
            underruns: 0,
            last: 0.0,
            held: 0.0,
            fade_left: 0,
            fade_len: (rate * FADE_MS / 1000).max(1),
        }
    }

    /// Sizes the cushion from the mic's packet and this output's period, both in frames;
    /// a packet of 0 keeps the default. The ring has to bridge one mic packet plus 2 ms of
    /// scheduling jitter. When the output takes much smaller bites than the mic delivers
    /// (10 ms shared-mode packets into the cable's 2.67 ms periods), the fill sweeps evenly
    /// over a packet, so half a packet plus one period is enough to never run dry.
    ///
    /// Both of those are the fill averaged over single frames, while the output empties a
    /// whole period at every wake-up. So an output whose period is longer than a mic packet,
    /// such as headphones that only do 10 ms fed by *Low latency*'s 3 ms packets, needs a
    /// whole period and the same 2 ms instead; short of that it runs dry about thirty times
    /// a second however steady the two clocks are. Below one packet that floor is never the
    /// larger of the two, so the pairs that already played keep the cushion they had.
    pub fn set_target(&mut self, packet: u32, period: u32) {
        if packet == 0 {
            return;
        }
        let slack = self.rate / 500;
        let frames = (packet + slack).min(packet / 2 + period + slack).max(period + slack) as f64;
        if frames != self.target {
            self.target = frames;
            self.fill = frames;
        }
        self.start = frames + (packet / 2) as f64;
    }

    /// Fills an output buffer of `channels`-sample frames, the same sample in each channel.
    pub fn render(&mut self, buf: &mut [f32], channels: usize) {
        for frame in buf.chunks_exact_mut(channels) {
            frame.fill(self.next());
        }
    }

    /// Samples waiting in the ring.
    pub fn queued(&self) -> usize {
        self.ring.len()
    }

    /// Times the ring ran dry so far.
    pub fn underruns(&self) -> u32 {
        self.underruns
    }

    fn next(&mut self) -> f32 {
        let mut x = self.read();
        if self.fade_left > 0 {
            self.fade_left -= 1;
            let t = self.fade_left as f32 / self.fade_len as f32;
            x += (self.held - x) * t * t * (3.0 - 2.0 * t);
        }
        self.last = x;
        x
    }

    /// Fades from where the output is now into what `read` returns from here on.
    fn cover_break(&mut self) {
        self.held = self.last;
        self.fade_left = self.fade_len;
    }

    /// The next frame as the ring has it, silence while it fills up.
    fn read(&mut self) -> f32 {
        let avail = self.ring.len() as f64;
        if self.priming {
            if avail < self.start {
                return 0.0;
            }
            self.priming = false;
            self.cover_break();
        }
        // After a long stall, throw away the backlog instead of playing it late. As much stays as
        // a start waits for: with only the target left, a packet just taken and the next one a
        // whole packet away, the ring would run dry at once.
        if avail > self.target * 4.0 {
            self.ring.skip((avail - self.start) as usize);
            self.cover_break();
        }
        self.fill += (avail - self.fill) * 0.0005;
        // Proportional nudge, capped at ±0.5 %: inaudible, but enough for any real clock drift.
        let nudge = ((self.fill - self.target) / self.target * 0.02).clamp(-0.005, 0.005);
        self.frac += 1.0 + nudge;
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            self.s0 = self.s1;
            match self.ring.pop() {
                Some(s) => self.s1 = s,
                None => {
                    self.priming = true;
                    self.underruns += 1;
                    self.cover_break();
                    return 0.0;
                }
            }
        }
        self.s0 + (self.s1 - self.s0) * self.frac as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::ring;

    const RATE: u32 = 48_000;

    #[test]
    fn taps_wrap_around_the_scope() {
        let scope: Vec<AtomicU32> = (0..4).map(|_| AtomicU32::new(0)).collect();
        tap(&scope, 3, &[1.0, 2.0, 3.0]);
        let got: Vec<f32> = scope.iter().map(|s| f32::from_bits(s.load(Relaxed))).collect();
        assert_eq!(got, [2.0, 3.0, 0.0, 1.0]);
    }

    /// The share follows its setting with a 10 ms time constant, so a mix changed between two
    /// packets leaves the output no step larger than one sample of the ramp, and no mix at all
    /// is the voice unchanged.
    #[test]
    fn a_mix_change_is_ramped_not_stepped() {
        let mut blend = Blend::new(RATE);
        let (voice, dry) = (vec![0.5f32; 4800], vec![-0.5f32; 4800]);
        let mut out = voice.clone();
        blend.process(&mut out, &dry, 0.0);
        assert_eq!(out, voice);
        let mut next = voice.clone();
        blend.process(&mut next, &dry, 1.0);
        let joined: Vec<f32> = std::iter::once(voice[0]).chain(next.iter().copied()).collect();
        let largest = joined.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(largest < 0.005, "a mix change steps the output by {largest}");
        assert!((next[4799] + 0.5).abs() < 1e-3, "the full mix is not reached: {}", next[4799]);
    }

    #[test]
    fn exclusive_formats_turn_into_mono_float() {
        let mut out = [0.0f32; 2];
        let i16_stereo: [i16; 4] = [16384, -16384, i16::MAX, i16::MAX];
        unsafe { to_mono(i16_stereo.as_ptr() as *const u8, 2, 2, Sample::I16, &mut out) };
        assert_eq!(out[0], 0.0);
        assert!((out[1] - 1.0).abs() < 1e-4);

        let i32_mono: [i32; 2] = [i32::MIN, 1 << 30];
        unsafe { to_mono(i32_mono.as_ptr() as *const u8, 2, 1, Sample::I32, &mut out) };
        assert_eq!(out, [-1.0, 0.5]);

        let f32_stereo: [f32; 4] = [0.25, 0.75, -1.0, 0.0];
        unsafe { to_mono(f32_stereo.as_ptr() as *const u8, 2, 2, Sample::F32, &mut out) };
        assert_eq!(out, [0.5, -0.5]);
    }

    #[test]
    fn a_smaller_mic_packet_shrinks_the_cushion() {
        // Exclusive mode: 3 ms packets, so the reader aims for 5 ms instead of 12.
        let (mut prod, cons) = ring(RATE as usize);
        let mut r = Reader::new(cons, RATE);
        let target = RATE * 5 / 1000;
        r.set_target(RATE * 3 / 1000, 128);
        assert_eq!(r.target, target as f64);
        let mut fed = 0.0f64;
        for _ in 0..20_000 {
            fed += RATE as f64 / 1000.0;
            while fed >= 1.0 {
                prod.push(0.1);
                fed -= 1.0;
            }
            for _ in 0..RATE / 1000 {
                r.next();
            }
        }
        let fill = r.ring.len() as u32;
        assert!(fill.abs_diff(target) < target / 2, "fill {fill}, target {target}");
        assert_eq!(r.underruns, 0);
    }

    #[test]
    fn shared_mode_packets_reach_the_cable_without_gaps() {
        // 10 ms mic packets, each up to 1 ms late, into the cable's 2.67 ms periods: the
        // cushion stays under one packet and the cable never runs dry, from the first packet on.
        let (packet, period) = (RATE / 100, 128);
        for drift in [-0.002, 0.0, 0.002] {
            let (mut prod, cons) = ring(RATE as usize);
            let mut r = Reader::new(cons, RATE);
            r.set_target(packet, period);
            assert!(r.target < packet as f64, "target {} frames", r.target);
            let (mut seed, mut sent, mut due) = (1u32, 0u32, 0.0f64);
            for t in 0..RATE * 60 {
                if t as f64 >= due {
                    (0..packet).for_each(|_| _ = prod.push(0.1));
                    sent += 1;
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let late = (seed >> 16) as f64 / 65_536.0 * RATE as f64 / 1000.0;
                    due = (sent * packet) as f64 / (1.0 + drift) + late;
                }
                if t % period == 0 {
                    (0..period).for_each(|_| _ = r.next());
                }
            }
            assert_eq!(r.underruns, 0, "drift {drift}");
        }
    }

    /// Mic packets of `packet` frames into an output that asks for `period` frames at a time,
    /// for `seconds`. The mic's clock runs `drift` fast, each packet is up to `late` frames
    /// late, and the output's wake-ups start `phase` frames in and are up to a quarter of that
    /// late. Answers the times the ring ran dry.
    fn play_pair(packet: u32, period: u32, late: f64, drift: f64, phase: f64, seconds: f64) -> u32 {
        let (mut prod, cons) = ring(RATE as usize);
        let mut r = Reader::new(cons, RATE);
        let mut seed = 7u32;
        let mut jitter = move |by: f64| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f64 / 65_536.0 * by
        };
        let mut buf = vec![0.0f32; period as usize];
        let (mut packets, mut wakes) = (0u64, 0u64);
        let (mut next_packet, mut next_wake) = (0.0f64, phase);
        let end = RATE as f64 * seconds;
        while next_packet.min(next_wake) <= end {
            if next_packet <= next_wake {
                (0..packet).for_each(|_| _ = prod.push(0.1));
                packets += 1;
                let due = (packets * packet as u64) as f64 / (1.0 + drift);
                next_packet = (due + jitter(late)).max(next_packet);
            } else {
                r.set_target(packet, period);
                r.render(&mut buf, 1);
                wakes += 1;
                let due = (wakes * period as u64) as f64 + phase;
                next_wake = (due + jitter(late / 4.0)).max(next_wake);
            }
        }
        r.underruns()
    }

    /// An output whose period is longer than one mic packet empties the ring faster than the
    /// microphone refills it between two wake-ups, so it used to run dry about thirty times a
    /// second: the voice broke up for anyone listening. Every one of these pairs is a mic in
    /// *Low latency* (3 ms packets, and the 2 and 4 ms packets other devices give) against an
    /// output with no short period of its own, such as headphones used for "Hear myself".
    #[test]
    fn an_output_period_longer_than_a_mic_packet_does_not_run_dry() {
        let pairs = [(96, 480), (128, 480), (144, 480), (192, 480), (240, 480), (144, 256), (144, 441), (144, 1024)];
        for (packet, period) in pairs {
            for (late, drift) in [(0.0, 0.0), (96.0, 0.002), (96.0, -0.002)] {
                for phase in [0.5, 140.0] {
                    let dry = play_pair(packet, period, late, drift, phase, 4.0);
                    assert_eq!(dry, 0, "mic {packet} into {period}, {late} frames late, drift {drift}");
                }
            }
        }
    }

    /// The pairs that already played without a gap keep the cushion they had, so nothing
    /// waits longer than before. The cable at a 128-frame period carries the documented
    /// 28 ms from a shared-mode mic and 17 ms with *Low latency*.
    #[test]
    fn the_cushion_of_the_pairs_that_played_does_not_grow() {
        for (packet, period, frames) in [(480, 128, 464), (144, 128, 240), (480, 480, 576)] {
            let (_, cons) = ring(RATE as usize);
            let mut r = Reader::new(cons, RATE);
            r.set_target(packet, period);
            assert_eq!(r.target, frames as f64, "mic {packet} into {period}");
        }
        for (packet, period) in [(480, 128), (144, 128)] {
            let dry = play_pair(packet, period, 96.0, 0.002, 0.5, 4.0);
            assert_eq!(dry, 0, "mic {packet} into {period}: {dry} dry runs");
        }
    }

    #[test]
    fn fill_stays_near_target_under_clock_drift() {
        let target = (RATE as f64 * TARGET_MS / 1000.0) as usize;
        for drift in [-0.002, 0.0, 0.002] {
            // Feed RATE * (1 + drift) samples per second, read RATE per second, for 60 s.
            let (mut prod, cons) = ring(RATE as usize);
            let mut r = Reader::new(cons, RATE);
            let mut fed = 0.0f64;
            for _ in 0..60_000 {
                fed += RATE as f64 * (1.0 + drift) / 1000.0;
                while fed >= 1.0 {
                    prod.push(0.1);
                    fed -= 1.0;
                }
                for _ in 0..RATE / 1000 {
                    r.next();
                }
            }
            let fill = r.ring.len();
            assert!(fill.abs_diff(target) < target / 2, "drift {drift}: fill {fill}, target {target}");
        }
    }

    /// Asking for more than the capture delivered: the reader plays silence and counts the
    /// underrun.
    #[test]
    fn underrun_plays_silence_and_counts_it() {
        let (mut prod, cons) = ring(RATE as usize);
        let mut r = Reader::new(cons, RATE);
        for _ in 0..2000 {
            prod.push(0.3);
        }
        let out: Vec<f32> = (0..4000).map(|_| r.next()).collect();
        assert!(r.underruns() >= 1, "no underrun counted");
        assert!(out[3500..].iter().all(|&s| s == 0.0), "output after the data ran out is not silence");
        assert!(out[..200].iter().all(|&s| (0.0..=0.3).contains(&s)), "data before the underrun was altered");
    }

    /// A 200 Hz tone in 10 ms packets, each ending at the tone's peak, played in the cable's
    /// 128-frame periods. `packets` and `periods` say which of them happen, by their place in time
    /// in frames.
    fn play_tone(seconds: u32, packets: impl Fn(u32) -> bool, periods: impl Fn(u32) -> bool) -> (Vec<f32>, Reader) {
        let (packet, period) = (RATE / 100, 128);
        let (mut prod, cons) = ring(RATE as usize);
        let mut r = Reader::new(cons, RATE);
        r.set_target(packet, period);
        let mut out = Vec::new();
        for t in 0..RATE * seconds {
            if t % packet == 0 && packets(t) {
                for i in t..t + packet {
                    prod.push((0.5 * (std::f64::consts::TAU * 200.0 * i as f64 / RATE as f64).cos()) as f32);
                }
            }
            if t % period == 0 && periods(t) {
                out.extend((0..period).map(|_| r.next()));
            }
        }
        (out, r)
    }

    /// The steepest that tone gets from one sample to the next.
    const TONE_STEP: f32 = 0.5 * std::f32::consts::TAU * 200.0 / RATE as f32;

    fn largest_step(out: &[f32]) -> f32 {
        out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    /// The capture misses 60 ms in the middle of a loud tone: the output fades out of it and back
    /// in, with no step much larger than the tone's own.
    #[test]
    fn a_stall_fades_out_and_back_in_instead_of_clicking() {
        let (out, r) = play_tone(1, |t| !(24_000..24_000 + RATE * 60 / 1000).contains(&t), |_| true);
        assert_eq!(r.underruns(), 1);
        assert!(out.windows(1000).any(|w| w.iter().all(|&s| s == 0.0)), "no silence in the stall");
        assert!(out[out.len() - 4800..].iter().any(|s| s.abs() > 0.49), "the tone does not come back");
        let largest = largest_step(&out);
        assert!(largest < TONE_STEP * 1.5, "a stall steps the output by {largest}, the tone alone by {TONE_STEP}");
    }

    /// The output stops asking for 60 ms while packets keep coming in. Wherever between two of them
    /// it comes back, the reader leaves out what is too old to play without running dry, and
    /// is on its cushion again two seconds later.
    #[test]
    fn leaving_out_a_backlog_neither_runs_dry_nor_costs_latency() {
        let (_, on_time) = play_tone(3, |_| true, |_| true);
        for start in (24_000..24_480).step_by(32) {
            let (_, r) = play_tone(3, |_| true, |t| !(start..start + RATE * 60 / 1000).contains(&t));
            assert_eq!(r.underruns(), 0, "a stall at frame {start} runs the ring dry afterwards");
            let late = r.queued() as f64 - on_time.queued() as f64;
            assert!(late < 0.1 * r.target, "a stall at frame {start} still plays {late} frames late");
        }
    }

    /// What was left out of a loud tone does not show as a step much larger than the tone's own.
    #[test]
    fn leaving_out_a_backlog_does_not_click() {
        // Stalls that start all over the tone's cycle, so some of them jump right across it.
        for start in (24_000..24_240).step_by(16) {
            let (out, _) = play_tone(1, |_| true, |t| !(start..start + RATE * 60 / 1000).contains(&t));
            let largest = largest_step(&out);
            assert!(largest < TONE_STEP * 1.5, "a backlog steps the output by {largest}, the tone by {TONE_STEP}");
        }
    }

    /// Capture that runs ahead of the reader fills the ring, then the newest samples are
    /// dropped. Once the reader runs again it trims its backlog back to its cushion.
    #[test]
    fn overrun_drops_the_newest_samples_and_the_reader_catches_up() {
        let (mut prod, cons) = ring(4096);
        let mut r = Reader::new(cons, RATE);
        let accepted = (0..5000).filter(|_| prod.push(0.1)).count();
        assert_eq!(accepted, 4096, "the ring took more than its capacity");
        assert_eq!(r.queued(), 4096);
        r.next();
        let cushion = r.target;
        assert!((r.queued() as f64 - cushion).abs() <= 2.0, "backlog {} after one frame", r.queued());
    }

    /// A 0.5 % faster capture for a minute: the cushion moves a little but does not keep
    /// growing or shrinking, and a 1 kHz sine comes out with no step larger than the sine's
    /// own steepest slope (up to 2 % more for the clock nudge).
    #[test]
    fn half_a_percent_clock_mismatch_for_a_minute_does_not_click_or_drift() {
        let (mut prod, cons) = ring(RATE as usize);
        let mut r = Reader::new(cons, RATE);
        let slope = 0.5 * std::f64::consts::TAU * 1000.0 / RATE as f64;
        let (mut fed, mut n, mut prev, mut worst_step) = (0.0f64, 0usize, 0.0f32, 0.0f32);
        let mut fills = Vec::new();
        for ms in 0..60_000usize {
            fed += RATE as f64 * 1.005 / 1000.0;
            while fed >= 1.0 {
                let x = (0.5 * (std::f64::consts::TAU * 1000.0 * n as f64 / RATE as f64).sin()) as f32;
                prod.push(x);
                n += 1;
                fed -= 1.0;
            }
            for _ in 0..RATE / 1000 {
                let y = r.next();
                if ms >= 100 {
                    worst_step = worst_step.max((y - prev).abs());
                }
                prev = y;
            }
            if ms % 10_000 == 9_999 {
                fills.push(r.queued());
            }
        }
        assert_eq!(r.underruns(), 0, "the mismatch ran the ring dry");
        assert!(fills.iter().all(|&f| (f as f64) < r.target * 4.0), "fill {fills:?}");
        assert!(worst_step as f64 <= slope * 1.02 + 1e-4, "largest step {worst_step} against a sine slope of {slope}");
    }

    /// A 200 ms stall of the capture: the reader plays silence during it, counts one
    /// underrun, and once data arrives again it is back on its cushion within half a second
    /// with no further underrun.
    #[test]
    fn recovers_after_a_200_ms_stall() {
        let (mut prod, cons) = ring(RATE as usize);
        let mut r = Reader::new(cons, RATE);
        let sine = |n: usize| (0.5 * (std::f64::consts::TAU * 1000.0 * n as f64 / RATE as f64).sin()) as f32;
        // One second in step: 48 samples captured and 48 frames played each millisecond.
        let mut n = 0usize;
        for _ in 0..1000 {
            for _ in 0..48 {
                prod.push(sine(n));
                n += 1;
            }
            for _ in 0..48 {
                r.next();
            }
        }
        assert_eq!(r.underruns(), 0);
        // Nothing is captured for 200 ms while the reader keeps asking for audio.
        let mut silent = 0usize;
        for _ in 0..9_600 {
            if r.next() == 0.0 {
                silent += 1;
            }
        }
        assert!(silent >= 8_500, "only {silent} silent frames during the stall");
        assert!(r.underruns() >= 1, "the stall did not count as an underrun");
        // Capture comes back in a burst of 20 ms, then carries on in step with the reader.
        let burst = r.underruns();
        for _ in 0..960 {
            prod.push(sine(n));
            n += 1;
        }
        for _ in 0..500 {
            for _ in 0..48 {
                prod.push(sine(n));
                n += 1;
            }
            for _ in 0..48 {
                r.next();
            }
        }
        assert_eq!(r.underruns(), burst, "the reader ran dry again after recovering");
        assert!((r.queued() as f64 - r.target).abs() < r.target, "fill {} after recovery", r.queued());
    }

    /// The reader's interpolation weights always sum to one, so a steady level stays steady
    /// through the clock nudge (DC gain of exactly one), and it never dips while a stream
    /// runs faster than the output.
    #[test]
    fn a_steady_level_comes_out_steady_while_the_clocks_drift() {
        let (mut prod, cons) = ring(RATE as usize);
        let mut r = Reader::new(cons, RATE);
        let mut fed = 0.0f64;
        for ms in 0..2000 {
            fed += RATE as f64 * 1.003 / 1000.0;
            while fed >= 1.0 {
                prod.push(0.25);
                fed -= 1.0;
            }
            for _ in 0..RATE / 1000 {
                let y = r.next();
                // Silent until the ring holds its start-up cushion, about 12 ms.
                if ms >= 20 {
                    assert!((y - 0.25).abs() < 1e-6, "{y} at {ms} ms");
                }
            }
        }
    }
}
