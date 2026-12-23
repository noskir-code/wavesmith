# Wavesmith

A DAW and audio recorder inspired by Acid Pro, FL Studio, LMMS and Audacity,
with VST2/VST3 plug-in hosting, MIDI input, microphone recording and built-in
instruments and effects. Runs on **Linux, macOS and Windows**.

## Building

Requires Rust 1.85+ (edition 2024).

```sh
cargo run --release
```

### Linux

```sh
# Debian/Ubuntu
sudo apt install build-essential libasound2-dev libx11-dev libxkbcommon-dev libwayland-dev libclang-dev
# Fedora
sudo dnf install gcc-c++ alsa-lib-devel libX11-devel libxkbcommon-devel wayland-devel clang-devel
```

Audio goes through ALSA; on PipeWire/PulseAudio systems Wavesmith prefers the
`pipewire`/`pulse` devices so recording and playback can run at the same time.

### macOS

Install the Xcode command line tools (`xcode-select --install`). Audio and MIDI
use CoreAudio/CoreMIDI. The first recording triggers the system microphone
permission prompt for the app that launched Wavesmith (e.g. Terminal).

### Windows

Install the "Desktop development with C++" workload of Visual Studio (or the
Build Tools) and LLVM/clang (`winget install LLVM.LLVM`, needed by the
time-stretch library's bindings). Audio uses WASAPI, MIDI uses WinMM.

### Without a C++ toolchain

High-quality time-stretching uses the Signalsmith Stretch C++ library. To build
without it (a simpler pure-Rust stretcher is used instead):

```sh
cargo build --release --no-default-features
```

### Packages & releases

* **Linux AppImage**: `cargo build --release && packaging/linux/build-appimage.sh`
  → `dist/Wavesmith-<version>-x86_64.AppImage` (downloads the pinned `appimagetool`).
* **macOS app**: `packaging/macos/build-app.sh` (on a Mac) → `Wavesmith.app` zipped, with
  icon and microphone permission text; ad-hoc signed, not notarized.
* **GitHub Release**: push a tag such as `v1.72-beta`; `.github/workflows/release.yml` builds
  Linux (AppImage + tar.gz, on Ubuntu 22.04 for wide glibc compatibility), Windows (zip) and
  macOS (Apple Silicon) natively and publishes them with SHA-256 checksums. Tags
  containing `beta`/`alpha` are marked as pre-releases. The version shown in file names comes
  from `Version` in `assets/about.ini`. Intel Macs no longer get prebuilt releases
  (Homebrew stopped publishing prebuilt Intel macOS packages in August 2026); they can still
  build from source.

## Plug-ins

Wavesmith scans the standard folders of each OS (plus `VST_PATH` / `VST3_PATH`,
using the OS path separator):

| | VST2 | VST3 |
|---|---|---|
| Linux | `~/.vst`, `~/.lxvst`, `/usr/lib/vst`, `/usr/lib/lxvst`, `/usr/local/lib/vst` (`.so`) | `~/.vst3`, `/usr/lib/vst3`, `/usr/local/lib/vst3` |
| macOS | `~/Library/Audio/Plug-Ins/VST`, `/Library/Audio/Plug-Ins/VST` (`.vst` bundles) | `~/Library/Audio/Plug-Ins/VST3`, `/Library/Audio/Plug-Ins/VST3` |
| Windows | `C:\Program Files\VSTPlugins`, `…\Steinberg\VSTPlugins`, `…\Common Files\VST2` (`.dll`) | `C:\Program Files\Common Files\VST3`, `%LOCALAPPDATA%\Programs\Common\VST3` |

Each plug-in is probed in a separate process during scanning, so a crashing
plug-in cannot bring the DAW down. Plug-in editors open in native windows
(X11 on Linux, Win32 on Windows, Cocoa on macOS). Plug-ins must match the
architecture of the Wavesmith build (e.g. x86_64 or arm64).

Settings and the plug-in cache are stored in `~/.config/wavesmith` (Linux),
`~/Library/Application Support/Wavesmith` (macOS) or `%APPDATA%\Wavesmith`
(Windows).

## Built-in instruments

Original designs inspired by the FL Studio and Acid Pro instrument line-ups
(Insert menu → one track per instrument, or Plug-In Manager):

| Instrument | Inspired by | Highlights |
|---|---|---|
| Smith Synth | classic subtractive | 2 osc + sub, filter env, LFO, glide |
| Tri-Osc | FL 3x Osc | 3 oscillators with coarse/fine/level/pan, ADSR, filter |
| E-Keys | FL Keys | FM electric piano: tone, bark, tine, stereo tremolo |
| Bass Box | FL BooBass | Bass/Mid/Treble knobs, pluck, mono legato glide |
| FM Operator | Sytrus / Acid DNA | 4 operators, 6 algorithms, feedback, mod envelope |
| Drawbar Organ | tonewheel organ | 9 drawbars, percussion, key click, vibrato, rotary speaker |
| Super Pad | Acid Revolta / Vita | 7-voice unison supersaw, sub, filter env, chorus |
| Pluck | FL Plucked! | Karplus–Strong strings: color, damping, pick position |
| Atmos | Acid Pro atmospheric instrument | 10 evolving textures (glass, choir, deep choir, wind, drone, shimmer, sci-fi, space, horror, mystery) + large space; Ambient / Choir / Sci-Fi / Space / Horror / Mystery presets |
| Grand Piano / Upright Piano | acoustic pianos | modal synthesis: inharmonic partials, hammer position, detuned unison strings, dampers |
| Acoustic Guitar | nylon / steel / 12-string | Karplus–Strong strings + guitar body resonances |
| Electric Guitar | electric guitars + amp | single-coil / humbucker / hollow body / 12-string, pickup position, clean / crunch / lead / metal amp, cabinet *Openness* (presence & top end), stereo *Doubling* (double-tracked takes); Clean, Jangle, Drive, Rock, Ambient, Lead and Metal presets |
| Bass Guitar | electric bass | finger / pick / slap / fretless, pickup, drive up to fuzz; Rock and Metal presets |
| Violin / Cello / String Section | orchestral strings | bowed-string model, body modes, delayed vibrato; sustain / staccato / tremolo / pizzicato; 2–6 player ensemble |
| Trumpet / Trombone / Brass Section | orchestral & jazz brass | dynamics-dependent brightness, lip scoop, bell formants, mutes, trombone slide |
| Clarinet / Flute / Woodwind Section | orchestral woodwinds | odd-harmonic clarinet, breathy flute with chiff (low notes bloom and fade slowly), flute+oboe+clarinet+bassoon section; the Flute's *Instrument* switch adds **Pan Flute** and **Andean Pan Pipes** (stopped-pipe model: odd partials, pipe-filtered breath, tongued "tu" attack, pitch scoop and pressure-driven pitch) |
| Xylophone | xylophone / marimba / vibraphone / glockenspiel | modal bars with measured overtone ratios, resonators, vibraphone motor |
| Drum Machine | FPC / beat boxes | synthesized GM kit for the channel rack |
| World Percussion | latin & african percussion | congas (open / slap / tumba), bongos, timbales, cowbell, agogo, claves, wood blocks, maracas, shaker, cabasa, tambourine, guiro, triangle (open / muted), vibraslap, djembe (bass / tone / slap), cajón |
| Orchestral Percussion | orchestral percussion | 4 timpani + timpani roll, concert bass drum, concert snare + roll, clash & suspended cymbals, cymbal swell, tam-tam, Chinese gong, triangle, tambourine, sleigh bells, wood block, castanets, slapstick |
| Ethnic Drums | taiko, tabla & frame drums | taiko (don / ka / shime), tabla (ge with pitch bend, ke, na, tin, tun), darbuka (doum / tek / ka), frame drum, bodhrán, udu, riq, talking drum |
| Sampler | sampler / Vita | pitched multi-voice sample playback |

**Physical models.** Violin, cello and the string section use bowed digital-waveguide
strings (stick–slip bow friction: real Helmholtz motion, bow-reversing tremolo,
plucked pizzicato); clarinet, oboe and bassoon use reed–bore waveguides; the flute
uses an air-jet waveguide. Pianos model 2–3 individually mistuned strings per note
(up to 48 partials) on a modal soundboard with damper noise; guitars and bass use
two string polarizations, a modal body and finger noises. Every player in a section
has independent pitch drift, irregular vibrato and timing (String Section: up to
8 players; Brass Section: 2 trumpets, 2 horns, 2 trombones).

**Natural resonance & noises.** Undamped strings ring along with what you play:
pianos have a sympathetic string bank (every pitch class) feeding the soundboard,
guitars/bass their open strings (E A D G B E / E A D G), violin, cello and section
their open strings (G D A E / C G D A) — set with the *Sympathetic* knob. Pianos add
key-bed thump and damper noise (*Mechanical Noise*); guitars and bass add finger
squeaks, pick scrape and muting noise (*String Noise*). Wind instruments carry real
breath: a per-instrument air-noise colour, a tongued puff at the attack and breath
that trails the release (*Breath*); clarinet, flute and the woodwind section add
key-pad clicks (*Key Noise*).

**Percussion kits** use modal synthesis: each pad combines measured membrane / shell /
bar / bell mode ratios, a band of contact, wire or jingle noise, and an excitation
pattern (strike, shaker gesture of random grains, guiro scrape, rolls, vibraslap
rattle). Every hit is humanized (pitch, level and mode balance vary slightly), pads
sit at their own place in the stereo field, and the kit has *Tune*, *Decay*,
*Hardness*, *Humanize*, *Stereo Width* and *Room* controls. The channel rack shows
each kit's pads as rows; notes outside a kit wrap onto its pads.

The acoustic instruments are **modeled, not sampled**: no sample library is
shipped, so they aim for realistic behaviour (attack, decay, dynamics, vibrato,
body resonance) rather than recording-level realism.

**Presets**: every instrument has a factory bank (322 presets in total — Super Pad
alone has 44 across Pads, Strings, Sweeps, Atmospheres, Leads, Stabs & Plucks, Bass,
Keys, Synthwave, Darkwave and Cyberpunk). Smith Synth, Tri-Osc and FM Operator also have
*Synthwave*, *Darkwave* and *Cyberpunk* categories (outrun basses, arcade arps, retro brass,
coldwave basses, post-punk leads, growl and industrial basses, glitch FX, FM bells and pads). The Instrument and FX windows have a preset bar: browse, step with ◀ ▶,
*Init*, and *Save* your own presets (stored as JSON in the config directory under
`presets/<instrument>/`). The last loaded preset is remembered in the project.

**Choosing instruments & effects**: the *Insert* menu, the Instrument window's
*Replace instrument* and the FX window's *+ Add Plug-in* open cascading menus by
category (Synths, Keys & Organs, Bass, Plucked & Strings, Drums, Samplers /
Dynamics, EQ & Filter, Reverb & Delay, Modulation, Distortion, Utility), with
scanned VST3 / VST2 plug-ins in their own submenus (vendor shown).

**Channel Options** (Instrument window tab, FL Studio channel settings style),
applied to notes before *any* instrument, VST included, and saved per track:
transpose, key range, chord generator (13 chords), mono (last-note priority),
velocity curve / fixed velocity / humanize, and an arpeggiator (Up, Down,
Up-Down, Random, As Played; 1/4 to 1/32 incl. triplets; gate, 1–4 octaves, swing).
Tracks with active options show **Inst+** in their header.

All share one polyphonic engine (voice stealing, sustain pedal, pitch bend,
mono/legato). Their parameters appear as knobs in the Instrument window.

## Built-in effects

Parametric EQ, Compressor, Limiter, Noise Gate, Reverb, Delay, Chorus, Phaser,
Distortion, Filter, Bitcrusher and Gain / Pan, plus these filters (with presets):

| Effect | What it does |
|---|---|
| Lo-Fi | a true lo-fi chain: low / high cut (24 dB/oct), bit depth with dither, sample-rate reduction, tape saturation, wow & flutter, hiss, vinyl crackle, stereo width — presets: Worn Cassette, Broken Walkman, Dusty Vinyl, Lo-Fi Hip-Hop, Old 78 RPM, 12-bit Sampler, 8-bit Console, AM Radio, Telephone, Laptop Speaker |
| Wah-Wah | resonant wah with three modes: *Auto* (envelope follower, sensitivity / attack / release), *LFO* and *Pedal* (automate the pedal position) |
| Formant Filter | vowel filter (A, E, I, O, U) morphing between two vowels by hand or LFO — talk box, "yeah-yeah", robot |
| Ladder Filter | 4-pole transistor-ladder style filter (LP 24 / LP 12 / BP / HP) with drive, resonance and LFO — acid squelch, slow sweeps |

## Branding & icons

The logo and colors come from `assets/` (`wavesmith-app-icon.svg`, the
`wavesmith-logo-*.svg` wordmarks). Rasterized icons live in `assets/icons/`,
`assets/wavesmith.ico` (Windows) and `assets/logo.png` (Discord art asset).

Taskbar / dock icon:

* **Windows** – window icon, plus `build.rs` embeds `wavesmith.ico` in `wavesmith.exe`.
* **macOS** – the Dock icon is set at startup.
* **Linux** – on first launch Wavesmith registers `~/.local/share/applications/wavesmith.desktop`
  and `hicolor` icons (app id `wavesmith`), which Wayland desktops (KDE, GNOME) use for the
  taskbar icon; it is only rewritten when the executable path or icons change. Delete those
  files to remove the launcher entry.

### Project file icon

Wavesmith projects (`.wsp`) use their own icon (`assets/wavesmith-file-icon.svg`, rendered
to `assets/file-icons/`, and `assets/wavesmith-file-icon.ico`), and double-clicking one
opens it in Wavesmith:

* **Linux** – at startup Wavesmith registers the MIME type `application/x-wavesmith-project`
  (`~/.local/share/mime/packages/wavesmith.xml`), its icon in the `hicolor` theme and
  `MimeType=` in its desktop entry. The AppImage ships the same files.
* **Windows** – `build.rs` embeds the file icon as icon resource 2 of `wavesmith.exe`; at
  startup Wavesmith writes a per-user association (`HKCU\Software\Classes\.wsp` →
  `Wavesmith.Project`, no admin rights) with that icon and an *Open* command.
* **macOS** – the app bundle declares the `app.wavesmith.project` document type with
  `wavesmith-project.icns` (built by `packaging/macos/build-app.sh`).

## Interface

The interface is built with [egui](https://github.com/emilk/egui). It mixes FL Studio's top
bar and browser, Flowave's track settings and the panel arrangement of Premiere Pro,
After Effects and Pinnacle Studio:

```
┌ Menu bar ─────────── workspaces: ↓ Import · ♫ Compose · ✄ Edit · ≡ Mix · ↑ Export ┐
├ Transport + LCDs (time · tempo · CPU / output) · tools · snap · panel buttons ────┤
├ Action bar: big buttons for the current workspace (easy mode, can be hidden) ──────┤
│ Browser       │ Editor: Mixer · Piano Roll · Channel Rack ·       │ Inspector      │
│ Samples       │         Clip Editor · Export                      │ selected track │
│ Files         ├───────────────────────────────────────────────────┤ instrument,    │
│ Plug-ins      │ Tools │ track headers │ ruler + lanes     │ meters │ FX, clip,     │
│               │ strip │               │ (timeline)        │ (dB)   │ master bus    │
└ Status bar ──────────────────────────────────────────────────────────────────────┘
```

* **Workspaces** (top bar, like Premiere's header and Pinnacle's steps): **Import**
  (wide sample browser, import audio / MIDI, record), **Compose** (piano roll, plug-in
  browser, step sequencer), **Edit** (clip editor, split / duplicate / delete), **Mix**
  (mixing console, master FX) and **Export** (render with a big *Render Song* button).
  Each workspace remembers its own panel sizes; drag the panel edges to resize.
* **Transport bar** (FL Studio-style): play / stop / record / loop / metronome, an LCD
  with bars:beats:ticks and time, a tempo LCD (drag or type the BPM), time signature,
  CPU and output level, the edit tools, snap, and buttons that show / hide the browser,
  each editor and the inspector.
* **Browser** (left): *Samples*, *Files* and *Plug-ins*. Drag a sample or audio file
  onto a track lane to insert it there (below the last track makes a new track), or
  double-click it to insert at the cursor. Right-click for more options.
* **Editor** (top): FL-style mixer strips (insert slots with on/off LEDs, fader, meter,
  pan knob), piano roll with velocity lane, channel rack step sequencer, Audacity-style
  clip editor and the export page.
* **Timeline** (bottom): a Premiere-style tools strip (draw, select, erase, razor),
  track headers (name, instrument, FX, mute / solo / arm / monitor, volume, pan, meter),
  beat and time ruler with the loop strip, clips with waveforms and notes, and the master
  meters on the right. Ctrl+wheel zooms, Shift+wheel scrolls.
* **Inspector** (right, like Flowave's track settings and After Effects' *Effect
  Controls*): the selected track's volume, pan and switches, its instrument and preset,
  its effect chain (bypass, reorder, remove, add), the selected clip's properties and the
  master bus.

**Samples** (*Samples* browser tab, Ctrl+B) — *Favorites*, the *Factory Library* and
your own sample folders (*＋ ▸ Add Folder...*, scanned with all sub-folders). Search by
name or folder, filter by category (Kicks, Snares & Claps, Hi-Hats, Cymbals, Toms,
Percussion, Loops, Bass, Melodic, Vocals, FX — guessed from file and folder names), click
to preview (auto-preview can be turned off with ▶), right-click to star or insert on a
new track. Loops with a tempo in their name are stretched to the project tempo. The
factory library (one-shots of every drum and percussion pad, drum / percussion / world
loops, and melodic one-shots) is rendered from Wavesmith's own instruments the first
time you open it, into `<config dir>/Samples/Factory` (*＋ ▸ Re-render Factory Library*
rebuilds it).

Instruments and effect chains open in **dedicated windows**:

* **Inst** (track header), the instrument button (mixer) or *Open ↗* (inspector) →
  *Instrument* window: instrument knobs, presets, replace instrument, native plug-in
  editor, channel options and a playable keyboard.
* **FX** (track header), an insert slot (mixer), *Chain ↗* (inspector) or *Master FX* →
  *Track FX* window: plug-in chain (Track In → plug-ins → Out), add, reorder, bypass,
  remove, and knobs for the selected plug-in.

## Keyboard shortcuts

The shortcut editor is the *Keyboard Shortcuts* tab of *Settings* (*Options →
Settings...*, the toolbar's *Settings* button, `Ctrl+,`; `Ctrl+Shift+K` opens the tab directly): every command has a primary and an alternate key. Click a slot and press
the new combination; a key already in use moves to the new command. *Reset* /
*Reset All* restore the defaults. Bindings are saved in `shortcuts.json` in the
config directory, and menus and tooltips always show the current keys.

Cursor: click anywhere in the ruler or an empty spot of a track lane to place the
playhead exactly there (hold Shift to snap to the grid); ←/→ move it by a beat,
Ctrl+←/→ or PageUp/PageDown by a bar.

## About box

The *Help → About* information (name, version, edition, creator, release date,
copyright, license, website, credits...) comes from [`assets/about.ini`](assets/about.ini):
plain `Key = Value` lines, extra keys are shown too and empty values are hidden.
It is compiled into the program, so rebuild after editing it.

## Discord Rich Presence

Automatic: when the Discord desktop app is running, Wavesmith appears on your
profile with **only its name and logo** (no project or file names are sent).
Nothing to configure; it can be switched off in *Settings* or
*Options → Discord Rich Presence On/Off*.

The Discord application ID is built in (`APP_ID` in `src/discord.rs`, or
`WAVESMITH_DISCORD_APP_ID=<id> cargo build`). The application is named
"Wavesmith" and has `assets/logo.png` uploaded as the art asset `logo`.

## Tests

```sh
cargo test
# optional real-plug-in tests
WAVESMITH_TEST_VST2=/path/to/plugin.so WAVESMITH_TEST_VST3=/path/to/Plugin.vst3 cargo test
```
