//! In-memory audio sources: decoding, resampling, time-stretching, peaks,
//! destructive editing operations and file export.

use std::path::{Path, PathBuf};

/// Number of samples summarized by one waveform peak entry.
pub const PEAK_BLOCK: usize = 256;

/// A stereo audio buffer held in memory (mono files are duplicated).
#[derive(Clone)]
pub struct AudioSource {
    pub name: String,
    pub path: Option<PathBuf>,
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    /// (min, max) of the mono mix per [`PEAK_BLOCK`] samples.
    pub peaks: Vec<[f32; 2]>,
}

impl AudioSource {
    pub fn new(name: String, path: Option<PathBuf>, sample_rate: u32, left: Vec<f32>, right: Vec<f32>) -> Self {
        let mut s = Self { name, path, sample_rate, left, right, peaks: vec![] };
        s.compute_peaks();
        s
    }

    pub fn len(&self) -> usize {
        self.left.len()
    }

    pub fn is_empty(&self) -> bool {
        self.left.is_empty()
    }

    pub fn duration_secs(&self) -> f64 {
        self.len() as f64 / self.sample_rate as f64
    }

    #[inline]
    pub fn frame_lerp(&self, idx: usize, frac: f32) -> (f32, f32) {
        let n = self.left.len();
        if idx + 1 >= n {
            return if idx < n { (self.left[idx], self.right[idx]) } else { (0.0, 0.0) };
        }
        let l = self.left[idx] + (self.left[idx + 1] - self.left[idx]) * frac;
        let r = self.right[idx] + (self.right[idx + 1] - self.right[idx]) * frac;
        (l, r)
    }

    pub fn compute_peaks(&mut self) {
        self.peaks = self
            .left
            .chunks(PEAK_BLOCK)
            .zip(self.right.chunks(PEAK_BLOCK))
            .map(|(l, r)| {
                let mut mn = 0.0f32;
                let mut mx = 0.0f32;
                for (a, b) in l.iter().zip(r) {
                    let m = (a + b) * 0.5;
                    mn = mn.min(m);
                    mx = mx.max(m);
                }
                [mn, mx]
            })
            .collect();
    }

    /// Min/max of the mono mix over a sample range, using the peak cache for
    /// large ranges.
    pub fn range_peak(&self, start: usize, end: usize) -> (f32, f32) {
        let end = end.min(self.len());
        if start >= end {
            return (0.0, 0.0);
        }
        if end - start >= PEAK_BLOCK * 2 {
            let a = start / PEAK_BLOCK;
            let b = (end / PEAK_BLOCK).min(self.peaks.len());
            let mut mn = 0.0f32;
            let mut mx = 0.0f32;
            for p in &self.peaks[a..b.max(a + 1).min(self.peaks.len())] {
                mn = mn.min(p[0]);
                mx = mx.max(p[1]);
            }
            (mn, mx)
        } else {
            let mut mn = 0.0f32;
            let mut mx = 0.0f32;
            for i in start..end {
                let m = (self.left[i] + self.right[i]) * 0.5;
                mn = mn.min(m);
                mx = mx.max(m);
            }
            (mn, mx)
        }
    }

    /// Returns a copy resampled to `rate` (cubic Hermite interpolation).
    pub fn resampled(&self, rate: u32) -> AudioSource {
        if rate == self.sample_rate || self.is_empty() {
            return self.clone();
        }
        let ratio = self.sample_rate as f64 / rate as f64;
        let out_len = (self.len() as f64 / ratio).floor() as usize;
        let l = resample_channel(&self.left, ratio, out_len);
        let r = resample_channel(&self.right, ratio, out_len);
        AudioSource::new(self.name.clone(), self.path.clone(), rate, l, r)
    }

    /// Time-stretch by `factor` (output length = input length * factor) and
    /// transpose by `semitones`, using the Signalsmith Stretch library.
    pub fn stretched(&self, factor: f64, semitones: f32) -> AudioSource {
        if ((factor - 1.0).abs() < 1e-4 && semitones.abs() < 1e-3) || self.is_empty() {
            return self.clone();
        }
        let out_len = ((self.len() as f64) * factor).round().max(1.0) as usize;
        let (l, r) = stretch_impl(&self.left, &self.right, self.sample_rate, out_len, semitones);
        AudioSource::new(self.name.clone(), self.path.clone(), self.sample_rate, l, r)
    }

    #[allow(dead_code)]
    pub fn slice(&self, start: usize, end: usize) -> AudioSource {
        let end = end.min(self.len());
        let start = start.min(end);
        AudioSource::new(
            self.name.clone(),
            None,
            self.sample_rate,
            self.left[start..end].to_vec(),
            self.right[start..end].to_vec(),
        )
    }

    // ---- destructive edit operations (Audacity-style) ----

    /// Applies `op` to the range `[start, end)` and returns a new source.
    pub fn edit(&self, op: EditOp, start: usize, end: usize) -> AudioSource {
        let mut out = self.clone();
        out.path = None;
        let n = out.len();
        let (s, e) = (start.min(n), end.min(n));
        let len = e.saturating_sub(s);
        match op {
            EditOp::Normalize => {
                let peak = (s..e).fold(0.0f32, |m, i| m.max(out.left[i].abs()).max(out.right[i].abs()));
                if peak > 1e-6 {
                    let g = 0.98 / peak;
                    for i in s..e {
                        out.left[i] *= g;
                        out.right[i] *= g;
                    }
                }
            }
            EditOp::Gain(db) => {
                let g = crate::device::db_to_gain(db);
                for i in s..e {
                    out.left[i] *= g;
                    out.right[i] *= g;
                }
            }
            EditOp::FadeIn | EditOp::FadeOut => {
                for k in 0..len {
                    let t = k as f32 / len.max(1) as f32;
                    let g = if op == EditOp::FadeIn { t } else { 1.0 - t };
                    let g = g * g;
                    out.left[s + k] *= g;
                    out.right[s + k] *= g;
                }
            }
            EditOp::Reverse => {
                out.left[s..e].reverse();
                out.right[s..e].reverse();
            }
            EditOp::Invert => {
                for i in s..e {
                    out.left[i] = -out.left[i];
                    out.right[i] = -out.right[i];
                }
            }
            EditOp::Silence => {
                for i in s..e {
                    out.left[i] = 0.0;
                    out.right[i] = 0.0;
                }
            }
            EditOp::RemoveDc => {
                if len > 0 {
                    let ml = out.left[s..e].iter().sum::<f32>() / len as f32;
                    let mr = out.right[s..e].iter().sum::<f32>() / len as f32;
                    for i in s..e {
                        out.left[i] -= ml;
                        out.right[i] -= mr;
                    }
                }
            }
            EditOp::Delete => {
                out.left.drain(s..e);
                out.right.drain(s..e);
            }
            EditOp::Trim => {
                out.left = out.left[s..e].to_vec();
                out.right = out.right[s..e].to_vec();
            }
            EditOp::ToMono => {
                for i in s..e {
                    let m = (out.left[i] + out.right[i]) * 0.5;
                    out.left[i] = m;
                    out.right[i] = m;
                }
            }
            EditOp::SwapChannels => {
                for i in s..e {
                    std::mem::swap(&mut out.left[i], &mut out.right[i]);
                }
            }
        }
        out.compute_peaks();
        out
    }
}

/// High-quality stretch + transpose with Signalsmith Stretch.
#[cfg(feature = "stretch")]
fn stretch_impl(left: &[f32], right: &[f32], sr: u32, out_len: usize, semitones: f32) -> (Vec<f32>, Vec<f32>) {
    let mut st = signalsmith_stretch::Stretch::preset_default(2, sr);
    if semitones.abs() > 1e-3 {
        st.set_transpose_factor_semitones(semitones, None);
    }
    let input: Vec<f32> = left.iter().zip(right).flat_map(|(a, b)| [*a, *b]).collect();
    let mut output = vec![0.0f32; out_len * 2];
    st.exact(&input, &mut output);
    output.chunks_exact(2).map(|c| (c[0], c[1])).unzip()
}

/// Pure-Rust fallback (builds without the C++ library): transpose by
/// resampling, then time-stretch with windowed overlap-add.
#[cfg(not(feature = "stretch"))]
fn stretch_impl(left: &[f32], right: &[f32], _sr: u32, out_len: usize, semitones: f32) -> (Vec<f32>, Vec<f32>) {
    let pitch = 2f64.powf(semitones as f64 / 12.0);
    let (l, r) = if (pitch - 1.0).abs() > 1e-6 {
        let n = ((left.len() as f64) / pitch).max(1.0) as usize;
        (resample_channel(left, pitch, n), resample_channel(right, pitch, n))
    } else {
        (left.to_vec(), right.to_vec())
    };
    (ola_stretch(&l, out_len), ola_stretch(&r, out_len))
}

#[cfg(not(feature = "stretch"))]
fn ola_stretch(input: &[f32], out_len: usize) -> Vec<f32> {
    const N: usize = 2048;
    const HS: usize = N / 4;
    if input.is_empty() {
        return vec![0.0; out_len];
    }
    let ratio = input.len() as f64 / out_len.max(1) as f64;
    let window: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).collect();
    let mut out = vec![0.0f32; out_len + N];
    let mut norm = vec![0.0f32; out_len + N];
    let mut k = 0usize;
    while k * HS < out_len {
        let o = k * HS;
        let a = (o as f64 * ratio) as usize;
        for i in 0..N {
            let x = input.get(a + i).copied().unwrap_or(0.0);
            out[o + i] += x * window[i];
            norm[o + i] += window[i];
        }
        k += 1;
    }
    out.truncate(out_len);
    for (y, n) in out.iter_mut().zip(norm) {
        if n > 1e-3 {
            *y /= n;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EditOp {
    Normalize,
    Gain(f32),
    FadeIn,
    FadeOut,
    Reverse,
    Invert,
    Silence,
    RemoveDc,
    Delete,
    Trim,
    ToMono,
    SwapChannels,
}

fn resample_channel(input: &[f32], ratio: f64, out_len: usize) -> Vec<f32> {
    let n = input.len() as isize;
    let get = |i: isize| -> f32 { input[i.clamp(0, n - 1) as usize] };
    (0..out_len)
        .map(|k| {
            let pos = k as f64 * ratio;
            let i = pos.floor() as isize;
            let t = (pos - i as f64) as f32;
            let (y0, y1, y2, y3) = (get(i - 1), get(i), get(i + 1), get(i + 2));
            let c0 = y1;
            let c1 = 0.5 * (y2 - y0);
            let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
            let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
            ((c3 * t + c2) * t + c1) * t + c0
        })
        .collect()
}

/// Decodes any supported audio file (WAV, FLAC, MP3, OGG, AAC/M4A, AIFF...).
pub fn load_file(path: &Path) -> Result<AudioSource, String> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error as SymErr;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("Unsupported format: {e}"))?;
    let track = format.default_track(TrackType::Audio).ok_or("No audio track")?;
    let track_id = track.id;
    let params = track.codec_params.as_ref().and_then(|c| c.audio()).ok_or("No audio track")?;
    let mut sample_rate = params.sample_rate.unwrap_or(44100);
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| format!("Unsupported codec: {e}"))?;
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut interleaved: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymErr::IoError(_)) | Err(SymErr::ResetRequired) => break,
            Err(e) => return Err(e.to_string()),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                sample_rate = decoded.spec().rate();
                let ch = decoded.spec().channels().count().max(1);
                interleaved.resize(decoded.samples_interleaved(), 0.0);
                decoded.copy_to_slice_interleaved(&mut interleaved);
                for frame in interleaved.chunks_exact(ch) {
                    left.push(frame[0]);
                    right.push(if ch > 1 { frame[1] } else { frame[0] });
                }
            }
            Err(SymErr::DecodeError(_)) => continue,
            Err(SymErr::IoError(_)) => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    if left.is_empty() {
        return Err("File contains no audio".into());
    }
    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Audio".into());
    Ok(AudioSource::new(name, Some(path.to_path_buf()), sample_rate, left, right))
}

/// Tries to guess a loop tempo from a file name like `drums_120bpm.wav` or `loop 95 BPM`.
pub fn guess_bpm_from_name(name: &str) -> Option<f64> {
    let lower = name.to_lowercase();
    let idx = lower.find("bpm")?;
    let before = lower[..idx].trim_end_matches([' ', '_', '-']);
    let digits: String = before.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let digits: String = digits.chars().rev().collect();
    let v: f64 = digits.parse().ok()?;
    (40.0..=300.0).contains(&v).then_some(v)
}

/// Estimates a loop's tempo from its length, assuming a whole number of bars
/// of 4/4 between 70 and 180 BPM (Acid-style loop detection).
pub fn guess_bpm_from_length(secs: f64) -> Option<f64> {
    if secs < 0.5 || secs > 40.0 {
        return None;
    }
    for beats in [4.0, 8.0, 16.0, 2.0, 32.0, 1.0] {
        let bpm = 60.0 * beats / secs;
        if (70.0..=180.0).contains(&bpm) {
            let rounded = (bpm * 10.0).round() / 10.0;
            // only accept tempos close to an integer
            if (rounded - rounded.round()).abs() < 0.15 {
                return Some(rounded.round());
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Wav16,
    Wav24,
    Wav32F,
    Flac16,
    Flac24,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 5] = [Self::Wav16, Self::Wav24, Self::Wav32F, Self::Flac16, Self::Flac24];
    pub fn extension(self) -> &'static str {
        match self {
            Self::Flac16 | Self::Flac24 => "flac",
            _ => "wav",
        }
    }
}

impl std::fmt::Display for ExportFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Wav16 => "WAV 16-bit",
            Self::Wav24 => "WAV 24-bit",
            Self::Wav32F => "WAV 32-bit float",
            Self::Flac16 => "FLAC 16-bit",
            Self::Flac24 => "FLAC 24-bit",
        })
    }
}

/// Writes interleaved-by-channel stereo audio to a file.
pub fn write_file(path: &Path, fmt: ExportFormat, sr: u32, left: &[f32], right: &[f32]) -> Result<(), String> {
    match fmt {
        ExportFormat::Wav16 | ExportFormat::Wav24 | ExportFormat::Wav32F => {
            let (bits, float) = match fmt {
                ExportFormat::Wav16 => (16, false),
                ExportFormat::Wav24 => (24, false),
                _ => (32, true),
            };
            let spec = hound::WavSpec {
                channels: 2,
                sample_rate: sr,
                bits_per_sample: bits,
                sample_format: if float { hound::SampleFormat::Float } else { hound::SampleFormat::Int },
            };
            let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
            let scale = ((1i64 << (bits - 1)) - 1) as f32;
            for (l, r) in left.iter().zip(right) {
                for s in [*l, *r] {
                    if float {
                        w.write_sample(s).map_err(|e| e.to_string())?;
                    } else {
                        w.write_sample((s.clamp(-1.0, 1.0) * scale) as i32).map_err(|e| e.to_string())?;
                    }
                }
            }
            w.finalize().map_err(|e| e.to_string())
        }
        ExportFormat::Flac16 | ExportFormat::Flac24 => {
            use flacenc::component::BitRepr;
            use flacenc::error::Verify;
            let bits = if fmt == ExportFormat::Flac16 { 16 } else { 24 };
            let scale = ((1i64 << (bits - 1)) - 1) as f32;
            let samples: Vec<i32> = left
                .iter()
                .zip(right)
                .flat_map(|(l, r)| [(l.clamp(-1.0, 1.0) * scale) as i32, (r.clamp(-1.0, 1.0) * scale) as i32])
                .collect();
            let source = flacenc::source::MemSource::from_samples(&samples, 2, bits, sr as usize);
            // The parallel encoder of flacenc 0.5 writes non-increasing frame numbers,
            // which strict decoders reject; use the sequential path.
            let mut enc = flacenc::config::Encoder::default();
            enc.multithread = false;
            let config = enc.into_verified().map_err(|e| format!("{:?}", e.1))?;
            let mut stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
                .map_err(|e| format!("FLAC encode error: {e:?}"))?;
            // flacenc counts the (shorter) last frame in STREAMINFO's minimum block size;
            // the spec excludes it, and decoders such as symphonia then reject the
            // fixed-blocksize frames. Declare a true fixed block size.
            let _ = stream.stream_info_mut().set_block_sizes(config.block_size, config.block_size);
            let mut sink = flacenc::bitsink::ByteSink::new();
            stream.write(&mut sink).map_err(|e| format!("FLAC write error: {e:?}"))?;
            std::fs::write(path, sink.as_slice()).map_err(|e| e.to_string())
        }
    }
}

/// Saves a source as 32-bit float WAV (used for recordings and edited audio in projects).
pub fn save_source_wav(src: &AudioSource, path: &Path) -> Result<(), String> {
    write_file(path, ExportFormat::Wav32F, src.sample_rate, &src.left, &src.right)
}

pub fn is_audio_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(),
        Some("wav" | "flac" | "mp3" | "ogg" | "oga" | "m4a" | "aac" | "aif" | "aiff" | "caf" | "mka" | "webm")
    )
}

pub fn is_midi_file(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(), Some("mid" | "midi"))
}
