<p align="center"><img src="docs/images/logo.svg" width="88" alt=""></p>

<h1 align="center">Goby</h1>

<p align="center"><b>A lightweight real-time voice changer for Windows.</b><br>74 voices for the programs you pick, from Discord and OBS to calls and recordings. One 385 KB exe, free and open source, no account.</p>

<p align="center">
  <a href="https://github.com/Sadykhzadeh/goby/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Sadykhzadeh/goby?label=download&color=ffb900&labelColor=1a1610"></a>
  <a href="https://github.com/Sadykhzadeh/goby/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/Sadykhzadeh/goby/total?color=e9c46a&labelColor=1a1610"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-f4ede1?labelColor=1a1610">
  <a href="LICENSE"><img alt="GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-f4ede1?labelColor=1a1610"></a>
</p>

<p align="center">
  <a href="https://github.com/Sadykhzadeh/goby/releases/latest"><b>Download</b></a> ·
  <a href="https://goby.azer.one/">Website</a> ·
  <a href="https://github.com/Sadykhzadeh/goby/releases">All releases</a>
</p>

<p align="center"><img src="docs/images/goby.webp" width="760" alt="Goby's main window: the Minion voice selected above a gallery of 74 voices, each drawn as its own waveform."></p>

## Why Goby

- **Small and quick.** One 385 KB executable, about 28 ms from your mouth to the other program, under 1 % of one CPU core.
- **Only where you want it.** Pick Discord, OBS or a call app on the *Programs* page and only they hear the voice. Everything else keeps your real microphone.
- **Stays out of the way.** Hotkeys that work even in fullscreen apps, favorites, your own tuned voices, and it keeps running in the tray.
- **Nothing to sign up for.** No account, no ads, no telemetry. Goby's only request on its own is the update check: when it starts, at most once a day, it fetches the signed release manifest from GitHub and got.az, trying again later if neither answers. The request carries only Goby's version in its User-Agent, nothing about you or your audio, though the servers see your IP address as with any download. **Check for updates** in Settings turns it off. Updates come only from releases signed by the author.

## Get started

1. Download `goby-0.6.0-windows-x64.exe` from [Releases](https://github.com/Sadykhzadeh/goby/releases/latest) and choose **Install Goby** (or **Just run it**).
2. Goby needs the free [VB-Audio Virtual Cable](https://vb-audio.com/Cable/) to reach other programs. Without it Goby walks you through installing it and picks it up without a restart.
3. Open **Programs** and press **+** next to Discord, OBS or any other program. Done: talk.

A program with its own microphone setting (Telegram, for example) must have it on **Default** once; the Programs page tells you when one does not.

## Voices

| Group | Voices |
|---|---|
| Basics | Off, Minion, Helium, Giant, Robot, Radio |
| People | Kid, Baby, Woman, Man, Deep voice, Grandpa, Grandma, Teen, Pirate, Nervous, Tipsy, Whisper, Sleepy, Announcer, Big guy, Movie trailer, Cartoon villain, Sports commentator |
| Creatures | Gremlin, Rodent, Ogre, Troll, Demon, Zombie, Ghost, Possessed, Vampire, Dragon, Swarm, Alien |
| Robots | Android, Dictator, Cyborg, Mutant, 8-bit, Synth choir, Hologram, Spaceship, Broken robot, Steel helmet |
| Places | Cave, Cathedral, Bathroom, Stadium, Underwater, Canyon, Tin can |
| Devices | Phone, Megaphone, Walkie-talkie, Old radio, Drive-thru, Cassette, Squad radio, Cheap headset, Bad connection |
| Fun | Squeaky choir, Opera, Choir, Karaoke, Glitch, Duet, Jet, Squeaky robot, Slow motion, Auto-tune, Chord choir, Talkbox |

Every voice is a one-line recipe in [`src/voices.rs`](src/voices.rs), built from a pitch shifter, a second shifter that moves pitch and timbre (formants) apart, tuning to notes, harmonies, vibrato, ring modulation, a vocoder, comb, chorus, flanger, filters, an EQ band and bass shelf, saturation, a compressor, a bit crusher, echo, reverb, dropouts and radio keying sounds.

## Everyday use

- **Ctrl+Alt+G**, or a middle click on the tray icon, switches the effect on and off; **Ctrl+Alt+Page Down / Page Up** step through the voices, even in a fullscreen app.
- **Star** a voice (or right-click it, or press **S** while it is chosen) for the Favorites tab. The hotkeys then cycle only your favorites, and the tray menu lists just them.
- Tune pitch, volume or how much of your own voice to mix in, then **Save as my voice**.
- The **Sounds** page is a soundboard: a click plays a sound into the same stream as your voice, so the chosen programs hear it, and so do you with *Hear myself* on. Twelve sounds are built in, and **Add sounds** opens a folder for your own wav, mp3, m4a or flac files (the first 15 seconds of each).
- In a game, **Ctrl+Alt+S** opens a small picker: press a digit to play its sound, **0** for a random one, **Esc** to close. **Ctrl+Alt+R** plays a random sound at once. Right-click a sound to choose its digit. The picker cannot show over exclusive fullscreen, but its keys still work there. On layouts where AltGr is Ctrl+Alt these shortcuts take its characters on the same keys; **Settings > Hotkeys** switches them off ([details](docs/troubleshooting.md#a-character-cannot-be-typed-while-goby-runs)).
- The window works from the keyboard too: **Tab** and **Shift+Tab** move between its controls, **Enter** or **Space** presses one, the arrow keys pick a voice or move a slider, and **Escape** goes back to the voices.
- Closing the window keeps Goby in the tray, and it opens again where you left it; *Start with Windows* is there, off until you turn it on.

<p align="center"><img src="docs/images/settings.webp" width="620" alt="Goby's Settings page: microphone, noise gate, output, tray, startup, hotkeys and updates."></p>

## FAQ

**Will an anti-cheat mind it?** Goby never touches the game. It does not inject anything or read its memory; the sound picker is an ordinary window on top, and it takes the digits and Esc with Windows' own hotkeys only while it is open; the game only sees one more microphone, made by VB-Audio's ordinary signed driver.

**Can other programs still use my microphone?** Yes. Goby shares it. *Low latency* under Settings > Advanced takes it exclusively for about 11 ms less delay, and then nothing else can record from it while Goby runs.

**Is this build really the author's?** Settings shows the version and the commit it was built from. That says which code it claims to be, not that it is genuine: check the file against `SHA256SUMS.txt` on the release page. Goby's own updater only accepts releases carrying the author's signature.

**Mac or Linux?** No, Goby is built on Windows audio and Windows UI.

## More

- [How it works](docs/how-it-works.md): audio path, latency budget, the pitch shifter, routing, measured numbers.
- [Install, update and uninstall](docs/install.md): silent install flags, what uninstall cleans up, how signed updates work.
- [Troubleshooting](docs/troubleshooting.md): no sound in a program, echo, delay, and cut or distorted speech.
- [Translating Goby](docs/translating.md): English and Russian today; a new language is one text file.
- Build it yourself: Rust 1.88+ on Windows 10 or 11, then `cargo build --release`.

Inspired by [Clownfish Voice Changer](https://clownfish-translator.com/voicechanger/).

## License

Copyright © 2026 Azer Sadykhzadeh. Goby is free software under the [GNU GPL, version 3 or later](LICENSE): use it, share it and change it freely, but a changed version you give to others has to come with its source under the same license.

<p align="center"><sub>done with ♥ by <a href="https://azer.one">azer.one</a></sub></p>
