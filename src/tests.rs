//! Headless tests of the engine, DSP, plug-in hosting and file I/O.
//!
//! Plug-in tests use real plug-ins when available and are skipped otherwise:
//! * VST2: `~/.vst/librnnoise_stereo.so` or `$WAVESMITH_TEST_VST2`
//! * VST3: `$WAVESMITH_TEST_VST3` (a `.vst3` bundle)

use std::path::PathBuf;
use std::sync::Arc;

use crate::audio::{self, AudioSource, EditOp, ExportFormat};
use crate::device::{MidiEvent, ProcessCtx};
use crate::dsp::{self, BUILTINS};
use crate::graph::{EngineShared, Graph, RtDevice, RtEvent, RtTrack};
use crate::model::{Note, TrackKind, TrackShared};

const SR: f32 = 48000.0;

fn ctx() -> ProcessCtx {
    ProcessCtx { sample_rate: SR, tempo: 120.0, playing: true, pos_samples: 0, pos_beats: 0.0, sig_num: 4, sig_den: 4 }
}

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32 - 0.5) * 0.5
        })
        .collect()
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

fn new_graph() -> Graph {
    Graph::new(SR, 512, Arc::new(TrackShared::default()), Arc::new(EngineShared::default()))
}

#[test]
fn builtin_instruments_play_notes_through_the_graph() {
    for id in ["synth", "drums"] {
        let mut g = new_graph();
        let mut t = RtTrack::new(1, TrackKind::Instrument, Arc::new(TrackShared::default()), 512);
        let mut dev = dsp::create_builtin(id).unwrap();
        dev.processor.prepare(SR, 512);
        t.instrument = Some(RtDevice { id: 2, dev });
        t.events = Arc::new(vec![
            RtEvent { time: 100, data: [0x90, 36, 110] },
            RtEvent { time: 12000, data: [0x80, 36, 0] },
            RtEvent { time: 12000, data: [0x90, 60, 100] },
            RtEvent { time: 30000, data: [0x80, 60, 0] },
        ]);
        g.tracks.push(t);
        g.set_playing(true);
        let (mut l, mut r) = (vec![0.0; 48000], vec![0.0; 48000]);
        g.render_planar(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()), "{id}: non-finite output");
        assert!(peak(&l) > 0.05, "{id}: expected audible output, peak {}", peak(&l));
        assert!(peak(&l[..90]) < 1e-6, "{id}: sound before the first note");
        assert_eq!(g.pos, 48000);
        // track meter was fed
        assert!(g.tracks[0].shared.peak_l.get() > 0.0);
    }
}

#[test]
fn every_builtin_device_is_stable_on_noise() {
    for b in BUILTINS {
        let mut dev = dsp::create_builtin(b.id).unwrap();
        dev.processor.prepare(SR, 512);
        // randomize parameters to exercise extreme settings
        for (i, v) in noise(dev.control.param_count(), 7).iter().enumerate() {
            dev.control.set_param(i, v.abs() * 2.0);
        }
        let mut l = noise(48000, 1);
        let mut r = noise(48000, 2);
        let ev = [MidiEvent::note_on(0, 0, 60, 100)];
        for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
            let evs: &[MidiEvent] = if k == 0 { &ev } else { &[] };
            dev.processor.process(&ctx(), evs, cl, cr);
        }
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()), "{}: non-finite output", b.name);
        assert!(peak(&l) < 50.0, "{}: output exploded ({})", b.name, peak(&l));
        // state round trip
        let st = dev.control.save_state();
        let d2 = dsp::create_builtin(b.id).unwrap();
        d2.control.load_state(&st);
        for i in 0..dev.control.param_count() {
            assert_eq!(dev.control.get_param(i), d2.control.get_param(i), "{}: param {i}", b.name);
        }
    }
}

#[test]
fn transport_loop_wraps_and_mute_solo_work() {
    let mut g = new_graph();
    let src = Arc::new(AudioSource::new("dc".into(), None, 48000, vec![0.5; 48000], vec![0.5; 48000]));
    for id in [1, 2] {
        let mut t = RtTrack::new(id, TrackKind::Audio, Arc::new(TrackShared::default()), 512);
        t.audio = Arc::new(vec![crate::graph::RtAudioClip {
            start: 0,
            len: 48000,
            src: src.clone(),
            offset: 0.0,
            looped: false,
            gain: 1.0,
            fade_in: 0,
            fade_out: 0,
        }]);
        g.tracks.push(t);
    }
    g.loop_on = true;
    g.loop_start = 1000;
    g.loop_end = 5000;
    g.seek(1000);
    g.set_playing(true);
    let (mut l, mut r) = (vec![0.0; 20000], vec![0.0; 20000]);
    g.render_planar(&mut l, &mut r);
    assert!(g.pos >= 1000 && g.pos <= 5000, "position {} escaped the loop", g.pos);
    assert!((l[100] - 1.0).abs() < 1e-3, "two tracks at 0.5 should sum to 1.0, got {}", l[100]);
    // solo track 2 -> only one track audible
    g.tracks[1].shared.solo.store(true, std::sync::atomic::Ordering::Relaxed);
    g.render_planar(&mut l, &mut r);
    assert!((l[100] - 0.5).abs() < 1e-3, "solo failed: {}", l[100]);
    g.tracks[1].shared.mute.store(true, std::sync::atomic::Ordering::Relaxed);
    g.render_planar(&mut l, &mut r);
    assert!(peak(&l) < 1e-6, "muted soloed track still audible");
}

#[test]
fn looped_audio_clips_repeat_acid_style() {
    let mut g = new_graph();
    let mut data = vec![0.0f32; 1000];
    data[0] = 1.0; // one click per loop
    let src = Arc::new(AudioSource::new("click".into(), None, 48000, data.clone(), data));
    let mut t = RtTrack::new(1, TrackKind::Audio, Arc::new(TrackShared::default()), 512);
    t.audio = Arc::new(vec![crate::graph::RtAudioClip {
        start: 0,
        len: 4000,
        src,
        offset: 0.0,
        looped: true,
        gain: 1.0,
        fade_in: 0,
        fade_out: 0,
    }]);
    g.tracks.push(t);
    g.set_playing(true);
    let (mut l, mut r) = (vec![0.0; 5000], vec![0.0; 5000]);
    g.render_planar(&mut l, &mut r);
    let clicks: Vec<usize> = l.iter().enumerate().filter(|(_, v)| **v > 0.5).map(|(i, _)| i).collect();
    assert_eq!(clicks, vec![0, 1000, 2000, 3000], "loop repeats");
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("wavesmith-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

#[test]
fn audio_files_round_trip_and_edit() {
    let n = 44100;
    let l: Vec<f32> = (0..n).map(|i| (i as f32 * 440.0 / 44100.0 * std::f32::consts::TAU).sin() * 0.5).collect();
    let r: Vec<f32> = l.iter().map(|x| -x).collect();
    for fmt in ExportFormat::ALL {
        let p = tmp(&format!("rt.{}", fmt.extension()));
        audio::write_file(&p, fmt, 44100, &l, &r).unwrap();
        let src = audio::load_file(&p).unwrap_or_else(|e| panic!("{fmt}: {e} ({} bytes)", std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0)));
        assert_eq!(src.sample_rate, 44100, "{fmt}");
        assert_eq!(src.len(), n, "{fmt}: length");
        let err = src.left.iter().zip(&l).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(err < 1e-3, "{fmt}: max error {err}");
        assert!((src.right[100] + src.left[100]).abs() < 1e-3, "{fmt}: channel order");
    }
    let src = AudioSource::new("t".into(), None, 44100, l.clone(), r.clone());
    // resample
    let rs = src.resampled(48000);
    assert!((rs.len() as i64 - 48000).abs() <= 1);
    // time-stretch to 120 -> 100 BPM (longer)
    let st = src.stretched(1.2, 0.0);
    assert_eq!(st.len(), (n as f64 * 1.2).round() as usize);
    assert!(peak(&st.left) > 0.2);
    // destructive edits
    let norm = src.edit(EditOp::Normalize, 0, n);
    assert!((peak(&norm.left) - 0.98).abs() < 0.01);
    let cut = src.edit(EditOp::Delete, 0, n / 2);
    assert_eq!(cut.len(), n - n / 2);
    let rev = src.edit(EditOp::Reverse, 0, n);
    assert_eq!(rev.left[0], l[n - 1]);
    let fade = src.edit(EditOp::FadeIn, 0, n);
    assert_eq!(fade.left[0], 0.0);
}

#[test]
fn tempo_detection_from_names_and_lengths() {
    assert_eq!(audio::guess_bpm_from_name("Funky Drums 95bpm"), Some(95.0));
    assert_eq!(audio::guess_bpm_from_name("loop_128_BPM_Am"), Some(128.0));
    assert_eq!(audio::guess_bpm_from_name("vocal take"), None);
    // 2 seconds = 1 bar at 120 BPM
    assert_eq!(audio::guess_bpm_from_length(2.0), Some(120.0));
}

#[test]
fn midi_files_round_trip() {
    let notes = vec![
        Note { pitch: 60, start: 0.0, length: 1.0, velocity: 100 },
        Note { pitch: 64, start: 1.0, length: 0.5, velocity: 90 },
        Note { pitch: 67, start: 1.5, length: 0.25, velocity: 80 },
    ];
    let p = tmp("rt.mid");
    crate::midi::export_file(&p, 97.0, &[("Lead".into(), notes.clone())]).unwrap();
    let m = crate::midi::import_file(&p).unwrap();
    assert!((m.bpm.unwrap() - 97.0).abs() < 0.01);
    assert_eq!(m.tracks.len(), 1);
    assert_eq!(m.tracks[0].name, "Lead");
    assert_eq!(m.tracks[0].notes, notes);
}

fn plugin_io_test(dev: &mut crate::device::Device, expect_change: bool) -> (Vec<f32>, Vec<f32>) {
    dev.processor.prepare(SR, 512);
    let inl = noise(48000, 3);
    let inr = noise(48000, 4);
    let (mut l, mut r) = (inl.clone(), inr.clone());
    for (cl, cr) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        dev.processor.process(&ctx(), &[], cl, cr);
    }
    assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
    if expect_change {
        assert!(l != inl, "plug-in did not touch the audio");
    }
    (l, inl)
}

#[test]
fn vst2_plugin_hosting() {
    let path = std::env::var_os("WAVESMITH_TEST_VST2")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::platform::home_dir().join(".vst/librnnoise_stereo.so"));
    if !path.exists() {
        eprintln!("skipping: no VST2 test plug-in at {}", path.display());
        return;
    }
    let mut dev = crate::plugin::vst2::load(&path).expect("load VST2");
    assert!(!dev.control.name().is_empty());
    assert!(!dev.control.is_instrument());
    let n = dev.control.param_count();
    eprintln!("VST2 '{}' with {n} params", dev.control.name());
    for i in 0..n {
        let _ = dev.control.param_info(i);
        let _ = dev.control.param_display(i);
    }
    let (out, _) = plugin_io_test(&mut dev, true);
    // RNNoise suppresses white noise heavily
    eprintln!("VST2 output peak {}", peak(&out));
    let st = dev.control.save_state();
    assert!(!st.is_empty());
    dev.control.load_state(&st);
}

#[test]
fn vst3_plugin_hosting() {
    let Some(path) = std::env::var_os("WAVESMITH_TEST_VST3").map(PathBuf::from) else {
        eprintln!("skipping: set WAVESMITH_TEST_VST3 to a .vst3 bundle");
        return;
    };
    let infos = crate::plugin::vst3::scan(&path).expect("scan VST3");
    let info = &infos[0];
    let mut dev = crate::plugin::vst3::load(&path, &info.class_id).expect("load VST3");
    assert_eq!(dev.control.name(), info.name);
    let n = dev.control.param_count();
    assert!(n >= 1, "expected parameters");
    eprintln!("VST3 '{}' params: {:?}", info.name, (0..n).map(|i| dev.control.param_info(i).name).collect::<Vec<_>>());
    // unity gain first: output == input
    let (out, inp) = plugin_io_test(&mut dev, false);
    let err = out.iter().zip(&inp).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(err < 1e-6, "unity gain mismatch {err}");
    // parameter change from the UI side must reach the audio processor
    dev.control.set_param(0, 0.25);
    assert!((dev.control.get_param(0) - 0.25).abs() < 1e-6);
    let mut l = noise(512, 9);
    let mut r = noise(512, 10);
    let orig = l.clone();
    dev.processor.process(&ctx(), &[], &mut l, &mut r);
    for (a, b) in l.iter().zip(&orig) {
        assert!((a - b * 0.25).abs() < 1e-6, "gain parameter not applied: {a} vs {}", b * 0.25);
    }
    let st = dev.control.save_state();
    dev.control.load_state(&st);
    eprintln!("VST3 display of param 0: {}", dev.control.param_display(0));
}


/// Full session test through the real `App` (opens the audio engine if a device exists).
#[test]
fn session_save_load_undo_and_render() {
    use crate::app::App;
    use crate::model::ClipContent;
    let mut app = App::new();
    assert_eq!(app.project.tracks.len(), 3, "demo project");
    // tweak a synth parameter so we can check plug-in/device state persistence
    let synth = app.project.tracks[1].instrument.as_ref().unwrap().control.clone().unwrap();
    synth.set_param(6, 0.3125);

    // Acid-style import: a 2.4 s loop named "..._100bpm" = 4 beats at 100 BPM
    let n = (48000.0 * 2.4) as usize;
    let l: Vec<f32> = (0..n).map(|i| if i % 12000 == 0 { 0.9 } else { 0.0 }).collect();
    let wav = tmp("drums_100bpm.wav");
    audio::write_file(&wav, ExportFormat::Wav24, 48000, &l, &l).unwrap();
    app.import_audio_at(&wav, None, 0.0);
    assert_eq!(app.project.tracks.len(), 4);
    let t = app.project.tracks.last().unwrap().clone();
    let c = t.clips[0].clone();
    let ClipContent::Audio(a) = &c.content else { panic!("audio clip expected") };
    assert!(a.stretch && a.looped, "loop should be tempo-synced");
    assert!((a.source_bpm - 100.0).abs() < 1e-9);
    assert!((c.length - 4.0).abs() < 1e-6, "4 beats, got {}", c.length);
    // stretched render at 120 BPM is 2.0 s long
    let r = app.clip_renders.get(&c.id).unwrap();
    assert!((r.duration_secs() - 2.0).abs() < 0.01, "stretched length {}", r.duration_secs());
    // tempo change re-stretches
    app.set_bpm(150.0);
    let r = app.clip_renders.get(&c.id).unwrap();
    assert!((r.duration_secs() - 1.6).abs() < 0.01, "re-stretched length {}", r.duration_secs());

    // undo / redo of a clip deletion
    let (tid, cid) = (t.id, c.id);
    app.push_undo();
    app.project.track_mut(tid).unwrap().clips.clear();
    app.do_undo();
    assert!(app.project.track(tid).unwrap().clip(cid).is_some(), "undo restores the clip");
    app.do_redo();
    assert!(app.project.track(tid).unwrap().clips.is_empty(), "redo removes it again");
    app.do_undo();

    // channel options (arp + chord) on the synth track
    let synth_id = app.project.tracks[1].id;
    let mut ch = app.project.tracks[1].channel;
    ch.arp = 3;
    ch.chord = 7;
    ch.transpose = -5;
    let _ = app.update(crate::app::Message::ChannelOpt(synth_id, ch));

    // save / load
    let proj = tmp("session.wsp");
    app.save_project_to(&proj).unwrap();
    let mut app2 = App::new();
    app2.open_project(&proj).unwrap();
    assert_eq!(app2.project.tracks.len(), 4);
    assert!((app2.project.bpm - 150.0).abs() < 1e-9);
    let synth2 = app2.project.tracks[1].instrument.as_ref().unwrap().control.clone().unwrap();
    assert!((synth2.get_param(6) - 0.3125).abs() < 1e-6, "device state restored");
    assert_eq!(app2.project.master.fx.len(), 1, "master limiter restored");
    assert_eq!(app2.pool.sources.len(), 1, "audio source reloaded");
    assert_eq!(app2.project.tracks[0].clips.len(), 1);
    assert_eq!(app2.project.tracks[1].channel, ch, "channel options saved");
    let sid = app2.project.tracks[1].id;
    let in_graph = app2.with_graph(|g| g.track_mut(sid).map(|t| t.channel));
    if let Some(c) = in_graph {
        assert_eq!(c, Some(ch), "channel options reach the audio graph");
    }

    // offline render through the real graph
    if app2.engine.is_some() {
        let out = tmp("render.wav");
        let task = app2.export_audio(out.clone()).expect("export started");
        let (tx, _rx) = std::sync::mpsc::channel();
        task.run(&tx, &|| {});
        let g = app2.engine.as_ref().unwrap().graph.clone();
        let t0 = std::time::Instant::now();
        while g.lock().is_none() {
            assert!(t0.elapsed().as_secs() < 30, "render timed out");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        let src = audio::load_file(&out).unwrap();
        let expect = app2.project.beats_to_secs(app2.project.end_beat()) + 2.0;
        assert!((src.duration_secs() - expect).abs() < 0.05, "render length {} vs {expect}", src.duration_secs());
        assert!(peak(&src.left) > 0.05, "render is silent");
        eprintln!("rendered {:.2}s, peak {:.3}", src.duration_secs(), peak(&src.left));
    }
}

/// Against a running Discord client: an invalid application ID must be reported
/// as rejected (Discord closes the handshake with "Invalid Client ID"), never as
/// connected. Skipped when no Discord IPC socket is available.
#[test]
fn discord_presence_reports_rejection() {
    use crate::discord::{Presence, Status};
    #[cfg(unix)]
    {
        let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
        if !std::path::Path::new(&dir).join("discord-ipc-0").exists() {
            eprintln!("skipping: Discord is not running");
            return;
        }
    }
    #[cfg(not(unix))]
    return;
    let p = Presence::start("123456789012345678");
    let t0 = std::time::Instant::now();
    loop {
        let st = p.status();
        match &st {
            Status::Rejected(m) => {
                eprintln!("Discord said: {m}");
                assert!(m.contains("Invalid Client ID"), "{m}");
                break;
            }
            Status::Connected => panic!("invalid ID reported as connected"),
            _ if t0.elapsed().as_secs() > 8 => panic!("no answer from Discord: {st:?}"),
            _ => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
}

/// Against a running Discord client: the built-in application ID must be
/// accepted and the presence published. Skipped when Discord is not running.
#[test]
fn discord_presence_connects_with_builtin_id() {
    use crate::discord::{Presence, Status, app_id};
    #[cfg(unix)]
    {
        let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
        if !std::path::Path::new(&dir).join("discord-ipc-0").exists() {
            eprintln!("skipping: Discord is not running");
            return;
        }
    }
    #[cfg(not(unix))]
    return;
    let id = app_id().expect("a valid application ID is built in");
    let p = Presence::start(id);
    let t0 = std::time::Instant::now();
    loop {
        match p.status() {
            Status::Connected => break,
            Status::Rejected(m) => panic!("Discord rejected the built-in ID: {m}"),
            st if t0.elapsed().as_secs() > 10 => panic!("no answer from Discord: {st:?}"),
            _ => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
    eprintln!("Discord accepted application {id}; presence published");
    std::thread::sleep(std::time::Duration::from_secs(3));
}

/// Dominant period (Hz) of a signal by normalized autocorrelation, 50..2000 Hz.
fn detect_pitch(x: &[f32], sr: f32) -> f32 {
    let (min_lag, max_lag) = ((sr / 2000.0) as usize, (sr / 50.0) as usize);
    let n = x.len() - max_lag;
    let energy: f32 = x[..n].iter().map(|v| v * v).sum::<f32>().max(1e-12);
    let corr = |lag: usize| x[..n].iter().zip(&x[lag..lag + n]).map(|(a, b)| a * b).sum::<f32>() / energy;
    let best = (min_lag..max_lag).map(|l| (l, corr(l))).fold((0, f32::MIN), |m, c| if c.1 > m.1 { c } else { m }).1;
    // shortest lag reaching 90% of the best peak = fundamental (avoids octave errors)
    let lag = (min_lag..max_lag).find(|&l| corr(l) >= best * 0.9 && corr(l) >= corr(l - 1) && corr(l) >= corr(l + 1)).unwrap_or(min_lag);
    // parabolic interpolation for sub-sample accuracy
    let (a, b, c) = (corr(lag - 1), corr(lag), corr(lag + 1));
    let denom = a - 2.0 * b + c;
    let frac = if denom.abs() > 1e-9 { (0.5 * (a - c) / denom).clamp(-0.5, 0.5) } else { 0.0 };
    sr / (lag as f32 + frac)
}

#[test]
fn new_instruments_play_in_tune_and_release() {
    // (id, MIDI note, expected fundamental in Hz)
    let cases = [
        ("trios", 69u8, 220.0f32), // osc 3 is one octave down
        ("ekeys", 69, 440.0),
        ("bassbox", 57, 110.0), // octave -1 by default
        ("fmop", 69, 440.0),
        ("organ", 69, 220.0), // 16' drawbar sounds an octave below
        ("superpad", 69, 440.0), // quiet sub an octave below does not dominate
        ("pluck", 69, 440.0),
    ];
    for (id, note, expect) in cases {
        let mut dev = dsp::create_builtin(id).unwrap_or_else(|| panic!("{id} not registered"));
        assert!(dev.control.is_instrument(), "{id} must be an instrument");
        dev.processor.prepare(SR, 512);
        let total = (SR * 4.0) as usize;
        let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
        let off_at = (SR * 1.0) as usize;
        for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
            let pos = k * 512;
            let mut ev = vec![];
            if pos == 0 {
                ev.push(MidiEvent::note_on(0, 0, note, 100));
            }
            if (pos..pos + 512).contains(&off_at) {
                ev.push(MidiEvent::note_off((off_at - pos) as u32, 0, note));
            }
            dev.processor.process(&ctx(), &ev, cl, cr);
        }
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()), "{id}: non-finite");
        let pk = peak(&l[..off_at]);
        assert!(pk > 0.02 && pk < 1.5, "{id}: level {pk}");
        // pitch, measured on a sustained window
        let win = &l[(SR * 0.3) as usize..(SR * 0.6) as usize];
        let f = detect_pitch(win, SR);
        let cents = 1200.0 * (f / expect).log2();
        eprintln!("{id:9} peak {pk:.2}  pitch {f:7.1} Hz (expected {expect}, {cents:+.0} ct)");
        assert!(cents.abs() < 35.0, "{id}: out of tune: {f} Hz vs {expect} Hz");
        // after release every voice must have stopped
        let tail = peak(&l[total - 4800..]);
        assert!(tail < 1e-3, "{id}: still sounding after release ({tail})");
    }
}

#[test]
fn new_instruments_handle_chords_and_mono_legato() {
    for id in ["trios", "ekeys", "fmop", "organ", "superpad", "pluck", "bassbox"] {
        let mut dev = dsp::create_builtin(id).unwrap();
        dev.processor.prepare(SR, 512);
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        let chord = [MidiEvent::note_on(0, 0, 60, 100), MidiEvent::note_on(0, 0, 64, 100), MidiEvent::note_on(0, 0, 67, 100)];
        dev.processor.process(&ctx(), &chord, &mut l, &mut r);
        for _ in 0..40 {
            l.iter_mut().for_each(|x| *x = 0.0);
            r.iter_mut().for_each(|x| *x = 0.0);
            dev.processor.process(&ctx(), &[], &mut l, &mut r);
        }
        assert!(peak(&l) > 0.01 && peak(&l) < 2.0, "{id}: chord level {}", peak(&l));
        dev.processor.all_notes_off();
    }
}

/// Renders a short demo phrase for every built-in instrument to WAV files.
/// Run with: WAVESMITH_DEMO_DIR=/some/dir cargo test render_instrument_demos -- --ignored
#[test]
#[ignore]
fn render_instrument_demos() {
    let dir = PathBuf::from(std::env::var("WAVESMITH_DEMO_DIR").expect("set WAVESMITH_DEMO_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    // (beat, note, length in beats) at 110 BPM: a small chord progression + melody
    let mut phrase: Vec<(f32, u8, f32)> = vec![];
    for (bar, root) in [57u8, 53, 48, 55].iter().enumerate() {
        let b = bar as f32 * 4.0;
        for n in [*root, root + 7, root + 12, root + 16] {
            phrase.push((b, n, 3.5));
        }
        for (i, m) in [0u8, 3, 7, 10].iter().enumerate() {
            phrase.push((b + i as f32, root + 24 + m, 0.45));
        }
    }
    let bass_line: Vec<(f32, u8, f32)> = [45u8, 45, 41, 41, 36, 36, 43, 43]
        .iter()
        .enumerate()
        .map(|(i, n)| (i as f32 * 2.0, *n, 1.6))
        .collect();
    let spb = SR * 60.0 / 110.0;
    for b in BUILTINS.iter().filter(|b| b.instrument && !matches!(b.id, "drums" | "sampler")) {
        let mut dev = dsp::create_builtin(b.id).unwrap();
        dev.processor.prepare(SR, 512);
        let notes = if matches!(b.id, "bassbox" | "bassgtr") { &bass_line } else { &phrase };
        let mut events: Vec<(usize, MidiEvent)> = vec![];
        for &(beat, n, len) in notes {
            events.push(((beat * spb) as usize, MidiEvent::note_on(0, 0, n, 100)));
            events.push((((beat + len) * spb) as usize, MidiEvent::note_off(0, 0, n)));
        }
        events.sort_by_key(|e| e.0);
        let total = (17.0 * spb) as usize + SR as usize * 2;
        let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
        let mut e = 0;
        for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
            let pos = k * 512;
            let mut block = vec![];
            while e < events.len() && events[e].0 < pos + 512 {
                let mut ev = events[e].1;
                ev.offset = (events[e].0.saturating_sub(pos)) as u32;
                block.push(ev);
                e += 1;
            }
            dev.processor.process(&ctx(), &block, cl, cr);
        }
        let path = dir.join(format!("{}.wav", b.name.replace(' ', "_")));
        audio::write_file(&path, ExportFormat::Wav16, SR as u32, &l, &r).unwrap();
        eprintln!("wrote {} (peak {:.2})", path.display(), peak(&l).max(peak(&r)));
    }
}

#[test]
fn factory_presets_are_valid() {
    use crate::device::{BuiltinControl, Curve};
    let mut total = 0;
    for b in BUILTINS.iter().filter(|b| b.instrument) {
        let bank = crate::presets::factory(b.id);
        assert!(bank.len() >= 4, "{}: only {} presets", b.name, bank.len());
        let dev = dsp::create_builtin(b.id).unwrap();
        let defs = dev.control.as_any().downcast_ref::<BuiltinControl>().unwrap().params.defs;
        let mut names = std::collections::HashSet::new();
        for p in bank {
            assert!(names.insert(p.name), "{}: duplicate preset name {}", b.name, p.name);
            for (k, v) in p.values {
                let d = defs.iter().find(|d| d.name == *k).unwrap_or_else(|| panic!("{} / {}: unknown parameter '{k}'", b.name, p.name));
                assert!(*v >= d.min - 1e-6 && *v <= d.max + 1e-6, "{} / {}: {k} = {v} outside {}..{}", b.name, p.name, d.min, d.max);
                if let Curve::Choice(opts) = d.curve {
                    assert!(v.fract() == 0.0 && (*v as usize) < opts.len(), "{} / {}: bad choice {k} = {v}", b.name, p.name);
                }
            }
            // apply -> capture round trip
            let unknown = crate::presets::apply(dev.control.as_ref(), p.values.iter().copied());
            assert!(unknown.is_empty());
            let cap = crate::presets::capture(dev.control.as_ref());
            for (k, v) in p.values {
                let got = cap[*k];
                assert!((got - v).abs() <= v.abs() * 1e-3 + 1e-3, "{} / {}: {k} {v} -> {got}", b.name, p.name);
            }
            total += 1;
        }
    }
    eprintln!("{total} factory presets validated");
    assert!(crate::presets::SUPER_PAD.len() >= 30);
}

#[test]
fn every_factory_preset_renders() {
    for b in BUILTINS.iter().filter(|b| b.instrument && b.id != "sampler") {
        for p in crate::presets::factory(b.id) {
            let mut dev = dsp::create_builtin(b.id).unwrap();
            crate::presets::apply(dev.control.as_ref(), p.values.iter().copied());
            dev.processor.prepare(SR, 512);
            let total = (SR * 12.0) as usize;
            let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
            let off = (SR * 1.5) as usize;
            // drums: a kick + snare + hat; others: a C-major triad
            let notes: &[u8] = if b.id == "drums" { &[36, 38, 42] } else { &[48, 52, 55] };
            for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
                let pos = k * 512;
                let mut ev = vec![];
                if pos == 0 {
                    ev.extend(notes.iter().map(|n| MidiEvent::note_on(0, 0, *n, 100)));
                }
                if (pos..pos + 512).contains(&off) {
                    ev.extend(notes.iter().map(|n| MidiEvent::note_off((off - pos) as u32, 0, *n)));
                }
                dev.processor.process(&ctx(), &ev, cl, cr);
            }
            let name = format!("{} / {}", b.name, p.name);
            assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()), "{name}: non-finite");
            let pk = peak(&l[..off + 4800]).max(peak(&r[..off + 4800]));
            assert!(pk > 0.02, "{name}: too quiet ({pk})");
            assert!(pk < 1.2, "{name}: too loud ({pk})");
            let tail = peak(&l[total - 4800..]).max(peak(&r[total - 4800..]));
            // gongs, tam-tams and cymbals ring on by nature (struck, no note-off
            // damping): they only have to be dying away, not silent
            let max_tail = if dsp::percussion::pads(b.id).is_some() { pk * 0.25 } else { 2e-3 };
            assert!(tail < max_tail, "{name}: still sounding 10 s after release ({tail})");
        }
    }
}

/// Renders every Super Pad preset (chord progression) to WAV files.
/// Run with: WAVESMITH_DEMO_DIR=/some/dir cargo test render_superpad_presets -- --ignored
#[test]
#[ignore]
fn render_superpad_presets() {
    let dir = PathBuf::from(std::env::var("WAVESMITH_DEMO_DIR").expect("set WAVESMITH_DEMO_DIR")).join("superpad");
    std::fs::create_dir_all(&dir).unwrap();
    let spb = SR * 60.0 / 100.0;
    for (i, p) in crate::presets::SUPER_PAD.iter().enumerate() {
        let mut dev = dsp::create_builtin("superpad").unwrap();
        crate::presets::apply(dev.control.as_ref(), p.values.iter().copied());
        dev.processor.prepare(SR, 512);
        let low = p.category == "Bass";
        let mut events: Vec<(usize, MidiEvent)> = vec![];
        for (bar, root) in [57u8, 53, 48, 55].iter().enumerate() {
            let start = (bar as f32 * 2.0 * spb) as usize;
            let end = ((bar as f32 * 2.0 + 1.8) * spb) as usize;
            let chord: Vec<u8> = if low { vec![root - 24] } else { vec![*root, root + 7, root + 12, root + 16] };
            for n in chord {
                events.push((start, MidiEvent::note_on(0, 0, n, 100)));
                events.push((end, MidiEvent::note_off(0, 0, n)));
            }
        }
        events.sort_by_key(|e| e.0);
        let total = (8.0 * spb) as usize + SR as usize * 3;
        let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
        let mut e = 0;
        for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
            let pos = k * 512;
            let mut block = vec![];
            while e < events.len() && events[e].0 < pos + 512 {
                let mut ev = events[e].1;
                ev.offset = events[e].0.saturating_sub(pos) as u32;
                block.push(ev);
                e += 1;
            }
            dev.processor.process(&ctx(), &block, cl, cr);
        }
        let file = format!("{:02} {} - {}.wav", i + 1, p.category.replace('&', "and"), p.name);
        audio::write_file(&dir.join(&file), ExportFormat::Wav16, SR as u32, &l, &r).unwrap();
    }
    eprintln!("wrote {} presets to {}", crate::presets::SUPER_PAD.len(), dir.display());
}

// ---------------------------------------------------------------- channel options

fn run_fx(o: &crate::midifx::ChannelOptions, blocks: &[(usize, Vec<MidiEvent>)], nblocks: usize) -> Vec<(usize, [u8; 3])> {
    let mut fx = crate::midifx::MidiFx::default();
    let mut out = vec![];
    for b in 0..nblocks {
        let ev: Vec<MidiEvent> = blocks.iter().filter(|(bi, _)| *bi == b).flat_map(|(_, e)| e.clone()).collect();
        for e in fx.process(o, &ev, 512, SR, 120.0) {
            out.push((b * 512 + e.offset as usize, e.data));
        }
    }
    out
}

fn assert_balanced(out: &[(usize, [u8; 3])]) {
    let mut on = [0i32; 128];
    for (_, d) in out {
        match d[0] & 0xF0 {
            0x90 if d[2] > 0 => on[d[1] as usize] += 1,
            0x80 | 0x90 => on[d[1] as usize] -= 1,
            _ => {}
        }
    }
    assert!(on.iter().all(|c| *c == 0), "unbalanced note on/off: {:?}", on.iter().enumerate().filter(|(_, c)| **c != 0).collect::<Vec<_>>());
}

#[test]
fn channel_options_transpose_chord_range() {
    use crate::midifx::ChannelOptions;
    let o = ChannelOptions { transpose: 12, chord: 1 /* major */, key_low: 40, key_high: 80, ..Default::default() };
    let out = run_fx(
        &o,
        &[
            (0, vec![MidiEvent::note_on(10, 0, 60, 100), MidiEvent::note_on(20, 0, 30, 100)]),
            (3, vec![MidiEvent::note_off(5, 0, 60), MidiEvent::note_off(6, 0, 30)]),
        ],
        5,
    );
    let ons: Vec<u8> = out.iter().filter(|(_, d)| d[0] & 0xF0 == 0x90).map(|(_, d)| d[1]).collect();
    assert_eq!(ons, vec![72, 76, 79], "C4 +12 as a major triad; 30 is outside the key range");
    assert!(out.iter().all(|(t, d)| if d[0] & 0xF0 == 0x90 { *t == 10 } else { *t == 3 * 512 + 5 }));
    assert_balanced(&out);
}

#[test]
fn channel_options_mono_and_velocity() {
    use crate::midifx::ChannelOptions;
    let o = ChannelOptions { mono: true, vel_curve: 3, vel_fixed: 90, ..Default::default() };
    let out = run_fx(
        &o,
        &[
            (0, vec![MidiEvent::note_on(0, 0, 60, 30)]),
            (1, vec![MidiEvent::note_on(0, 0, 64, 127)]),
            (2, vec![MidiEvent::note_off(0, 0, 64)]), // falls back to 60
            (3, vec![MidiEvent::note_off(0, 0, 60)]),
        ],
        5,
    );
    assert_eq!(
        out.iter().map(|(_, d)| (d[0] & 0xF0, d[1])).collect::<Vec<_>>(),
        vec![(0x90, 60), (0x80, 60), (0x90, 64), (0x80, 64), (0x90, 60), (0x80, 60)]
    );
    assert!(out.iter().filter(|(_, d)| d[0] & 0xF0 == 0x90).take(2).all(|(_, d)| d[2] == 90), "fixed velocity");
    assert_balanced(&out);
}

#[test]
fn arpeggiator_timing_and_patterns() {
    use crate::midifx::ChannelOptions;
    // 120 BPM, 1/16 => 0.125 s = 6000 samples per step, gate 50% => 3000
    for (mode, expect) in [(1u8, vec![60u8, 64, 67, 60]), (2, vec![67, 64, 60, 67]), (3, vec![60, 64, 67, 64])] {
        let o = ChannelOptions { arp: mode, arp_rate: 3, arp_gate: 50, ..Default::default() };
        let blocks = 4 * 6000 / 512 + 2;
        let out = run_fx(
            &o,
            &[(0, vec![MidiEvent::note_on(0, 0, 60, 100), MidiEvent::note_on(0, 0, 64, 100), MidiEvent::note_on(0, 0, 67, 100)]), (blocks, vec![])],
            blocks + 20,
        );
        let ons: Vec<(usize, u8)> = out.iter().filter(|(_, d)| d[0] & 0xF0 == 0x90).map(|(t, d)| (*t, d[1])).collect();
        assert_eq!(ons.iter().take(4).map(|o| o.1).collect::<Vec<_>>(), expect, "mode {mode}");
        for (i, (t, _)) in ons.iter().take(4).enumerate() {
            assert_eq!(*t, i * 6000, "mode {mode}: step {i} at {t}");
        }
        let first_off = out.iter().find(|(_, d)| d[0] & 0xF0 == 0x80).unwrap().0;
        assert_eq!(first_off, 3000, "gate 50%");
    }
    // octaves: 2 octaves of a single note alternate
    let o = ChannelOptions { arp: 1, arp_octaves: 2, ..Default::default() };
    let out = run_fx(&o, &[(0, vec![MidiEvent::note_on(0, 0, 60, 100)])], 30);
    let ons: Vec<u8> = out.iter().filter(|(_, d)| d[0] & 0xF0 == 0x90).map(|(_, d)| d[1]).take(3).collect();
    assert_eq!(ons, vec![60, 72, 60]);
    // releasing the keys stops the arpeggio and leaves nothing hanging
    let o = ChannelOptions { arp: 4, chord: 8, ..Default::default() };
    let out = run_fx(&o, &[(0, vec![MidiEvent::note_on(0, 0, 60, 100)]), (40, vec![MidiEvent::note_off(0, 0, 60)])], 80);
    assert!(out.iter().filter(|(_, d)| d[0] & 0xF0 == 0x90).count() > 3);
    assert!(out.iter().all(|(t, _)| *t < 41 * 512 + 6000), "arp kept running after release");
    assert_balanced(&out);
}

#[test]
fn acoustic_instruments_play_in_tune_and_release() {
    let cases: &[(&str, u8, f32)] = &[
        ("grandpiano", 69, 440.0),
        ("uprightpiano", 69, 440.0),
        ("acgtr", 64, 329.63),
        ("elgtr", 64, 329.63),
        ("bassgtr", 40, 82.41),
        ("violin", 69, 440.0),
        ("cello", 48, 130.81),
        ("strings", 60, 261.63),
        ("trumpet", 67, 392.0),
        ("trombone", 53, 174.61),
        ("brass", 60, 130.81),    // horns & trombones double an octave below
        ("clarinet", 62, 293.66),
        ("flute", 74, 587.33),
        ("woodwinds", 72, 523.25), // the quieter bassoon octave below does not dominate
        ("xylophone", 72, 523.25),
        ("atmos", 60, 261.63),
    ];
    for &(id, note, expect) in cases {
        let mut dev = dsp::create_builtin(id).unwrap_or_else(|| panic!("{id} not registered"));
        assert!(dev.control.is_instrument());
        dev.processor.prepare(SR, 512);
        let total = (SR * 9.0) as usize;
        let off_at = (SR * 1.0) as usize;
        let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
        for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
            let pos = k * 512;
            let mut ev = vec![];
            if pos == 0 {
                ev.push(MidiEvent::note_on(0, 0, note, 100));
            }
            if (pos..pos + 512).contains(&off_at) {
                ev.push(MidiEvent::note_off((off_at - pos) as u32, 0, note));
            }
            dev.processor.process(&ctx(), &ev, cl, cr);
        }
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()), "{id}: non-finite");
        let pk = peak(&l[..off_at]).max(peak(&r[..off_at]));
        // pitch on a sustained window (mono mix)
        let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a + b).collect();
        let (a, b) = if id == "xylophone" { (0.02, 0.2) } else { (0.3, 0.6) };
        let f = detect_pitch(&mono[(SR * a) as usize..(SR * b) as usize], SR);
        let cents = 1200.0 * (f / expect).log2();
        let tail = peak(&l[total - 4800..]).max(peak(&r[total - 4800..]));
        eprintln!("{id:12} peak {pk:.2}  pitch {f:7.1} Hz (expected {expect:7.2}, {cents:+4.0} ct)  tail {tail:.1e}");
        assert!(pk > 0.03 && pk < 1.5, "{id}: level {pk}");
        assert!(cents.abs() < 35.0, "{id}: out of tune: {f} Hz vs {expect} Hz");
        assert!(tail < 1e-3, "{id}: still sounding long after release ({tail})");
    }
}

/// Prints oscillation level and tuning of each raw waveguide model.
/// Run with: cargo test calibrate_waveguides -- --ignored --nocapture
#[test]
#[ignore]
fn calibrate_waveguides() {
    use crate::dsp::waveguide::*;
    let n = (SR * 1.2) as usize;
    let measure = |name: &str, note: u8, f: &mut dyn FnMut(usize) -> f32| {
        let out: Vec<f32> = (0..n).map(|i| f(i)).collect();
        let win = &out[(SR * 0.6) as usize..(SR * 1.1) as usize];
        let pk = peak(win);
        let expect = crate::dsp::midi_to_freq(note as f32);
        let p = if pk > 1e-4 { detect_pitch(win, SR) } else { 0.0 };
        eprintln!("{name:10} note {note:3} peak {pk:6.3} pitch {p:7.1} expect {expect:7.1} ({:+5.0} ct)", 1200.0 * (p / expect).log2());
    };
    for note in [43u8, 55, 67, 79, 91] {
        let mut b = BowedString::default();
        b.set(crate::dsp::midi_to_freq(note as f32), SR, 0.4, 0.5);
        measure("bowed", note, &mut |i| b.tick(0.18 * (i as f32 / 3000.0).min(1.0), 1.0));
    }
    for note in [50u8, 62, 74, 86] {
        let mut r = ReedBore::default();
        r.set(crate::dsp::midi_to_freq(note as f32), SR, false, 0.5);
        measure("clarinet", note, &mut |i| r.tick(0.6 * (i as f32 / 1000.0).min(1.0), 1.0));
        let mut o = ReedBore::default();
        o.set(crate::dsp::midi_to_freq(note as f32), SR, true, 0.5);
        measure("oboe", note, &mut |i| o.tick(0.6 * (i as f32 / 1000.0).min(1.0), 1.0));
    }
    for note in [60u8, 72, 84, 96] {
        for (jr, br) in [(0.32f32, 0.9f32), (0.45, 0.9), (0.55, 0.9), (0.45, 0.75)] {
            let mut j = AirJet::default();
            j.set(crate::dsp::midi_to_freq(note as f32), SR, jr);
            let mut rng = Rng(7);
            measure(&format!("flute{jr}/{br}"), note, &mut |i| {
                let b = br * (i as f32 / 2000.0).min(1.0);
                j.tick(b, rng.next() * 0.02 * b, 1.0)
            });
        }
    }
}

/// Parameter sweep for bowed / brass / high flute stability.
#[test]
#[ignore]
fn sweep_waveguides() {
    use crate::dsp::waveguide::*;
    let n = (SR * 1.0) as usize;
    let run = |f: &mut dyn FnMut(usize) -> f32, expect: f32| -> (f32, f32) {
        let out: Vec<f32> = (0..n).map(|i| f(i)).collect();
        let win = &out[(SR * 0.5) as usize..(SR * 0.95) as usize];
        let pk = peak(win);
        let p = if pk > 1e-4 { detect_pitch(win, SR) } else { 0.0 };
        (pk, 1200.0 * (p / expect).log2())
    };
    for note in [43u8, 55, 60, 67, 72, 79] {
        let f = crate::dsp::midi_to_freq(note as f32);
        let mut line = format!("bowed {note}: ");
        for pos in [0.1f32, 0.4, 0.7] {
            for pr in [0.3f32, 0.6, 0.9] {
                let mut b = BowedString::default();
                b.set(f, SR, pos, pr);
                let (pk, c) = run(&mut |i| b.tick(0.18 * (i as f32 / 3000.0).min(1.0), 1.0), f);
                line += &format!("[{pos}/{pr}:{c:+.0}{}] ", if pk < 0.01 { "!" } else { "" });
            }
        }
        eprintln!("{line}");
    }
    for note in [84u8, 88, 91, 96] {
        let f = crate::dsp::midi_to_freq(note as f32);
        let mut line = format!("flute {note}: ");
        for jr in [0.2f32, 0.25, 0.3, 0.38] {
            let mut j = AirJet::default();
            j.set(f, SR, jr);
            let mut rng = Rng(7);
            let (pk, c) = run(&mut |i| { let b = 0.9 * (i as f32 / 2000.0).min(1.0); j.tick(b, rng.next() * 0.02 * b, 1.0) }, f);
            line += &format!("[{jr}: {pk:.2} {c:+.0}] ");
        }
        eprintln!("{line}");
    }
}

#[test]
#[ignore]
fn sweep_bowed_range() {
    use crate::dsp::waveguide::*;
    let n = (SR * 1.0) as usize;
    let mut bad = vec![];
    let mut worst = 0.0f32;
    for note in 36u8..=96 {
        let f = crate::dsp::midi_to_freq(note as f32);
        for pr in [0.8f32, 0.9, 1.0] {
            let mut b = BowedString::default();
            b.set(f, SR, 0.4, pr);
            let out: Vec<f32> = (0..n).map(|i| b.tick(0.18 * (i as f32 / 3000.0).min(1.0), 1.0)).collect();
            let win = &out[(SR * 0.5) as usize..(SR * 0.95) as usize];
            let c = 1200.0 * (detect_pitch(win, SR) / f).log2();
            if c.abs() > 30.0 || peak(win) < 0.01 {
                bad.push((note, pr, c as i32));
            } else {
                worst = worst.max(c.abs());
            }
        }
    }
    eprintln!("bowed C2..C7: worst in-tune error {worst:.0} ct; failures {bad:?}");
}

#[test]
#[ignore]
fn sweep_bowed_curve() {
    use crate::dsp::waveguide::*;
    let n = (SR * 1.0) as usize;
    let mut line = String::new();
    for note in (36u8..=94).step_by(3) {
        let f = crate::dsp::midi_to_freq(note as f32);
        let mut b = BowedString::default();
        b.set(f, SR, 0.4, 0.95);
        let out: Vec<f32> = (0..n).map(|i| b.tick(0.18 * (i as f32 / 3000.0).min(1.0), 1.0)).collect();
        let win = &out[(SR * 0.5) as usize..(SR * 0.95) as usize];
        let c = 1200.0 * (detect_pitch(win, SR) / f).log2();
        line += &format!("{note}:{c:+.0} (P={:.1}) ", SR / f);
    }
    eprintln!("{line}");
}

#[test]
#[ignore]
fn sweep_flute_schedule() {
    use crate::dsp::waveguide::*;
    let n = (SR * 1.0) as usize;
    let mut line = String::new();
    for note in 60u8..=86 {
        let f = crate::dsp::midi_to_freq(note as f32);
        let jr = 0.55;
        let mut j = AirJet::default();
        j.set(f, SR, jr);
        let mut rng = Rng(7);
        let out: Vec<f32> = (0..n).map(|i| { let b = 0.9 * (i as f32 / 2000.0).min(1.0); j.tick(b, rng.next() * 0.03 * b, 1.0) }).collect();
        let win = &out[(SR * 0.5) as usize..(SR * 0.95) as usize];
        let c = 1200.0 * (detect_pitch(win, SR) / f).log2();
        line += &format!("{note}:{c:+.0} ");
    }
    eprintln!("{line}");
}

#[test]
#[ignore]
fn probe_flute_sustain() {
    for id in ["flute", "woodwinds"] {
        for note in [48u8, 55, 60, 64, 67, 72, 79, 86] {
            let mut dev = dsp::create_builtin(id).unwrap();
            dev.processor.prepare(SR, 512);
            let total = (SR * 6.0) as usize;
            let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
            for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
                let ev = if k == 0 { vec![MidiEvent::note_on(0, 0, note, 100)] } else if k == (SR as usize / 512) { vec![MidiEvent::note_off(0, 0, note)] } else { vec![] };
                dev.processor.process(&ctx(), &ev, cl, cr);
            }
            let mut line = format!("{id} {note}: ");
            let held = (l[(SR * 0.5) as usize..(SR * 0.95) as usize].iter().map(|x| x * x).sum::<f32>() / (SR * 0.45)).sqrt();
            let off = (SR as usize / 512) * 512;
            for db in [-20.0f32, -40.0] {
                let th = held * 10f32.powf(db / 20.0);
                let mut last = off;
                for i in (off..total).step_by(256) {
                    let w = &l[i..(i + 256).min(total)];
                    if (w.iter().map(|x| x * x).sum::<f32>() / w.len() as f32).sqrt() > th { last = i; }
                }
                line += &format!("{db}dB@{:.0}ms ", (last - off) as f32 / SR * 1000.0);
            }
            for s in 0..0 {
                let w = &l[s * SR as usize..(s + 1) * SR as usize];
                let rms = (w.iter().map(|x| x * x).sum::<f32>() / w.len() as f32).sqrt();
                line += &format!("{rms:.3} ");
            }
            eprintln!("{line}");
        }
    }
}

#[test]
#[ignore]
fn probe_atmos_levels() {
    for tex in 0..crate::dsp::acoustic::ATMOS_TEXTURES.len() {
        let mut dev = dsp::create_builtin("atmos").unwrap();
        crate::presets::apply(dev.control.as_ref(), [("Texture", tex as f32), ("Attack", 0.3)]);
        dev.processor.prepare(SR, 512);
        let total = (SR * 5.0) as usize;
        let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
        for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
            let ev = if k == 0 { [48u8, 55, 60, 63].iter().map(|n| MidiEvent::note_on(0, 0, *n, 100)).collect() } else { vec![] };
            dev.processor.process(&ctx(), &ev, cl, cr);
        }
        let w = &l[SR as usize..];
        let rms = (w.iter().map(|x| x * x).sum::<f32>() / w.len() as f32).sqrt();
        eprintln!("{:<11} rms {rms:.3} peak {:.3}", crate::dsp::acoustic::ATMOS_TEXTURES[tex], peak(&l).max(peak(&r)));
    }
}

#[test]
#[ignore]
fn probe_preset_levels() {
    for id in ["flute"] {
        for p in crate::presets::factory(id) {
            let mut dev = dsp::create_builtin(id).unwrap();
            crate::presets::apply(dev.control.as_ref(), p.values.iter().copied());
            dev.processor.prepare(SR, 512);
            let total = (SR * 3.0) as usize;
            let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
            let notes: &[u8] = if p.name.contains("Bass") { &[36] } else { &[57, 60, 64] };
            for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
                let ev = if k == 0 { notes.iter().map(|n| MidiEvent::note_on(0, 0, *n, 100)).collect() } else { vec![] };
                dev.processor.process(&ctx(), &ev, cl, cr);
            }
            let rms = (l.iter().map(|x| x * x).sum::<f32>() / l.len() as f32).sqrt();
            eprintln!("{id:<8} {:<22} rms {rms:.3} peak {:.2}", p.name, peak(&l).max(peak(&r)));
        }
    }
}

/// Prints peak / rms / ring time of every percussion pad.
#[test]
#[ignore]
fn probe_perc_pads() {
    for id in ["worldperc", "orchperc", "ethnicperc"] {
        for (note, name) in dsp::percussion::pads(id).unwrap() {
            let mut dev = dsp::create_builtin(id).unwrap();
            dev.processor.prepare(SR, 512);
            let total = (SR * 8.0) as usize;
            let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
            for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
                let ev = if k == 0 { vec![MidiEvent::note_on(0, 0, note, 100)] } else { vec![] };
                dev.processor.process(&ctx(), &ev, cl, cr);
            }
            let pk = peak(&l).max(peak(&r));
            let n = (SR * 0.25) as usize;
            let rms = (l[..n].iter().map(|x| x * x).sum::<f32>() / n as f32).sqrt();
            let ring = l.iter().rposition(|x| x.abs() > 1e-3).unwrap_or(0) as f32 / SR;
            assert!(l.iter().all(|x| x.is_finite()));
            eprintln!("{id:<10} {note:>3} {name:<20} peak {pk:.2} rms250 {rms:.3} ring {ring:.2}s");
        }
    }
}

#[test]
fn sample_categories_from_names() {
    use crate::samples::{Category as C, classify};
    for (name, want) in [
        ("Kicks/kick_01.wav", C::Kick),
        ("808 BD hard.wav", C::Kick),
        ("Snares & Claps/clap 3.wav", C::Snare),
        ("Hi-Hats/closed hat.wav", C::HiHat),
        ("Drum Loops/funk 98bpm.wav", C::Loop),
        ("perc/tambourine.wav", C::Percussion),
        ("Orchestral/Tam-Tam.wav", C::Cymbal),
        ("Bass/Sub Bass C1.wav", C::Bass),
        ("Melodic/Piano C4.wav", C::Melodic),
        ("FX/riser long.wav", C::Fx),
        ("Vocals/vox chop.wav", C::Vocal),
        ("random thing.wav", C::Other),
    ] {
        assert_eq!(classify(name), want, "{name}");
    }
}

#[test]
fn factory_sample_library_renders() {
    let dir = tmp("factory-samples");
    let t = std::time::Instant::now();
    let n = crate::samples::generate_into(&dir).unwrap();
    let list = crate::samples::scan(&dir);
    eprintln!("{n} factory samples in {:.1}s", t.elapsed().as_secs_f32());
    assert_eq!(list.len(), n);
    assert!(n > 80, "{n}");
    for e in &list {
        let src = audio::load_file(&e.path).unwrap();
        assert!(src.duration_secs() > 0.05, "{} is empty", e.name);
        if e.folder.starts_with("Loops") {
            assert_eq!(e.category, crate::samples::Category::Loop, "{}", e.name);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Writes triangle hits (soft / normal / hard preset) to $WAVESMITH_DEMO_DIR for analysis.
#[test]
#[ignore]
fn render_triangle() {
    let dir = PathBuf::from(std::env::var("WAVESMITH_DEMO_DIR").expect("set WAVESMITH_DEMO_DIR"));
    for (tag, preset, vel) in [("soft", "Natural", 60u8), ("normal", "Natural", 100), ("hard", "Bright Sticks", 127)] {
        let mut dev = dsp::create_builtin("worldperc").unwrap();
        if let Some(p) = crate::presets::factory("worldperc").iter().find(|p| p.name == preset) {
            crate::presets::apply(dev.control.as_ref(), p.values.iter().copied());
        }
        dev.processor.prepare(SR, 512);
        let total = (SR * 4.0) as usize;
        let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
        for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
            let ev = if k == 0 { vec![MidiEvent::note_on(0, 0, 81, vel)] } else { vec![] };
            dev.processor.process(&ctx(), &ev, cl, cr);
        }
        audio::write_file(&dir.join(format!("triangle_{tag}.wav")), ExportFormat::Wav32F, SR as u32, &l, &r).unwrap();
    }
}
