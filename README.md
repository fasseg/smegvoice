# SmegVoice

A native, real-time voice changer for Linux/PipeWire, written in Rust with an
[iced](https://iced.rs) UI. It's made for fun and for role-playing.

![SmegVoice with the "Demon" voice selected: voices on the left, the Pitch & Voice effects on the right](docs/screenshots/demon.png)

SmegVoice listens to your microphone, runs your voice through an effect chain and
publishes the result as a virtual microphone called **"SmegVoice Microphone"**.
Select it as the input device in Discord, your game, OBS, etc., or wire it by hand in
qpwgraph / Helvum.

```
[your mic] ─► SmegVoice Input ─► effects ─► SmegVoice Microphone ─► Discord / game / OBS
                                       └──► SmegVoice Monitor ─► your headphones ("Hear myself")
```

## Build & install

```sh
cargo build --release              # needs: rust, clang, libpipewire
cargo test --release --workspace   # DSP test-suite
./target/release/smegvoice
```

Or as an Arch package: `cd packaging/arch && makepkg -sic`. The `-c` deletes the build files
afterwards.

Debug builds are disabled to keep `target/` small, so `cargo build`, `run`, `test` and `check`
all need `--release`.

## Using it

1. Start **SmegVoice** and pick your real microphone at the top. "System default" is fine.
   The line under the meters shows which device it is actually listening to.
2. In your chat app or game, select **SmegVoice Microphone** as the input device.
3. Click a voice on the left, or build your own from the effect tabs and **Save as…**.
4. Tick **Hear myself on** and pick where to hear it (e.g. your audio interface), or leave
   it on "System default". Use headphones, or you'll get feedback.

Closing the window keeps SmegVoice running in the tray (you can change that in the
settings). Quit from the tray menu or with Ctrl+Q.

### Settings and themes

**Settings** (top right, or Ctrl+,) has the theme, the interface size, and whether SmegVoice
stays in the tray when you close the window or starts hidden there. Changes apply
immediately.

The built-in themes are *SmegVoice Dark*, *SmegVoice Light*, *Dungeon*, *Midnight* and *High
Contrast*. *System* switches between the first two to match your desktop.

To add your own, put a `.json` file in `~/.config/smegvoice/themes/` and reopen the
settings:

```json
{
  "name": "Deep Sea",
  "background": "#06141f",
  "text": "#d8ecf5",
  "primary": "#1fa2c4",
  "success": "#3fbf8f",
  "warning": "#e8b93c",
  "danger": "#e0564a"
}
```

`background`, `text` and `primary` are required. `name` defaults to the file name, and the
other colours to those of the built-in dark or light theme. The settings dialog shows what
is wrong with a file it can't use.

### Bluetooth headsets

Bluetooth headsets only send microphone audio in *headset* mode (HSP/HFP). In music mode
(A2DP) their microphone node exists but is silent. WirePlumber switches the headset to
headset mode automatically as soon as an application records from it, and SmegVoice
records like a normal application, so this happens by itself. Music on the headset drops
to call quality while that's active; that's a Bluetooth limitation.

If the mic stays silent, SmegVoice shows a warning after a few seconds. In that case,
select the *Headset Head Unit* profile for the device in your sound settings. Also check
that `bluetooth.autoswitch-to-headset-profile` isn't disabled in your WirePlumber
config.

### Using SmegVoice as the system default microphone

That's fine. SmegVoice resolves "System default" itself and never records its own output.
If the session manager ever wires its output back into its input, SmegVoice removes that
link immediately.

### Hotkeys and remote control

While SmegVoice runs, launching `smegvoice` again with options remote-controls the
running instance. Bind these to global shortcuts in KDE, GNOME, Hyprland, Sway, etc.:

```sh
smegvoice --voice "Demon"        # switch voice
smegvoice --next / --prev        # cycle through voices
smegvoice --bypass toggle        # your real voice, unchanged
smegvoice --mute toggle
smegvoice --monitor on           # hear yourself
smegvoice --input <node.name>    # or 'default'
smegvoice --output <node.name>   # where 'Hear myself' plays, or 'default'
smegvoice --set pitch.pitch=-5   # tweak any parameter
smegvoice --status               # includes the active input, latency and errors
smegvoice --hidden               # start in the tray (e.g. for autostart)
smegvoice --headless             # no window or tray at all; control it with the options above
```

In the window: **Ctrl+B** toggles bypass, **Ctrl+M** toggles mute, and **Alt+↑/↓**
switches voices. **Ctrl+,** opens the settings and **Esc** closes them.

## Effects

| "Ghost" on the *Space & Time* tab | "Haunted Radio" on the *Character* tab |
|---|---|
| ![The Space & Time tab with Echo and Reverb switched on](docs/screenshots/ghost.png) | ![The Character tab with its effect cards](docs/screenshots/haunted-radio.png) |

The line above the tabs shows the active signal chain, and each tab shows how many of its
effects are switched on. Effects always run in a fixed, sensible order:

| Tab | Effects |
|---|---|
| Pitch & Voice | **Auto-Tune** (snap to a key/scale, hard or subtle), **Pitch & Formant** (high-quality shifter, ±24 semitones, independent formant shift), **Tape Speed** (slowed/sped-up tape sound, very low latency), **Harmonizer** (two extra voices at fixed intervals), **Octaver**, **Choir / Legion**, **Growl / Vocal Fry**, **Robot**, **Whisper** |
| Character | Ring Modulator, Frequency Shifter, Helmet / Tube, Vowel Filter / Talk Box, Distortion, Bitcrusher, Radio / Phone, Wow & Flutter, Vinyl / Static, Equalizer |
| Modulation | Chorus, Flanger, Phaser, Auto-Wah, Rotary Speaker, Vibrato, Tremolo, Glitch Stutter |
| Space & Time | Reverse Speech, Echo, Shimmer Reverb, Reverb |
| Utility | Noise Gate, Compressor (both kept when switching voices) |

There are 92 built-in voices in seven groups:

| Group | Voices |
|---|---|
| Natural | Clean, Deeper/Higher Voice, Child, Elder, Pitch Corrected, Gramophone Narrator |
| Fantasy | Giant, Dragon, Orc, Cave Troll, Goblin, Fairy, Wizard, Elf, Dwarf, Gnome, Imp, Golem, Treant, Lizardfolk, Siren, Angel, Knight in Armour, Dark Lord, Oracle, Sea Monster |
| Horror | Demon, Ghost, Whispering Spirit, Possessed, Monster, Zombie, Werewolf, Vampire, Banshee, Lich, Haunted Radio, Poltergeist, Eldritch Horror, Creepy Doll |
| Sci-Fi & Robots | Robot, Droid, Cyborg, AI Overlord, Glitched AI, Alien, Insectoid, Hive Mind, Space Marine Helmet, Battle Mech, Hologram, Rogue AI, Ship Computer, Cyber Tyrant, Psionic Horror, Clone Trooper |
| Radio & Comms | Radio Pilot, Old Telephone, Megaphone, Space Station Comms, Walkie-Talkie, Police Scanner, Drive-Thru Speaker, Stadium Announcer, Cassette Tape, AM Radio DJ, Mission Control |
| Places | Small Room, Cathedral Priest, Echo Canyon, Underwater, Bathroom, Tunnel, Inside a Barrel, Concert Hall, Next Room Over |
| Fun & Music | Chipmunk, Slow-Mo, Fast-Forward, 8-bit Hero, Drunk Pirate, Hard Auto-Tune, Pop Star, Barbershop Trio, Robot Pop, Duck, Kazoo, Helium Balloon, Spinning Fan, Talk Box, Lounge Singer |

**Auto level** (on by default) keeps the output about as loud as your real voice. A
limiter at −1 dBFS always protects the output.

### Notes

* **"Slow" and "fast" voices.** Live audio can't literally be slowed down. *Tape Speed*
  and *Slow-Mo* / *Fast-Forward* reproduce the *sound* of slowed or sped-up tape instead.
* **Latency.** *Pitch & Formant* adds ~43 ms and *Robot* / *Whisper* add ~21 ms
  (FFT-based); everything else adds none. The status bar shows the total.
* Settings are in `~/.config/smegvoice/settings.json`, and your own voices in
  `~/.config/smegvoice/presets.json` (same format as SmegVoice 1.x).

## Offline rendering

```sh
smegvoice-render --list
smegvoice-render -p "Cave Troll" in.wav out.wav
smegvoice-render -s pitch.pitch=-7 -s reverb.mix=40 in.wav out.wav
```

## Layout

```
crates/svdsp/      dependency-free DSP: effects, chain, presets, WAV I/O, smegvoice-render, tests
crates/smegvoice/  PipeWire engine, iced UI, tray, remote control
packaging/arch/    PKGBUILD
docs/screenshots/  images used in this README
```

## License

Copyright (C) 2026 Frank Asseg

SmegVoice is free software: you can redistribute it and/or modify it under the terms of
the GNU General Public License as published by the Free Software Foundation, either
version 3 of the License, or (at your option) any later version.

It is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See
[LICENSE](LICENSE) for the full text.
