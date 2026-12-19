//! Audio device management (cpal) and the handle used by the UI to access
//! the realtime graph.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;

use crate::device::AtomicF32;
use crate::graph::{EngineShared, Graph};
use crate::model::TrackShared;
use crate::plugin::HOST_TRANSPORT;

pub const MAX_BLOCK: usize = 512;

pub struct Engine {
    pub graph: Arc<Mutex<Option<Graph>>>,
    pub shared: Arc<EngineShared>,
    out_stream: Option<cpal::Stream>,
    in_stream: Option<cpal::Stream>,
    pub sample_rate: u32,
    pub input_rate: u32,
    pub output_name: String,
    pub input_name: String,
    pub rec_rx: Option<rtrb::Consumer<f32>>,
    pub input_peak: Arc<AtomicF32>,
    pub status: String,
}

/// Unique, human readable device label: "Name [pcm id]" (several ALSA PCMs share a name).
fn device_name(d: &cpal::Device) -> String {
    let name = d.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "Unknown device".into());
    match d.id() {
        Ok(id) => {
            let id = id.to_string();
            let short = id.split_once(':').map(|(_, r)| r.to_string()).unwrap_or(id);
            format!("{name} [{short}]")
        }
        Err(_) => name,
    }
}

fn device_pcm(d: &cpal::Device) -> String {
    d.id().map(|id| id.to_string().split_once(':').map(|(_, r)| r.to_string()).unwrap_or_default()).unwrap_or_default()
}

/// Shareable sound-server PCMs are preferred over raw hardware so that
/// input and output can run at the same time (raw `sysdefault`/`hw` devices
/// often fail with EIO in duplex while PipeWire/Pulse own the card).
const PREFERRED_PCMS: [&str; 3] = ["pipewire", "pulse", "default"];

fn preferred_device(host: &cpal::Host, output: bool) -> Option<cpal::Device> {
    let list: Vec<cpal::Device> = if output {
        host.output_devices().map(|i| i.collect()).unwrap_or_default()
    } else {
        host.input_devices().map(|i| i.collect()).unwrap_or_default()
    };
    for want in PREFERRED_PCMS {
        if let Some(d) = list.iter().find(|d| device_pcm(d) == want) {
            return Some(d.clone());
        }
    }
    if output { host.default_output_device() } else { host.default_input_device() }
}

fn buffer_size_for(cfg: &cpal::SupportedStreamConfig) -> cpal::BufferSize {
    const WANT: u32 = 1024;
    match cfg.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } if *min <= WANT && *max >= WANT => cpal::BufferSize::Fixed(WANT),
        _ => cpal::BufferSize::Default,
    }
}

pub fn list_devices() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let outs = host.output_devices().map(|it| it.map(|d| device_name(&d)).collect()).unwrap_or_default();
    let ins = host.input_devices().map(|it| it.map(|d| device_name(&d)).collect()).unwrap_or_default();
    (outs, ins)
}

fn pick_config(dev: &cpal::Device, output: bool) -> Option<cpal::SupportedStreamConfig> {
    let default = if output { dev.default_output_config().ok() } else { dev.default_input_config().ok() };
    if let Some(d) = &default {
        if d.sample_format() == cpal::SampleFormat::F32 {
            return default;
        }
    }
    // Look for an f32 configuration at a common sample rate.
    let ranges: Vec<cpal::SupportedStreamConfigRange> = if output {
        dev.supported_output_configs().map(|i| i.collect()).unwrap_or_default()
    } else {
        dev.supported_input_configs().map(|i| i.collect()).unwrap_or_default()
    };
    for rate in [48000u32, 44100, 96000] {
        for r in &ranges {
            if r.sample_format() == cpal::SampleFormat::F32 && r.min_sample_rate() <= rate && r.max_sample_rate() >= rate {
                return Some(r.with_sample_rate(rate));
            }
        }
    }
    default
}

impl Engine {
    /// Opens the audio devices. `graph` is reused when restarting devices.
    pub fn start(
        out_name: Option<&str>,
        in_name: Option<&str>,
        graph: Option<Graph>,
        master: Arc<TrackShared>,
    ) -> Result<Self, String> {
        let host = cpal::default_host();
        let out_dev = match out_name {
            Some(n) => host
                .output_devices()
                .map_err(|e| e.to_string())?
                .find(|d| device_name(d) == n)
                .or_else(|| preferred_device(&host, true)),
            None => preferred_device(&host, true),
        }
        .ok_or("No audio output device found")?;
        let out_cfg = pick_config(&out_dev, true).ok_or("Output device has no usable configuration")?;
        let sample_rate = out_cfg.sample_rate();
        let channels = out_cfg.channels() as usize;
        let format = out_cfg.sample_format();
        let mut config: cpal::StreamConfig = out_cfg.config();
        config.buffer_size = buffer_size_for(&out_cfg);

        let shared = graph.as_ref().map(|g| g.shared.clone()).unwrap_or_default();
        shared.sample_rate.store(sample_rate, Ordering::Relaxed);
        HOST_TRANSPORT.sample_rate.store(sample_rate, Ordering::Relaxed);
        HOST_TRANSPORT.block_size.store(MAX_BLOCK as u32, Ordering::Relaxed);

        let mut g = graph.unwrap_or_else(|| Graph::new(sample_rate as f32, MAX_BLOCK, master, shared.clone()));
        if g.sr != sample_rate as f32 {
            g.sr = sample_rate as f32;
            g.prepare_all();
        }

        // ---- input (microphone / line in) ----
        let mut status = String::new();
        let mut in_stream = None;
        let mut rec_rx = None;
        let mut input_rate = 0;
        let mut input_name = String::new();
        let input_peak = Arc::new(AtomicF32::new(0.0));
        let in_dev = match in_name {
            Some("") => None,
            Some(n) => host
                .input_devices()
                .ok()
                .and_then(|mut it| it.find(|d| device_name(d) == n))
                .or_else(|| preferred_device(&host, false)),
            None => preferred_device(&host, false),
        };
        g.input = None;
        if let Some(in_dev) = in_dev {
            match Self::open_input(&in_dev, sample_rate, input_peak.clone()) {
                Ok((stream, rate, rec, mon)) => {
                    input_rate = rate;
                    input_name = device_name(&in_dev);
                    rec_rx = Some(rec);
                    if rate == sample_rate {
                        g.input = Some(mon);
                    } else {
                        status = format!("Input runs at {rate} Hz (output {sample_rate} Hz): live monitoring disabled");
                    }
                    in_stream = Some(stream);
                }
                Err(e) => status = format!("Input unavailable: {e}"),
            }
        }

        let graph = Arc::new(Mutex::new(Some(g)));
        let gcb = graph.clone();
        let scb = shared.clone();
        let block_time = MAX_BLOCK as f32 / sample_rate as f32;
        let serr = shared.clone();
        let err_cb = move |_e: cpal::Error| {
            serr.xruns.fetch_add(1, Ordering::Relaxed);
        };
        let out_stream = match format {
            cpal::SampleFormat::F32 => out_dev.build_output_stream::<f32, _, _>(
                config.clone(),
                move |data: &mut [f32], _| {
                    let t0 = Instant::now();
                    match gcb.try_lock() {
                        Some(mut guard) => match guard.as_mut() {
                            Some(g) => g.render_interleaved(data, channels),
                            None => data.iter_mut().for_each(|x| *x = 0.0),
                        },
                        None => {
                            data.iter_mut().for_each(|x| *x = 0.0);
                            scb.xruns.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    let frames = (data.len() / channels.max(1)) as f32;
                    let load = t0.elapsed().as_secs_f32() / (frames / sample_rate as f32).max(block_time * 0.01);
                    scb.cpu.set(scb.cpu.get() * 0.9 + load * 0.1);
                },
                err_cb,
                None,
            ),
            cpal::SampleFormat::I16 => {
                let mut tmp: Vec<f32> = Vec::new();
                out_dev.build_output_stream::<i16, _, _>(
                    config.clone(),
                    move |data: &mut [i16], _| {
                        tmp.resize(data.len(), 0.0);
                        match gcb.try_lock() {
                            Some(mut guard) => match guard.as_mut() {
                                Some(g) => g.render_interleaved(&mut tmp, channels),
                                None => tmp.iter_mut().for_each(|x| *x = 0.0),
                            },
                            None => tmp.iter_mut().for_each(|x| *x = 0.0),
                        }
                        for (d, s) in data.iter_mut().zip(&tmp) {
                            *d = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                        }
                    },
                    err_cb,
                    None,
                )
            }
            other => return Err(format!("Unsupported output sample format {other:?}")),
        }
        .map_err(|e| format!("Cannot open output stream: {e}"))?;
        out_stream.play().map_err(|e| e.to_string())?;
        if let Some(s) = &in_stream {
            let _ = s.play();
        }

        Ok(Self {
            graph,
            shared,
            out_stream: Some(out_stream),
            in_stream,
            sample_rate,
            input_rate,
            output_name: device_name(&out_dev),
            input_name,
            rec_rx,
            input_peak,
            status,
        })
    }

    #[allow(clippy::type_complexity)]
    fn open_input(
        dev: &cpal::Device,
        want_rate: u32,
        peak: Arc<AtomicF32>,
    ) -> Result<(cpal::Stream, u32, rtrb::Consumer<f32>, rtrb::Consumer<f32>), String> {
        // Prefer the output rate so that monitoring works.
        let ranges: Vec<_> = dev.supported_input_configs().map(|i| i.collect()).unwrap_or_default();
        let cfg = ranges
            .iter()
            .find(|r: &&cpal::SupportedStreamConfigRange| {
                r.sample_format() == cpal::SampleFormat::F32 && r.min_sample_rate() <= want_rate && r.max_sample_rate() >= want_rate
            })
            .map(|r| r.with_sample_rate(want_rate))
            .or_else(|| pick_config(dev, false))
            .ok_or("no input configuration")?;
        if cfg.sample_format() != cpal::SampleFormat::F32 {
            return Err(format!("unsupported input format {:?}", cfg.sample_format()));
        }
        let rate = cfg.sample_rate();
        let ch = cfg.channels() as usize;
        let (mut rec_tx, rec_rx) = rtrb::RingBuffer::<f32>::new(rate as usize * 2 * 20);
        let (mut mon_tx, mon_rx) = rtrb::RingBuffer::<f32>::new(MAX_BLOCK * 16);
        let mut config: cpal::StreamConfig = cfg.config();
        config.buffer_size = buffer_size_for(&cfg);
        let stream = dev
            .build_input_stream::<f32, _, _>(
                config,
                move |data: &[f32], _| {
                    let mut pk = 0.0f32;
                    for frame in data.chunks(ch.max(1)) {
                        let l = frame[0];
                        let r = if ch > 1 { frame[1] } else { frame[0] };
                        pk = pk.max(l.abs()).max(r.abs());
                        if rec_tx.slots() >= 2 {
                            let _ = rec_tx.push(l);
                            let _ = rec_tx.push(r);
                        }
                        if mon_tx.slots() >= 2 {
                            let _ = mon_tx.push(l);
                            let _ = mon_tx.push(r);
                        }
                    }
                    peak.max(pk);
                },
                |_e| {},
                None,
            )
            .map_err(|e| e.to_string())?;
        Ok((stream, rate, rec_rx, mon_rx))
    }

    /// Runs `f` with exclusive access to the graph.
    pub fn with<R>(&self, f: impl FnOnce(&mut Graph) -> R) -> Option<R> {
        self.graph.lock().as_mut().map(f)
    }

    /// Stops the streams and returns the graph (for restarting with other devices).
    pub fn shutdown(mut self) -> Option<Graph> {
        self.out_stream = None;
        self.in_stream = None;
        self.graph.lock().take()
    }

    pub fn position(&self) -> i64 {
        self.shared.pos.load(Ordering::Relaxed)
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }
}
