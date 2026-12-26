//! Real-time voice effects. Everything here runs inside the audio callback:
//! no allocation after construction, no locks, no syscalls.

use std::f32::consts::PI;

use crate::formant::FormantShifter;
use crate::fx::{
    Biquad, Compressor, Crusher, Delay, Dropout, Echo, Lfo, Modulated, Noise, Reverb, Roger, Shape, Talk, Vocoder,
    Wander, ratio,
};
use crate::mic::limit_at;

/// Closest a read tap may come to the newest sample: `tap` reads two samples past its own
/// position for the cubic, so from here on it is reading audio that has been written. The
/// taps are steered to keep well behind it; this is the wall, not the aim.
const TAP_FLOOR: f32 = 2.0;

/// Delay-line pitch shifter with correlation-aligned jumps (WSOLA in a ring).
///
/// A read tap drifts through the delay line at `1 - ratio` samples per sample.
/// When it runs out of room it jumps by `lag` samples, and `lag` is picked so the
/// waveform at the new spot lines up with the old one; the short crossfade between
/// them then adds instead of cancelling. Formants move with pitch, which is exactly
/// the "chipmunk" colour the Minion and Helium voices want.
pub struct PitchShifter {
    buf: Vec<f32>,
    mask: usize,
    write: usize,
    ratio: f32,
    delay: f32,
    /// Delay of the incoming tap, progress of the crossfade towards it, and its length.
    fade: Option<(f32, usize, usize)>,
    min_delay: f32,
    min_lag: usize,
    max_lag: usize,
    fade_len: usize,
    /// Length of the fades at the current ratio: `fade_len`, or shorter when shifting down.
    fade_span: usize,
    corr_len: usize,
    /// Lag of the previous jump: a good guess at the current pitch period.
    last_lag: usize,
    /// Samples spent waiting for a good enough match before a downward jump.
    wait: u32,
    /// Scratch for `best_lag`: the searched stretch of `buf` unwrapped, and its running energy.
    line: Vec<f32>,
    energy: Vec<f64>,
    /// Raised-cosine crossfade gain for each step of a fade.
    fade_gain: Vec<f32>,
}

impl PitchShifter {
    pub fn new(sample_rate: u32) -> Self {
        let ms = |m: f32| (sample_rate as f32 * m / 1000.0) as usize;
        // The lag range only has to hold one full period of a low voice (80 Hz = 12.5 ms);
        // every extra millisecond here is a millisecond of latency.
        let (min_lag, max_lag, fade_len, corr_len) = (ms(6.0), ms(13.5), ms(5.0), ms(5.0));
        let min_delay = 4.0;
        // Deepest the tap can go: largest lag plus drift during a fade, twice, at two octaves.
        let deepest = min_delay as usize + max_lag + 6 * fade_len;
        let len = (deepest + corr_len + max_lag + 8).next_power_of_two();
        Self {
            buf: vec![0.0; len],
            mask: len - 1,
            write: 0,
            ratio: 1.0,
            delay: min_delay + max_lag as f32 / 2.0,
            fade: None,
            min_delay,
            min_lag,
            max_lag,
            fade_len,
            fade_span: fade_len,
            corr_len,
            last_lag: max_lag,
            wait: 0,
            line: vec![0.0; corr_len + max_lag],
            energy: vec![0.0; corr_len + max_lag + 1],
            fade_gain: (0..fade_len).map(|t| 0.5 - 0.5 * (PI * t as f32 / fade_len as f32).cos()).collect(),
        }
    }

    pub fn set_ratio(&mut self, ratio: f32) {
        self.ratio = ratio.clamp(0.25, 4.0);
        let drift = 1.0 - self.ratio;
        self.fade_span = if drift < 0.0 {
            self.fade_len.min((0.8 * self.min_lag as f32 / -drift) as usize).max(32)
        } else {
            self.fade_len
        };
    }

    /// Records without playing, for a shifter the current voice does not use. Otherwise it
    /// would still hold speech from whenever it last ran, and play a few milliseconds of
    /// that when a voice brings it back.
    #[inline]
    fn listen(&mut self, x: f32) {
        self.buf[self.write] = x;
        self.write = (self.write + 1) & self.mask;
    }

    #[inline]
    fn at(&self, i: isize) -> f32 {
        // Negative indices wrap correctly because the length is a power of two.
        self.buf[i as usize & self.mask]
    }

    /// Lag (at most `longest`) that best lines up the audio behind `from` with the audio
    /// behind `from + sign*lag`, and its normalised correlation in -1..=1.
    fn best_lag(&mut self, from: f32, sign: isize, longest: usize) -> (usize, f32) {
        let longest = longest.clamp(self.min_lag, self.max_lag);
        let n = self.corr_len;
        let base = self.write as isize - from as isize;
        // Unwrap every window the search can touch into one straight run, so the dot
        // products below read contiguous memory and vectorise. Window ends at `x + n`
        // (the audio behind `from`) and at `y(lag) + n`.
        let start = if sign > 0 { base - (longest + n) as isize + 1 } else { base - n as isize + 1 };
        let span = n + longest;
        // A stretch of pure silence scores exactly zero at every lag, and the search below
        // would settle on the shortest one, so it is answered here without the dot products.
        if (0..span).all(|k| self.at(start + k as isize) == 0.0) {
            return (self.min_lag, 0.0);
        }
        let mut sum = 0.0f64;
        self.energy[0] = 0.0;
        for k in 0..span {
            let v = self.buf[(start + k as isize) as usize & self.mask];
            self.line[k] = v;
            sum += (v * v) as f64;
            self.energy[k + 1] = sum;
        }
        let x = if sign > 0 { longest } else { 0 };
        let y = |lag: usize| if sign > 0 { longest - lag } else { lag };
        let (line, energy) = (&self.line[..span], &self.energy[..=span]);
        let xx = (energy[x + n] - energy[x]) as f32 + 1e-9;
        let score = |lag: usize| {
            let y = y(lag);
            let yy = (energy[y + n] - energy[y]) as f32 + 1e-9;
            dot(&line[x..x + n], &line[y..y + n]) / (xx * yy).sqrt()
        };
        // Coarse pass every 2 samples, then refine around the winner.
        let mut best = (self.min_lag, f32::MIN);
        for lag in (self.min_lag..=longest).step_by(2) {
            let s = score(lag);
            if s > best.1 {
                best = (lag, s);
            }
        }
        for lag in [best.0.saturating_sub(1), best.0 + 1] {
            if (self.min_lag..=longest).contains(&lag) {
                let s = score(lag);
                if s > best.1 {
                    best = (lag, s);
                }
            }
        }
        best
    }

    #[inline(always)]
    fn tap(&self, delay: f32) -> f32 {
        // Cubic Hermite read `delay` samples behind the write head.
        let pos = self.write as f32 - delay;
        // floor(pos) without the libm call (floorf is a function call on the baseline x86-64
        // target): truncate, then step down once for a negative fraction.
        let whole = pos as isize;
        let i = whole as f32 - if whole as f32 > pos { 1.0 } else { 0.0 };
        let t = pos - i;
        let i = i as isize;
        let (y0, y1, y2, y3) = (self.at(i - 1), self.at(i), self.at(i + 1), self.at(i + 2));
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + y1
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.buf[self.write] = x;
        let drift = 1.0 - self.ratio;
        let mut y = self.tap(self.delay);
        if let Some((next, t, len)) = self.fade {
            // A shortened fade steps through the same curve faster.
            y += (self.tap(next) - y) * self.fade_gain[t * self.fade_len / len];
            self.fade = if t + 1 >= len {
                self.delay = next;
                None
            } else {
                Some(((next + drift).max(TAP_FLOOR), t + 1, len))
            };
        }
        self.delay += drift;
        // How far a tap may still travel is worked out from the ratio it had when its fade
        // began. Raise the ratio a long way in the middle of a word (a saved voice an octave
        // up, End on the pitch slider, a fast drag) and the fade in flight no longer fits:
        // the tap would pass the newest sample and read the oldest audio in the ring instead,
        // which is heard as a click. Held here it plays the live voice until the fade is over.
        self.delay = self.delay.max(TAP_FLOOR);

        if self.fade.is_none() {
            // Far up the tap races towards the write head: over a full-length fade it
            // covered more than a whole period, the next jump was due before this one
            // ended, and the tap ran off into stale audio (Minion at +12 st, about +20
            // in all). A shorter fade keeps each one inside part of a period.
            let len = self.fade_span;
            let room = len as f32 * drift.abs() + 1.0;
            if drift > 0.0 {
                // Shifting down the tap falls behind. Jump forward as soon as one period
                // (the last lag) fits, if the waveform lines up well; only when the full lag
                // range fits is the best match taken regardless. This keeps shifting down
                // about as cheap in latency as shifting up.
                let reach = self.delay - self.min_delay - room;
                let forced = reach >= self.max_lag as f32;
                if reach >= self.last_lag as f32 {
                    self.wait += 1;
                    if forced || self.wait % 32 == 1 {
                        let (lag, score) = self.best_lag(self.delay, -1, reach as usize);
                        if forced || score > 0.6 {
                            self.last_lag = lag;
                            self.wait = 0;
                            self.fade = Some((self.delay - lag as f32, 0, len));
                        }
                    }
                }
            } else if drift < 0.0 && self.delay < self.min_delay + room {
                let (lag, _) = self.best_lag(self.delay, 1, self.max_lag);
                self.last_lag = lag;
                self.fade = Some((self.delay + lag as f32, 0, len));
            }
        }
        // Kept masked: an ever-growing index would lose precision as f32 after a few minutes.
        self.write = (self.write + 1) & self.mask;
        y
    }
}

/// Makes the calling thread's floating point treat denormal numbers as zero, both as
/// inputs and as results. Every decaying tail ends in them (a reverb ringing out, the gate
/// closing), and the CPU takes a slow path for each one: with the gate closed the
/// heaviest voices cost twice as much as while you talk. Nothing audible lives down there.
pub fn flush_denormals() {
    #[cfg(target_arch = "x86_64")]
    #[allow(deprecated)]
    unsafe {
        use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
        // Bit 15 flushes results to zero, bit 6 reads denormal inputs as zero.
        _mm_setcsr(_mm_getcsr() | 0x8040);
    }
}

/// Dot product in eight independent lanes, which the compiler turns into SIMD; a single
/// running sum would have to be added up in order, one sample at a time.
#[inline(never)]
pub(crate) fn dot(a: &[f32], b: &[f32]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx") {
        // SAFETY: AVX was just checked to be available on this CPU.
        return unsafe { dot_avx(a, b) };
    }
    dot_lanes(a, b)
}

/// The eight lanes of `dot`, compiled for AVX when the caller enables it: one 256-bit
/// register holds all eight, and the adds stay in the same order, so the result is the same.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
unsafe fn dot_avx(a: &[f32], b: &[f32]) -> f32 {
    dot_lanes(a, b)
}

#[inline(always)]
fn dot_lanes(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let (a8, a_rest) = a.as_chunks::<8>();
    let (b8, b_rest) = b.as_chunks::<8>();
    for (x, y) in a8.iter().zip(b8) {
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    let tail: f32 = a_rest.iter().zip(b_rest).map(|(x, y)| x * y).sum();
    acc.iter().sum::<f32>() + tail
}

/// Everything a voice is made of. Zero switches a stage off, so a recipe only names what it uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe {
    /// Pitch shift in semitones; formants move with it (the chipmunk / giant colour)
    /// unless `formant` says otherwise.
    pub pitch: f32,
    /// Timbre as a ratio, apart from the pitch: 1.15 is a smaller throat, 0.85 a bigger
    /// one, and 1.0 keeps the speaker's own while `pitch` moves. Zero leaves the voice to
    /// the plain shifter, where timbre follows pitch.
    pub formant: f32,
    /// Pulls the pitch to the nearest note: 1 any semitone, 2 a major scale, 3 its five-note core.
    pub tune: u32,
    /// Up to two extra pitched copies of the voice, in semitones (0 = unused).
    pub harmony: [f32; 2],
    pub harmony_mix: f32,
    pub vibrato_hz: f32,
    pub vibrato_cents: f32,
    /// Slow random pitch drift: drunk, nervous, mutating.
    pub wobble_hz: f32,
    pub wobble_cents: f32,
    pub ring_hz: f32,
    pub ring_mix: f32,
    /// Replaces the voiced buzz with noise while keeping the vowel shapes.
    pub whisper: f32,
    /// Carrier root of the vocoder in Hz (0 = no vocoder).
    pub vocoder_hz: f32,
    pub vocoder_chord: bool,
    /// Short feedback comb: metallic, tin-can, robotic.
    pub comb_ms: f32,
    pub comb_feedback: f32,
    pub chorus: f32,
    pub flanger_hz: f32,
    pub flanger_mix: f32,
    pub tremolo_hz: f32,
    pub tremolo_depth: f32,
    pub highpass_hz: f32,
    pub lowpass_hz: f32,
    /// One peaking band: its centre in Hz and its boost or cut in dB.
    pub eq_hz: f32,
    pub eq_db: f32,
    /// Boost or cut under 180 Hz, in dB.
    pub bass_db: f32,
    /// Compression ratio above -20 dB (0 = none): 6 is the wall of voice of a film trailer.
    pub squash: f32,
    /// Saturation drive (0 = clean); `hard_clip` squares it off instead.
    pub drive: f32,
    pub hard_clip: bool,
    /// Sample-and-hold rate in Hz and bit depth (0 = clean).
    pub crush_hz: f32,
    pub crush_bits: u32,
    /// Radio static that only plays while you talk.
    pub hiss: f32,
    /// A bad connection: gaps and stutters, 0..=1.
    pub dropout: f32,
    /// Radio keying: a beep as a phrase starts and a burst of static as it ends.
    pub roger: f32,
    pub echo_ms: f32,
    pub echo_feedback: f32,
    pub echo_mix: f32,
    pub reverb_size: f32,
    pub reverb_damp: f32,
    pub reverb_mix: f32,
    /// Make-up gain for recipes that lose or add a lot of level.
    pub gain: f32,
}

impl Recipe {
    pub const DRY: Recipe = Recipe {
        pitch: 0.0,
        formant: 0.0,
        tune: 0,
        harmony: [0.0; 2],
        harmony_mix: 0.0,
        vibrato_hz: 0.0,
        vibrato_cents: 0.0,
        wobble_hz: 0.0,
        wobble_cents: 0.0,
        ring_hz: 0.0,
        ring_mix: 0.0,
        whisper: 0.0,
        vocoder_hz: 0.0,
        vocoder_chord: false,
        comb_ms: 0.0,
        comb_feedback: 0.0,
        chorus: 0.0,
        flanger_hz: 0.0,
        flanger_mix: 0.0,
        tremolo_hz: 0.0,
        tremolo_depth: 0.0,
        highpass_hz: 0.0,
        lowpass_hz: 0.0,
        eq_hz: 0.0,
        eq_db: 0.0,
        bass_db: 0.0,
        squash: 0.0,
        drive: 0.0,
        hard_clip: false,
        crush_hz: 0.0,
        crush_bits: 0,
        hiss: 0.0,
        dropout: 0.0,
        roger: 0.0,
        echo_ms: 0.0,
        echo_feedback: 0.0,
        echo_mix: 0.0,
        reverb_size: 0.0,
        reverb_damp: 0.0,
        reverb_mix: 0.0,
        gain: 1.0,
    };
}

/// The note of `scale` nearest to `note`, both as MIDI numbers with fractions in between.
fn snap(note: f32, scale: u32) -> f32 {
    // One bit a semitone, C first: C D E F G A B, and C D E G A.
    let allowed: u16 = match scale {
        2 => 0b1010_1011_0101,
        3 => 0b0010_1001_0101,
        _ => 0xfff,
    };
    let near = note.round();
    let mut best = f32::MAX;
    for step in [0.0, -1.0, 1.0, -2.0, 2.0] {
        let n = near + step;
        if allowed >> (n as i32).rem_euclid(12) & 1 == 1 && (n - note).abs() < (best - note).abs() {
            best = n;
        }
    }
    best
}

/// Length of each half of the dip between two voices.
const FADE_MS: u32 = 5;

/// Where the passthrough's soft limit starts: a sample below it leaves unchanged.
const PASSTHROUGH_KNEE: f32 = 0.99;

/// A tuned voice takes a new bend this often, wherever the driver cuts the stream.
const BEND_MS: u32 = 10;

/// Runs one recipe. Every stage is allocated up front, so switching voices in the audio
/// thread never allocates; stages a recipe does not use cost nothing.
pub struct Voice {
    sample_rate: f32,
    recipe: Recipe,
    /// The recipe asked for; it takes over once the current one has faded out.
    next: Recipe,
    /// Output level in samples of fade, 0..=fade.
    level: u32,
    /// `FADE_MS` in samples.
    fade: u32,
    tone: f32,
    /// The tone asked for; one that takes the pitch shifter in or out of use waits for a fade too.
    next_tone: f32,
    volume: f32,
    /// The output level as it is now: it follows `volume` with a 10 ms time constant, so a knob
    /// turned while sound plays moves the level without a jump in the waveform.
    gain_now: f32,
    gain_ramp: f32,
    /// `tanh` of the recipe's drive, floored, which the saturator divides by on every sample.
    drive_norm: f32,
    /// The recipe's reverb damping, a factor per sample at 48 kHz, as the one for this rate.
    damp: f32,
    shifters: [PitchShifter; 3],
    former: FormantShifter,
    /// How far `tune` last moved the pitch to reach a note; held while nobody speaks.
    bend: f32,
    /// Samples since `bend` was last taken, 0..bend_every.
    since_bend: u32,
    /// `BEND_MS` in samples.
    bend_every: u32,
    vibrato: Lfo,
    wobble: Wander,
    ring: Lfo,
    tremolo: Lfo,
    noise: Noise,
    vocoder: Vocoder,
    comb: Delay,
    chorus: Modulated,
    flanger: Modulated,
    highpass: Biquad,
    lowpass: Biquad,
    eq: Biquad,
    bass: Biquad,
    squash: Compressor,
    crusher: Crusher,
    talk: Talk,
    dropout: Dropout,
    roger: Roger,
    echo: Echo,
    reverb: Reverb,
}

impl Voice {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate as f32;
        let fade = (sample_rate * FADE_MS / 1000).max(1);
        Self {
            sample_rate: sr,
            recipe: Recipe::DRY,
            next: Recipe::DRY,
            level: fade,
            fade,
            tone: 0.0,
            next_tone: 0.0,
            volume: 1.0,
            gain_now: 1.0,
            gain_ramp: 1.0 - (-1.0 / (0.01 * sr)).exp(),
            drive_norm: 1e-3,
            damp: 0.0,
            shifters: std::array::from_fn(|_| PitchShifter::new(sample_rate)),
            former: FormantShifter::new(sample_rate),
            bend: 1.0,
            since_bend: 0,
            bend_every: (sample_rate * BEND_MS / 1000).max(1),
            vibrato: Lfo::default(),
            wobble: Wander::default(),
            ring: Lfo::default(),
            tremolo: Lfo::default(),
            noise: Noise::default(),
            vocoder: Vocoder::new(sr),
            comb: Delay::new((sr * 0.03) as usize),
            chorus: Modulated::new(sr),
            flanger: Modulated::new(sr),
            highpass: Biquad::default(),
            lowpass: Biquad::default(),
            eq: Biquad::default(),
            bass: Biquad::default(),
            squash: Compressor::new(sr),
            crusher: Crusher::default(),
            talk: Talk::new(sr),
            dropout: Dropout::new(sr),
            roger: Roger::new(sr),
            echo: Echo::new(sr),
            reverb: Reverb::new(sr),
        }
    }

    /// `tone` moves any voice up or down in semitones; `volume` is the output level.
    pub fn set(&mut self, recipe: &Recipe, tone: f32, volume: f32) {
        self.next = *recipe;
        self.next_tone = tone;
        self.volume = volume;
    }

    /// Swaps in the next recipe and tone; called at the bottom of a fade, where nothing is heard.
    fn switch(&mut self) {
        let new = self.next;
        self.recipe = new;
        self.drive_norm = new.drive.tanh().max(1e-3);
        self.tone = self.next_tone;
        let sr = self.sample_rate;
        self.damp = new.reverb_damp.powf(48_000.0 / sr);
        if new.highpass_hz > 0.0 {
            self.highpass = Biquad::new(Shape::High, sr, new.highpass_hz, 0.707);
        }
        if new.lowpass_hz > 0.0 {
            self.lowpass = Biquad::new(Shape::Low, sr, new.lowpass_hz, 0.707);
        }
        if new.eq_db != 0.0 {
            self.eq = Biquad::peak(sr, new.eq_hz, 1.0, new.eq_db);
        }
        if new.bass_db != 0.0 {
            self.bass = Biquad::low_shelf(sr, 180.0, new.bass_db);
        }
        self.bend = 1.0;
        self.since_bend = 0;
        // Tails of the previous voice would ring on into the new one.
        self.vocoder.clear();
        self.comb.clear();
        self.chorus.clear();
        self.flanger.clear();
        self.squash.clear();
        self.crusher.clear();
        self.talk.clear();
        self.dropout.clear();
        self.roger.clear();
        self.echo.clear();
        self.reverb.clear();
    }

    fn shifting(&self) -> bool {
        self.shifts(self.tone)
    }

    /// Whether the current recipe would go through the pitch shifter at `tone`.
    fn shifts(&self, tone: f32) -> bool {
        let r = &self.recipe;
        (r.pitch + tone).abs() > 0.01 || r.vibrato_cents > 0.0 || r.wobble_cents > 0.0 || self.formed()
    }

    /// Whether the current recipe moves pitch and timbre apart, which the plain shifter cannot.
    fn formed(&self) -> bool {
        self.recipe.formant > 0.0 || self.recipe.tune > 0
    }

    /// How much further a voice shifted by `shift` has to move to land on a note of `scale`.
    fn bend(&mut self, shift: f32, scale: u32) -> f32 {
        if self.former.voiced() {
            let hz = self.sample_rate / self.former.period() * shift;
            let note = 12.0 * (hz / 440.0).log2() + 69.0;
            self.bend = ratio(snap(note, scale) - note);
        }
        self.bend
    }

    /// How far behind the input the output currently is, in samples.
    pub fn delay(&self) -> f32 {
        match (self.shifting(), self.formed()) {
            (false, _) => 0.0,
            (true, false) => self.shifters[0].delay,
            (true, true) => self.former.delay(),
        }
    }

    /// Changing voice dips the output for `FADE_MS` and comes back up over as long, so
    /// the jump between two voices, or into a cleared echo, is never heard as a click. A tone
    /// that takes the pitch shifter in or out of use is such a jump too: the shifter plays a
    /// few milliseconds behind the microphone. Any other tone only bends the pitch, at once.
    pub fn process(&mut self, block: &mut [f32]) {
        let mut start = 0;
        while start < block.len() {
            let changing = self.next != self.recipe || self.shifts(self.next_tone) != self.shifting();
            if changing && self.level == 0 {
                self.switch();
                continue;
            }
            if !changing {
                self.tone = self.next_tone;
            }
            // Up to the bottom of the dip, so the switch lands on a sample boundary.
            let mut end = if changing { block.len().min(start + self.level as usize) } else { block.len() };
            if self.recipe.tune > 0 {
                // And up to where the next bend is due, so it falls on the same sample at any block size.
                end = end.min(start + (self.bend_every - self.since_bend) as usize);
            }
            let part = &mut block[start..end];
            self.run(part);
            if changing || self.level < self.fade {
                for s in part {
                    self.level = if changing { self.level - 1 } else { (self.level + 1).min(self.fade) };
                    *s *= self.level as f32 / self.fade as f32;
                }
            }
            start = end;
        }
    }

    fn run(&mut self, block: &mut [f32]) {
        let r = self.recipe;
        let sr = self.sample_rate;
        if r == Recipe::DRY && self.tone == 0.0 {
            // The passthrough is the one path with no soft limit of its own, so its output is
            // eased above 0.99, as the voices' tanh eases theirs. Below that it is the input times
            // the level, so the curve is the same at every volume and nothing switches at 100 %.
            for s in block.iter_mut() {
                self.shifters.iter_mut().for_each(|p| p.listen(*s));
                self.former.listen(*s);
                self.gain_now += (self.volume - self.gain_now) * self.gain_ramp;
                *s = limit_at(*s * self.gain_now, PASSTHROUGH_KNEE);
            }
            return;
        }
        let shifting = self.shifting();
        let modulated = r.vibrato_cents > 0.0 || r.wobble_cents > 0.0;
        let formed = self.formed();
        let timbre = if r.formant > 0.0 { r.formant } else { 1.0 };
        let bend = match (r.tune, self.since_bend) {
            (0, _) => 1.0,
            (scale, 0) => self.bend(ratio(r.pitch + self.tone), scale),
            _ => self.bend,
        };
        let own = ratio(r.pitch + self.tone) * bend;
        self.shifters[0].set_ratio(own);
        self.former.set(own, timbre);
        for (k, semis) in r.harmony.iter().enumerate() {
            self.shifters[k + 1].set_ratio(ratio(semis + self.tone) * bend);
        }
        let harmonies = r.harmony.iter().filter(|s| **s != 0.0).count();

        for s in block.iter_mut() {
            let dry = *s;
            let mut x = dry;
            if shifting {
                if modulated {
                    let cents = self.vibrato.next(r.vibrato_hz, sr) * r.vibrato_cents
                        + self.wobble.next(r.wobble_hz, sr) * r.wobble_cents;
                    let bent = ratio(r.pitch + self.tone + cents / 100.0) * bend;
                    self.shifters[0].set_ratio(bent);
                    self.former.set(bent, timbre);
                }
                if formed {
                    self.shifters[0].listen(dry);
                    x = self.former.process(dry);
                } else {
                    self.former.listen(dry);
                    x = self.shifters[0].process(dry);
                }
            } else {
                self.shifters[0].listen(dry);
                self.former.listen(dry);
            }
            let mut h = 0.0;
            for k in 0..2 {
                if r.harmony[k] != 0.0 {
                    h += self.shifters[k + 1].process(dry);
                } else {
                    self.shifters[k + 1].listen(dry);
                }
            }
            if harmonies > 0 {
                x = x * (1.0 - r.harmony_mix) + h / harmonies as f32 * r.harmony_mix;
            }
            if r.ring_mix > 0.0 {
                x = x * (1.0 - r.ring_mix) + x * self.ring.next(r.ring_hz, sr) * r.ring_mix * 1.4;
            }
            if r.whisper > 0.0 {
                x = x * (1.0 - r.whisper) + x * self.noise.next() * 1.7 * r.whisper;
            }
            if r.vocoder_hz > 0.0 {
                // A tuned voice plays the synth itself: its note is the one being sung.
                let note = if r.tune > 0 { sr / self.former.period() * own } else { r.vocoder_hz };
                x = self.vocoder.process(x, note, r.vocoder_chord);
            }
            if r.comb_ms > 0.0 {
                let y = x + self.comb.read(r.comb_ms * sr / 1000.0 - 1.0) * r.comb_feedback;
                self.comb.push(y);
                x = y * (1.0 - r.comb_feedback * 0.5);
            }
            if r.chorus > 0.0 {
                x = x * (1.0 - r.chorus * 0.5) + self.chorus.chorus(x) * r.chorus;
            }
            if r.flanger_mix > 0.0 {
                x = x * (1.0 - r.flanger_mix * 0.5) + self.flanger.flanger(x, r.flanger_hz) * r.flanger_mix * 0.6;
            }
            if r.tremolo_depth > 0.0 {
                x *= 1.0 - r.tremolo_depth * (0.5 + 0.5 * self.tremolo.next(r.tremolo_hz, sr));
            }
            if r.highpass_hz > 0.0 {
                x = self.highpass.process(x);
            }
            if r.lowpass_hz > 0.0 {
                x = self.lowpass.process(x);
            }
            if r.eq_db != 0.0 {
                x = self.eq.process(x);
            }
            if r.bass_db != 0.0 {
                x = self.bass.process(x);
            }
            if r.squash > 0.0 {
                x = self.squash.process(x, 0.1, r.squash);
            }
            if r.drive > 0.0 {
                x = if r.hard_clip {
                    (x * r.drive).clamp(-0.6, 0.6)
                } else {
                    (x * r.drive).tanh() / self.drive_norm * 0.8
                };
            }
            if r.crush_bits > 0 {
                x = self.crusher.process(x, r.crush_hz, r.crush_bits, sr);
            }
            if r.hiss > 0.0 {
                let talking = self.talk.next(dry);
                x += self.noise.next() * r.hiss * (talking * 4.0).min(1.0);
            }
            if r.dropout > 0.0 {
                x = self.dropout.process(x, r.dropout);
            }
            if r.roger > 0.0 {
                x = self.roger.process(dry, x, r.roger);
            }
            if r.echo_mix > 0.0 {
                x += self.echo.process(x, r.echo_ms, r.echo_feedback) * r.echo_mix;
            }
            if r.reverb_mix > 0.0 {
                x = x * (1.0 - r.reverb_mix * 0.3)
                    + self.reverb.process(x, r.reverb_size, self.damp) * r.reverb_mix * 2.0;
            }
            self.gain_now += (self.volume - self.gain_now) * self.gain_ramp;
            // Soft limit so a loud scream never clips hard in voice chat.
            *s = (x * r.gain * self.gain_now).tanh();
        }
        if r.tune > 0 {
            self.since_bend = (self.since_bend + block.len() as u32) % self.bend_every;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_moves_even_a_dry_voice() {
        let mut v = Voice::new(SR);
        v.set(&Recipe::DRY, 12.0, 1.0);
        let mut x = sine(220.0, 1.0);
        v.process(&mut x);
        // The soft limiter squashes the sine a little, so look at the dominant frequency only.
        let f = dominant_freq(&x[SR as usize / 4..]);
        assert!((f - 440.0).abs() <= 4.0, "got {f}");
    }

    /// A buzzy vowel with a gliding pitch and syllables, closer to speech than a sine.
    fn speech(secs: f32) -> Vec<f32> {
        let mut phase = 0.0f32;
        (0..(SR as f32 * secs) as usize)
            .map(|i| {
                let t = i as f32 / SR as f32;
                phase += (120.0 + 30.0 * (t * 1.3).sin()) / SR as f32;
                let syllables = (0.5 + 0.5 * (t * 2.0 * PI * 3.0).sin()).powi(2);
                (1..12).map(|h| (phase * h as f32 * 2.0 * PI).sin() / h as f32).sum::<f32>() * 0.15 * syllables
            })
            .collect()
    }

    /// A stage the other voice does not use stands still meanwhile; whatever it still held
    /// of the last phrase used to play when its voice came back, into a quiet microphone.
    #[test]
    fn a_voice_picked_again_in_silence_is_silent() {
        const D: Recipe = Recipe::DRY;
        let stages = [
            ("vocoder", Recipe { vocoder_hz: 110.0, gain: 1.4, ..D }),
            ("chord", Recipe { vocoder_hz: 220.0, vocoder_chord: true, ..D }),
            ("hiss", Recipe { hiss: 0.04, ..D }),
            ("crusher", Recipe { crush_hz: 8000.0, crush_bits: 8, ..D }),
            ("echo", Recipe { echo_ms: 380.0, echo_feedback: 0.28, echo_mix: 0.5, ..D }),
            ("comb", Recipe { comb_ms: 6.0, comb_feedback: 0.55, ..D }),
            ("chorus", Recipe { chorus: 0.5, ..D }),
            ("flanger", Recipe { flanger_hz: 0.25, flanger_mix: 0.9, ..D }),
            ("filters", Recipe { highpass_hz: 450.0, lowpass_hz: 2800.0, drive: 4.0, ..D }),
            ("reverb", Recipe { reverb_size: 0.95, reverb_damp: 0.45, reverb_mix: 0.5, ..D }),
            ("pitch", Recipe { pitch: -6.0, harmony: [-12.0, 7.0], harmony_mix: 0.5, ..D }),
        ];
        // The other voice is picked in the middle of a word, and then the speaker stops.
        let (mut word, cut) = (speech(1.0), SR as usize * 3 / 4);
        word.resize(SR as usize * 6, 0.0);
        for (name, recipe) in stages {
            let mut v = Voice::new(SR);
            let mut x = word.clone();
            v.set(&recipe, 0.0, 1.0);
            v.process(&mut x[..cut]);
            v.set(&D, 0.0, 1.0);
            v.process(&mut x[cut..]);
            v.set(&recipe, 0.0, 1.0);
            let mut back = vec![0.0; SR as usize];
            v.process(&mut back);
            let peak = back.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak < 1e-6, "{name} plays {peak} of what it held");
        }
    }

    /// The tone slider and the on/off switch can keep the recipe and still take the pitch
    /// shifter in or out of use, between the microphone and a tap 7 ms behind it. Each used
    /// to step by two to nine times what either side does alone.
    #[test]
    fn a_tone_that_starts_or_stops_the_shifter_does_not_click() {
        const D: Recipe = Recipe::DRY;
        let radio = Recipe { highpass_hz: 450.0, lowpass_hz: 2800.0, drive: 4.0, gain: 1.2, ..D };
        let cave = Recipe { reverb_size: 0.95, reverb_damp: 0.45, reverb_mix: 0.5, ..D };
        let minion = Recipe { pitch: 8.0, ..D };
        let input = speech(2.0);
        let run = |pick: &dyn Fn(usize) -> (Recipe, f32)| {
            let mut v = Voice::new(SR);
            let mut out = input.clone();
            for (b, chunk) in out.chunks_mut(144).enumerate() {
                let (recipe, tone) = pick(b);
                v.set(&recipe, tone, 1.0);
                v.process(chunk);
            }
            out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
        };
        // The last two are the effect turned off, which also puts the tone back to 0.
        let pairs = [
            ((radio, 0.0), (radio, 1.0)),
            ((cave, 0.0), (cave, -1.0)),
            ((minion, 0.0), (minion, -8.0)),
            ((cave, 3.0), (D, 0.0)),
            ((D, 3.0), (D, 0.0)),
        ];
        for (i, (a, b)) in pairs.into_iter().enumerate() {
            let steady = run(&|_| a).max(run(&|_| b));
            let toggling = run(&|k| if k / 12 % 2 == 0 { a } else { b });
            assert!(toggling <= steady * 1.25, "pair {i} steps {toggling}, either side alone {steady}");
        }
    }

    /// A glide under Autotune's scale keeps asking for another bend, so each one taken shows.
    #[test]
    fn a_tuned_voice_takes_a_bend_every_10_ms_at_every_rate() {
        for rate in [8_000, 44_100, 48_000, 96_000] {
            let mut v = Voice::new(rate);
            v.set(&Recipe { tune: 1, ..Recipe::DRY }, 0.0, 1.0);
            let (mut phase, mut bends, mut taken) = (0.0f32, 0, 1.0);
            for i in 0..rate {
                phase += (120.0 + 60.0 * i as f32 / rate as f32) / rate as f32;
                let mut x = [(1..6).map(|h| (phase * h as f32 * 2.0 * PI).sin() / h as f32).sum::<f32>() * 0.2];
                v.process(&mut x);
                if v.bend != taken {
                    (bends, taken) = (bends + 1, v.bend);
                }
            }
            assert!((80..=100).contains(&bends), "{bends} bends a second at {rate} Hz");
        }
    }

    #[test]
    fn dry_voice_without_tone_is_bit_exact() {
        let mut v = Voice::new(SR);
        v.set(&Recipe::DRY, 0.0, 1.0);
        let input = sine(330.0, 0.1);
        let mut x = input.clone();
        v.process(&mut x);
        assert_eq!(x, input);
    }

    /// The audio driver hands over packets of whatever size it likes, so the same voice must
    /// come out the same however the stream is cut up.
    #[test]
    fn block_size_does_not_change_the_output() {
        let input = speech(1.0);
        let recipes = [
            Recipe::DRY,
            Recipe { pitch: 7.0, ..Recipe::DRY },
            Recipe { pitch: -5.0, formant: 1.2, echo_ms: 180.0, echo_feedback: 0.3, echo_mix: 0.3, ..Recipe::DRY },
            Recipe {
                pitch: 3.0,
                harmony: [-4.0, 7.0],
                harmony_mix: 0.5,
                reverb_size: 0.4,
                reverb_damp: 0.5,
                reverb_mix: 0.2,
                ..Recipe::DRY
            },
        ];
        let render = |recipe: &Recipe, block: usize| {
            let mut v = Voice::new(SR);
            v.set(recipe, 0.0, 1.0);
            let mut out = input.clone();
            for part in out.chunks_mut(block) {
                v.process(part);
            }
            out
        };
        for recipe in &recipes {
            let whole = render(recipe, input.len());
            for block in [1, 7, 64, 480, 1000] {
                assert!(render(recipe, block) == whole, "pitch {} with blocks of {block}", recipe.pitch);
            }
        }
    }

    const SR: u32 = 48_000;

    fn sine(freq: f32, secs: f32) -> Vec<f32> {
        (0..(SR as f32 * secs) as usize).map(|i| (2.0 * PI * freq * i as f32 / SR as f32).sin() * 0.5).collect()
    }

    /// Dominant frequency via a coarse DFT scan; good to ~1 Hz, plenty for a ratio check.
    fn dominant_freq(x: &[f32]) -> f32 {
        let (mut best, mut best_f) = (0.0, 0.0);
        let mut f = 50.0;
        while f < 2000.0 {
            let w = 2.0 * PI * f / SR as f32;
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, s) in x.iter().enumerate() {
                let (sn, cs) = (w * i as f32).sin_cos();
                re += s * cs;
                im += s * sn;
            }
            let m = re * re + im * im;
            if m > best {
                best = m;
                best_f = f;
            }
            f += 1.0;
        }
        best_f
    }

    fn shifted(freq: f32, semis: f32) -> f32 {
        let mut p = PitchShifter::new(SR);
        p.set_ratio(2f32.powf(semis / 12.0));
        let out: Vec<f32> = sine(freq, 1.0).into_iter().map(|s| p.process(s)).collect();
        dominant_freq(&out[SR as usize / 4..])
    }

    /// The same octave at the device rates WASAPI hands out, not only the 48 kHz above.
    #[test]
    fn shifts_up_an_octave_at_every_device_rate() {
        for rate in [44_100u32, 96_000, 192_000] {
            let mut p = PitchShifter::new(rate);
            p.set_ratio(2.0);
            let input: Vec<f32> =
                (0..rate as usize).map(|i| (2.0 * PI * 220.0 * i as f32 / rate as f32).sin() * 0.5).collect();
            let out: Vec<f32> = input.iter().map(|&s| p.process(s)).collect();
            let tail = &out[rate as usize / 4..];
            let (mut best, mut best_f) = (0.0f32, 0.0f32);
            for f in (400..=480).step_by(2) {
                let w = 2.0 * PI * f as f32 / rate as f32;
                let (mut re, mut im) = (0.0f32, 0.0f32);
                for (i, s) in tail.iter().enumerate() {
                    let (sn, cs) = (w * i as f32).sin_cos();
                    re += s * cs;
                    im += s * sn;
                }
                if re * re + im * im > best {
                    best = re * re + im * im;
                    best_f = f as f32;
                }
            }
            assert!((best_f - 440.0).abs() <= 4.0, "{rate} Hz: got {best_f}");
        }
    }

    #[test]
    fn shifts_up_an_octave() {
        let f = shifted(220.0, 12.0);
        assert!((f - 440.0).abs() <= 4.0, "got {f}");
    }

    #[test]
    fn shifts_minion_interval() {
        let f = shifted(200.0, 8.0);
        assert!((f - 200.0 * 2f32.powf(8.0 / 12.0)).abs() <= 4.0, "got {f}");
    }

    #[test]
    fn shifts_down() {
        let f = shifted(300.0, -6.0);
        assert!((f - 300.0 * 2f32.powf(-0.5)).abs() <= 4.0, "got {f}");
    }

    /// The AVX build must give the same bits as the plain lanes, or the lag search would pick
    /// different lags on a machine with AVX.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn avx_dot_gives_the_same_bits_as_the_plain_lanes() {
        if !std::arch::is_x86_feature_detected!("avx") {
            return;
        }
        let a: Vec<f32> = (0..241).map(|i| (i as f32 * 0.37).sin() * 0.9).collect();
        let b: Vec<f32> = (0..241).map(|i| (i as f32 * 1.13).cos() * 0.7).collect();
        for n in [0, 1, 7, 8, 9, 16, 100, 240, 241] {
            let fast = unsafe { dot_avx(&a[..n], &b[..n]) };
            assert_eq!(fast.to_bits(), dot_lanes(&a[..n], &b[..n]).to_bits(), "length {n}");
        }
    }

    #[test]
    fn best_lag_matches_the_plain_search() {
        // The straightforward version: score every lag sample by sample through the ring.
        fn plain(p: &PitchShifter, from: f32, sign: isize, longest: usize) -> (usize, f32) {
            let longest = longest.clamp(p.min_lag, p.max_lag);
            let base = p.write as isize - from as isize;
            let score = |lag: usize| {
                let other = base - sign * lag as isize;
                let (mut xy, mut xx, mut yy) = (0.0f32, 1e-9f32, 1e-9f32);
                for j in 0..p.corr_len as isize {
                    let (a, b) = (p.at(base - j), p.at(other - j));
                    xy += a * b;
                    xx += a * a;
                    yy += b * b;
                }
                xy / (xx * yy).sqrt()
            };
            let mut best = (p.min_lag, f32::MIN);
            for lag in (p.min_lag..=longest).step_by(2) {
                let s = score(lag);
                if s > best.1 {
                    best = (lag, s);
                }
            }
            for lag in [best.0.saturating_sub(1), best.0 + 1] {
                if (p.min_lag..=longest).contains(&lag) && score(lag) > best.1 {
                    best = (lag, score(lag));
                }
            }
            best
        }
        let mut p = PitchShifter::new(SR);
        let (low, high) = (speech(0.5), sine(611.0, 0.5));
        // Run past the end of the ring so the windows wrap around it.
        for (a, b) in low.iter().zip(&high) {
            p.listen(a + 0.2 * b);
        }
        for (from, sign, longest) in [(10.0, 1, 1000), (700.0, -1, 650), (300.0, -1, 400), (0.0, 1, 500)] {
            let (lag, score) = p.best_lag(from, sign, longest);
            let (want, best) = plain(&p, from, sign, longest);
            assert!(lag == want && (score - best).abs() < 1e-4, "{lag} {score} vs {want} {best}");
        }
    }

    /// Silence has no waveform to line up, so every lag scores zero and the shortest one wins.
    #[test]
    fn best_lag_of_silence_is_the_shortest_lag_with_no_score() {
        let mut p = PitchShifter::new(SR);
        for _ in 0..SR as usize / 10 {
            p.listen(0.0);
        }
        for (from, sign, longest) in [(10.0, 1, 1000), (700.0, -1, 650), (0.0, 1, 500)] {
            assert_eq!(p.best_lag(from, sign, longest), (p.min_lag, 0.0));
        }
    }

    /// Minion with the tone slider at the top is +20 st. With full-length fades the tap
    /// outran the write head there and nine tenths of the output was off the harmonics.
    #[test]
    fn very_high_shifts_stay_on_the_voice() {
        let f0 = 130.0f32;
        let input: Vec<f32> = (0..SR as usize * 2)
            .map(|i| {
                (1..10).map(|h| (i as f32 * f0 * h as f32 * 2.0 * PI / SR as f32).sin() / h as f32).sum::<f32>() * 0.2
            })
            .collect();
        for semis in [19.0f32, 20.0, 24.0] {
            let r = 2f32.powf(semis / 12.0);
            let mut p = PitchShifter::new(SR);
            p.set_ratio(r);
            let mut out = Vec::new();
            for s in &input {
                out.push(p.process(*s));
                assert!(p.delay >= p.min_delay - 1.0, "{semis:+} st: tap at {} samples", p.delay);
            }
            let x = &out[SR as usize..];
            let total: f32 = x.iter().map(|v| v * v).sum();
            let mut harmonics = 0.0f32;
            let mut k = 1.0;
            while f0 * r * k < 20_000.0 {
                let w = 2.0 * PI * f0 * r * k / SR as f32;
                let (mut re, mut im) = (0.0f32, 0.0f32);
                for (i, s) in x.iter().enumerate() {
                    let (sn, cs) = (w * i as f32).sin_cos();
                    re += s * cs;
                    im += s * sn;
                }
                harmonics += 2.0 * (re * re + im * im) / x.len() as f32;
                k += 1.0;
            }
            let off = 1.0 - harmonics / total;
            assert!(off < 0.5, "{semis:+} st: {:.0} % off the harmonics", off * 100.0);
        }
    }

    /// A pitch raised a long way in the middle of a word: a saved voice with the same recipe
    /// an octave up, a double click or End on the pitch slider, a fast drag. The ratio changes
    /// between two blocks while the tap is wherever it happens to be, and the output must not
    /// step any harder than the voice itself does at either pitch.
    #[test]
    fn a_large_jump_up_in_pitch_does_not_click() {
        let f0 = 130.0f32;
        let input: Vec<f32> = (0..SR as usize)
            .map(|i| {
                (1..8).map(|h| (i as f32 * f0 * h as f32 * 2.0 * PI / SR as f32).sin() / h as f32).sum::<f32>() * 0.2
            })
            .collect();
        let steepest = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        let play = |semis: f32, x: &[f32], p: &mut PitchShifter| {
            p.set_ratio(2f32.powf(semis / 12.0));
            x.iter().map(|s| p.process(*s)).collect::<Vec<f32>>()
        };
        for (from, to) in [(1.0f32, 12.0f32), (-1.0, 12.0), (5.0, 19.0)] {
            // The steepest step either pitch makes on its own, with nothing changing.
            let steady = [from, to]
                .map(|semis| steepest(&play(semis, &input, &mut PitchShifter::new(SR))[SR as usize / 4..]))
                .into_iter()
                .fold(0.0f32, f32::max);
            // Changes all over the tap's own sawtooth, which is a few hundred samples long.
            for moment in 0..40 {
                let at = SR as usize / 4 + moment * 149;
                let mut p = PitchShifter::new(SR);
                let mut out = play(from, &input[..at], &mut p);
                out.extend(play(to, &input[at..at + 2400], &mut p));
                assert!(p.delay >= TAP_FLOOR, "{from:+} to {to:+} st: the tap reached {}", p.delay);
                let step = steepest(&out[at - 1..]);
                assert!(step <= steady * 1.5, "{from:+} to {to:+} st at frame {at}: step {step}, steady {steady}");
            }
        }
    }

    #[test]
    fn unity_ratio_is_a_short_delay() {
        let mut p = PitchShifter::new(SR);
        let input = sine(440.0, 0.5);
        let out: Vec<f32> = input.iter().map(|s| p.process(*s)).collect();
        let peak = out[SR as usize / 10..].iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((peak - 0.5).abs() < 0.02, "peak {peak}");
    }

    /// Amplitude of the `hz` component of `x`, which must hold a whole number of its cycles.
    fn amplitude_at(x: &[f32], hz: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * hz / SR as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, s) in x.iter().enumerate() {
            let (sn, cs) = (w * i as f64).sin_cos();
            re += *s as f64 * cs;
            im += *s as f64 * sn;
        }
        2.0 * (re * re + im * im).sqrt() / x.len() as f64
    }

    /// A 440 Hz sine up twelve semitones: the spectrum of one second after the shifter has
    /// settled peaks at 880 Hz to within a bin (1 Hz for a one-second window).
    #[test]
    fn a_440_hz_sine_up_an_octave_peaks_at_880_within_one_bin() {
        let mut p = PitchShifter::new(SR);
        p.set_ratio(2.0);
        let out: Vec<f32> = sine(440.0, 2.0).into_iter().map(|s| p.process(s)).collect();
        let window = &out[SR as usize / 4..SR as usize / 4 + SR as usize];
        let (mut best, mut best_f) = (0.0, 0.0);
        for k in 1600..=1920 {
            let f = k as f64 / 2.0;
            let a = amplitude_at(window, f);
            if a > best {
                (best, best_f) = (a, f);
            }
        }
        assert!((best_f - 880.0).abs() <= 1.0, "peak at {best_f} Hz");
    }

    /// Ring modulation multiplies by a sine: a 1 kHz tone through a 100 Hz carrier leaves at
    /// 900 Hz and 1100 Hz, half the carrier product each, and nothing at 1 kHz.
    #[test]
    fn ring_modulator_makes_sidebands_at_the_sum_and_difference() {
        let mut v = Voice::new(SR);
        v.set(&Recipe { ring_hz: 100.0, ring_mix: 1.0, ..Recipe::DRY }, 0.0, 1.0);
        let mut x: Vec<f32> = (0..2 * SR as usize)
            .map(|i| ((2.0 * std::f64::consts::PI * 1000.0 * i as f64 / SR as f64).sin() * 0.1) as f32)
            .collect();
        v.process(&mut x);
        let window = &x[SR as usize / 10..SR as usize / 10 + SR as usize];
        let want = 0.1 * 1.4 * 0.5;
        for hz in [900.0, 1100.0] {
            let a = amplitude_at(window, hz);
            assert!((a - want).abs() < 0.01 * want, "{hz} Hz sideband at {a}, want {want}");
        }
        let carrier = amplitude_at(window, 1000.0);
        assert!(carrier < 0.01 * want, "1 kHz leaks at {carrier}");
    }
}

#[cfg(test)]
mod latency {
    use super::*;

    /// The shifter's own delay is the part of the voice latency we control; keep it small
    /// in both directions. Prints the numbers with `--nocapture`.
    #[test]
    fn pitch_shift_delay_stays_under_10_ms() {
        let sr = 48_000u32;
        // A rough voice: 120 Hz buzz with harmonics.
        let input: Vec<f32> = (0..sr as usize * 2)
            .map(|i| {
                (1..8)
                    .map(|h| (i as f32 * 120.0 * h as f32 * std::f32::consts::TAU / sr as f32).sin() / h as f32)
                    .sum::<f32>()
                    * 0.2
            })
            .collect();
        for semis in [-12.0f32, -6.0, -3.0, 3.0, 8.0, 12.0] {
            let mut p = PitchShifter::new(sr);
            p.set_ratio(2f32.powf(semis / 12.0));
            let mut sum = 0.0f64;
            for (i, s) in input.iter().enumerate() {
                p.process(*s);
                if i > sr as usize / 2 {
                    sum += p.delay as f64;
                }
            }
            let avg = sum / (input.len() - sr as usize / 2 - 1) as f64 / sr as f64 * 1000.0;
            println!("{semis:+} st: average delay {avg:.2} ms");
            assert!(avg < 10.0, "{semis:+} st: {avg:.2} ms");
        }
    }
}
