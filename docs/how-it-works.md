# How Goby works

Measured numbers first, then the audio path, the pitch shifter, the window and the routing.

## Numbers

Release build on Windows 11 with a USB microphone (fifine) and VB-Cable:

| | |
|---|---|
| Executable | 385 KB (394,240 bytes), icons, installer, tray and updates included |
| Dependencies | `windows`, `windows-core`, `windows-numerics` (Microsoft's own bindings) |
| CPU, idle window | 0.16 % of one core |
| CPU, behind a fullscreen game | the window stops drawing; only the audio threads run |
| DSP cost, Minion / heaviest voice | 0.09 % / 0.35 % of one core |
| The same with the noise gate closed | 0.12 % / 0.67 % of one core |
| Mic to cable, Minion | 28 ms on average; 17 ms with *Low latency* (11 to 27 ms) |
| Underruns in 30 s | 0 |

Where the 17 ms go (measured): 3 ms for the microphone's packet, 4.7 ms for the pitch
shifter to splice periods of your voice, and 9.3 ms of cushion between the microphone's
clock and the cable's plus the cable's own 2.67 ms periods. In shared mode the same USB
microphone only delivers 10 ms packets, which is what *Low latency* buys back by taking
it in exclusive mode (falling back to shared if Windows or the device refuses). The price
is that every other program loses that microphone meanwhile, so it is off by default.
Voices without a pitch shift skip the 4.7 ms.

Reproduce with:

```
cargo test --release realtime_factor -- --ignored --nocapture   # DSP cost per voice
cargo test --release gated_cost -- --ignored --nocapture        # the same between phrases
cargo test --release live_latency -- --ignored --nocapture      # needs a mic and VB-Cable
cargo test --release engine_periods -- --ignored --nocapture    # what each device supports
```

### Size, and why LTO is off

The voices live in their own crate, `crates/dsp`, whose per-sample loops are in `dsp.rs`,
`fx.rs`, `formant.rs` and `stream.rs`. The release profile builds that crate at `opt-level = 3` and everything else
(the window, setup, updates) at `"z"`. LTO is off on purpose: with fat or thin LTO, LLVM
optimises the whole program again at the app's level, which does not vectorise, and the
pitched-up voices ran about 1.8 times slower even with goby-dsp asking for 3. Without it,
each crate keeps the code its own level made. The DSP cost above is the same as with
fat LTO at `opt-level = 3` throughout (on the 0.4.0 build, when the app had 61 voices, the sum over all of them came out 1.5 % lower).

The rest of the size comes from leaving out what std would bring along unasked: no
float printing or parsing (settings.rs has a small reader and writer that round-trip
each other), threads through `CreateThread`, files and arguments through Win32,
`windows::core::Error` as a bare HRESULT, no debug directory, and language keys turned
into numbers while compiling. The icons are packed with real deflate.

The VC runtime is linked in statically and the Universal CRT comes from Windows
(`.cargo/config.toml` and `build.rs`), so the exe needs nothing a clean Windows 10 or 11
lacks: no `VCRUNTIME140.dll`. That costs about 21 KB.

## How it works

```
microphone ──WASAPI (shared, 10 ms)────▶ gain + gate ─▶ voice recipe ─▶ soft limit
                                                         │
                               lock-free ring per output ◀┘
                                            │
                drift-compensating reader ──┴─▶ the cable (2.67 ms periods)
                                            └─▶ your headphones (optional)
```

- **Audio** is plain WASAPI. The microphone runs in shared mode, where Windows converts,
  or with *Low latency* in exclusive mode at the device's shortest period (float, int32 or
  int16, converted by Goby). Where a device supports it (VB-Cable does), the output uses
  `IAudioClient3` low-latency periods. Audio threads register with MMCSS as "Pro Audio".
- **Soundboard.** Sounds are mixed in after the voice, so they are not transformed, and go
  wherever the voice goes. Up to four play at once; a soft limit above 0.8 keeps the sum
  inside full scale, and with nothing playing the voice passes bit for bit. The window
  hands a sound to the audio thread as a shared buffer and keeps its own handle, so that
  thread never allocates or frees. The built-in sounds are synthesised when first played.
  Your own, in `%APPDATA%\Goby\sounds`, are decoded by Media Foundation on a worker thread;
  its DLLs are loaded only then, as the N editions of Windows come without them.
- **Sound picker.** Ctrl+Alt+S shows a topmost window that never takes the focus and lets
  the mouse through. While it is up, and only then, 0 to 9 and Esc are registered with
  `RegisterHotKey`, also with any mix of Ctrl, Shift and Alt held; no hooks, no injection. It closes after a choice or four seconds.
- **Clock drift.** The microphone and the cable run on different clocks. Each output reads
  through a lock-free ring with a tiny resampler that nudges its rate (±0.5 % at most) to
  keep the ring at one microphone packet plus 2 ms, so latency stays flat for hours
  instead of creeping or clicking. When the output takes much smaller bites than the
  microphone delivers (10 ms shared-mode packets into the cable's 2.67 ms periods), half
  a packet plus one output period plus 2 ms is enough, and that is what it aims for. An
  output that takes bigger bites than the microphone delivers (headphones with only a
  10 ms period, fed by *Low latency*'s 3 ms packets) empties a whole period at every
  wake-up, so for those the ring holds one output period plus 2 ms instead.
- **Pitch** is a delay-line shifter with correlation-aligned jumps, essentially WSOLA
  inside a ring buffer. When the read tap runs out of room it jumps by one pitch period,
  found by cross-correlation, so the short crossfade adds instead of cancelling. Shifting
  down jumps as soon as one period fits, which keeps it as quick as shifting up.
- **The window** is Win32 drawn with Direct2D and DirectWrite into a DirectComposition
  swap chain, so the Mica backdrop shows through. Device pickers are real Win32 menus.
  Nothing redraws while the window is covered, minimised or showing a silent scope.
- **The same window on the website.** Everything the window shows and does (`src/ui`)
  draws through a small `Canvas` interface and asks the system for devices, programs and
  settings through a `Host`. The app answers with Direct2D and Win32; the website builds
  the same files for WebAssembly (`site/dsp-wasm`) and answers with a canvas and sample
  devices, so goby.azer.one shows the real window rather than a copy of it.
- **Routing.** The program list comes from the consent store Windows keeps for its
  microphone privacy page. Pinning a program uses the per-app audio policy behind the
  Volume mixer (`IAudioPolicyConfigFactory`), and the cable is renamed through
  `IPolicyConfig`, the interface behind the Sound control panel. Both are undocumented
  but have kept their layout across Windows 10 and 11.

## The grain shifter

The plain shifter plays the voice faster or slower, so the resonances of the throat and
mouth move with the pitch: up is a chipmunk, down is a giant. A recipe that sets `formant`
sends the voice through a second shifter instead, which sets the pitch and the timbre
separately.

It takes the voice apart into grains about two cycles long, each centred on the loudest
part of a cycle, where the vocal folds close and the mouth rings. Laying the grains closer
together or further apart sets the pitch and leaves the ringing alone. Reading each grain
faster or slower sets the timbre and leaves the pitch alone.

A pitch tracker tells it how long a cycle is. It is YIN, run at a quarter of the sample
rate and answering 200 times a second for anything from 60 to 420 Hz. Sounds with no pitch,
an "s" or a breath, have no cycle to line the grains up on. Repeating one stretch of them at
the grain rate would give them a buzz, so each grain reads from a random spot instead.

On a synthetic vowel the pitch lands within 3 % of what was asked and the timbre within 7 %.
The shifter costs 0.3 to 0.6 % of one core, and the heaviest new voice, Movie trailer,
takes 0.5 %. The output stays within 15 ms of the microphone.

Reproduce the cost with:

```
cargo test --release -p goby-dsp formant_cost -- --ignored --nocapture
```
