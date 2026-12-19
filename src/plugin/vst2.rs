//! VST 2.4 host implementation (Linux `.so` plugins), written directly
//! against the binary ABI of `AEffect`.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use libloading::Library;
use parking_lot::Mutex;

use super::editor_window;
use super::{HOST_TRANSPORT, PluginFormat, PluginInfo};
use crate::device::{Device, DeviceControl, DeviceFormat, MidiEvent, ParamInfo, ProcessCtx, Processor};

// ---- ABI ------------------------------------------------------------------

const MAGIC: i32 = i32::from_be_bytes(*b"VstP");

type HostCallback = extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
type DispatcherProc = extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
type ProcessProc = extern "C" fn(*mut AEffect, *const *const f32, *mut *mut f32, i32);
type SetParamProc = extern "C" fn(*mut AEffect, i32, f32);
type GetParamProc = extern "C" fn(*mut AEffect, i32) -> f32;
type MainProc = unsafe extern "C" fn(HostCallback) -> *mut AEffect;

#[repr(C)]
pub struct AEffect {
    magic: i32,
    dispatcher: DispatcherProc,
    _process: Option<ProcessProc>,
    set_parameter: SetParamProc,
    get_parameter: GetParamProc,
    num_programs: i32,
    num_params: i32,
    num_inputs: i32,
    num_outputs: i32,
    flags: i32,
    _resvd1: isize,
    _resvd2: isize,
    initial_delay: i32,
    _real_qualities: i32,
    _off_qualities: i32,
    _io_ratio: f32,
    _object: *mut c_void,
    _user: *mut c_void,
    unique_id: i32,
    version: i32,
    process_replacing: Option<ProcessProc>,
    _process_double_replacing: *mut c_void,
    _future: [u8; 56],
}

const EFF_OPEN: i32 = 0;
const EFF_CLOSE: i32 = 1;
const EFF_GET_PARAM_LABEL: i32 = 6;
const EFF_GET_PARAM_DISPLAY: i32 = 7;
const EFF_GET_PARAM_NAME: i32 = 8;
const EFF_SET_SAMPLE_RATE: i32 = 10;
const EFF_SET_BLOCK_SIZE: i32 = 11;
const EFF_MAINS_CHANGED: i32 = 12;
const EFF_EDIT_GET_RECT: i32 = 13;
const EFF_EDIT_OPEN: i32 = 14;
const EFF_EDIT_CLOSE: i32 = 15;
const EFF_EDIT_IDLE: i32 = 19;
const EFF_GET_CHUNK: i32 = 23;
const EFF_SET_CHUNK: i32 = 24;
const EFF_PROCESS_EVENTS: i32 = 25;
const EFF_GET_PLUG_CATEGORY: i32 = 35;
const EFF_GET_EFFECT_NAME: i32 = 45;
const EFF_GET_VENDOR_STRING: i32 = 47;
const EFF_GET_PRODUCT_STRING: i32 = 48;
const EFF_START_PROCESS: i32 = 71;
const EFF_STOP_PROCESS: i32 = 72;

const FLAG_HAS_EDITOR: i32 = 1;
const FLAG_CAN_REPLACING: i32 = 1 << 4;
const FLAG_PROGRAM_CHUNKS: i32 = 1 << 5;
const FLAG_IS_SYNTH: i32 = 1 << 8;

const MASTER_AUTOMATE: i32 = 0;
const MASTER_VERSION: i32 = 1;
const MASTER_CURRENT_ID: i32 = 2;
const MASTER_IDLE: i32 = 3;
const MASTER_WANT_MIDI: i32 = 6;
const MASTER_GET_TIME: i32 = 7;
const MASTER_IO_CHANGED: i32 = 13;
const MASTER_SIZE_WINDOW: i32 = 15;
const MASTER_GET_SAMPLE_RATE: i32 = 16;
const MASTER_GET_BLOCK_SIZE: i32 = 17;
const MASTER_GET_CURRENT_PROCESS_LEVEL: i32 = 23;
const MASTER_GET_AUTOMATION_STATE: i32 = 24;
const MASTER_GET_VENDOR_STRING: i32 = 32;
const MASTER_GET_PRODUCT_STRING: i32 = 33;
const MASTER_GET_VENDOR_VERSION: i32 = 34;
const MASTER_CAN_DO: i32 = 37;
const MASTER_GET_LANGUAGE: i32 = 38;
const MASTER_UPDATE_DISPLAY: i32 = 42;
const MASTER_BEGIN_EDIT: i32 = 43;
const MASTER_END_EDIT: i32 = 44;

#[repr(C)]
#[derive(Clone, Copy)]
struct VstMidiEvent {
    kind: i32,
    byte_size: i32,
    delta_frames: i32,
    flags: i32,
    note_length: i32,
    note_offset: i32,
    midi_data: [u8; 4],
    detune: i8,
    note_off_velocity: u8,
    _reserved1: u8,
    _reserved2: u8,
}

const MAX_EVENTS: usize = 1024;

#[repr(C)]
struct VstEvents {
    num_events: i32,
    _reserved: isize,
    events: [*mut VstMidiEvent; MAX_EVENTS],
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct VstTimeInfo {
    sample_pos: f64,
    sample_rate: f64,
    nano_seconds: f64,
    ppq_pos: f64,
    tempo: f64,
    bar_start_pos: f64,
    cycle_start_pos: f64,
    cycle_end_pos: f64,
    time_sig_numerator: i32,
    time_sig_denominator: i32,
    smpte_offset: i32,
    smpte_frame_rate: i32,
    samples_to_next_clock: i32,
    flags: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct ERect {
    top: i16,
    left: i16,
    bottom: i16,
    right: i16,
}

// ---- host callback --------------------------------------------------------

thread_local! {
    static TIME_INFO: std::cell::UnsafeCell<VstTimeInfo> = std::cell::UnsafeCell::new(VstTimeInfo::default());
}

/// Maps an AEffect pointer to its editor window so that plugins can request resizes.
static EDITOR_WINDOWS: Mutex<Option<HashMap<usize, u64>>> = Mutex::new(None);

fn copy_str(dst: *mut c_void, s: &str, max: usize) {
    if dst.is_null() {
        return;
    }
    let bytes = s.as_bytes();
    let n = bytes.len().min(max - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst as *mut u8, n);
        *(dst as *mut u8).add(n) = 0;
    }
}

extern "C" fn host_callback(effect: *mut AEffect, opcode: i32, index: i32, value: isize, ptr: *mut c_void, _opt: f32) -> isize {
    match opcode {
        MASTER_VERSION => 2400,
        MASTER_CURRENT_ID => 0,
        MASTER_IDLE | MASTER_AUTOMATE | MASTER_UPDATE_DISPLAY | MASTER_BEGIN_EDIT | MASTER_END_EDIT => 0,
        MASTER_WANT_MIDI => 1,
        MASTER_GET_TIME => TIME_INFO.with(|cell| {
            let t = &HOST_TRANSPORT;
            let sr = t.sample_rate.load(Ordering::Relaxed) as f64;
            let ppq = t.ppq();
            let num = t.sig_num.load(Ordering::Relaxed).max(1);
            let den = t.sig_den.load(Ordering::Relaxed).max(1);
            let beats_per_bar = num as f64 * 4.0 / den as f64;
            let info = VstTimeInfo {
                sample_pos: t.sample_pos.load(Ordering::Relaxed) as f64,
                sample_rate: sr,
                nano_seconds: 0.0,
                ppq_pos: ppq,
                tempo: t.tempo(),
                bar_start_pos: (ppq / beats_per_bar).floor() * beats_per_bar,
                cycle_start_pos: 0.0,
                cycle_end_pos: 0.0,
                time_sig_numerator: num as i32,
                time_sig_denominator: den as i32,
                smpte_offset: 0,
                smpte_frame_rate: 0,
                samples_to_next_clock: 0,
                flags: (if t.playing.load(Ordering::Relaxed) { 2 } else { 0 }) | (1 << 9) | (1 << 10) | (1 << 11) | (1 << 13),
            };
            unsafe { *cell.get() = info };
            cell.get() as isize
        }),
        MASTER_IO_CHANGED => 0,
        MASTER_SIZE_WINDOW => {
            if let Some(map) = EDITOR_WINDOWS.lock().as_ref() {
                if let Some(win) = map.get(&(effect as usize)) {
                    editor_window::resize_window(*win, index as u32, value as u32);
                    return 1;
                }
            }
            0
        }
        MASTER_GET_SAMPLE_RATE => HOST_TRANSPORT.sample_rate.load(Ordering::Relaxed) as isize,
        MASTER_GET_BLOCK_SIZE => HOST_TRANSPORT.block_size.load(Ordering::Relaxed) as isize,
        MASTER_GET_CURRENT_PROCESS_LEVEL => 0,
        MASTER_GET_AUTOMATION_STATE => 1,
        MASTER_GET_VENDOR_STRING => {
            copy_str(ptr, "Wavesmith", 64);
            1
        }
        MASTER_GET_PRODUCT_STRING => {
            copy_str(ptr, "Wavesmith DAW", 64);
            1
        }
        MASTER_GET_VENDOR_VERSION => 100,
        MASTER_GET_LANGUAGE => 1,
        MASTER_CAN_DO => {
            if ptr.is_null() {
                return 0;
            }
            let s = unsafe { CStr::from_ptr(ptr as *const c_char) }.to_string_lossy();
            match s.as_ref() {
                "sendVstEvents" | "sendVstMidiEvent" | "sendVstTimeInfo" | "receiveVstEvents" | "receiveVstMidiEvent"
                | "sizeWindow" | "supplyIdle" | "supportShell" => 1,
                _ => 0,
            }
        }
        _ => 0,
    }
}

// ---- instance -------------------------------------------------------------

/// Resolves the loadable binary: macOS `.vst` bundles keep it in `Contents/MacOS`.
fn binary_path(path: &Path) -> std::path::PathBuf {
    if path.is_dir() {
        let dir = path.join("Contents").join("MacOS");
        let stem = path.file_stem().unwrap_or_default();
        let candidate = dir.join(stem);
        if candidate.exists() {
            return candidate;
        }
        if let Ok(rd) = std::fs::read_dir(&dir) {
            if let Some(e) = rd.flatten().find(|e| e.path().is_file()) {
                return e.path();
            }
        }
        candidate
    } else {
        path.to_path_buf()
    }
}

struct Instance {
    effect: *mut AEffect,
    _lib: Library,
}

unsafe impl Send for Instance {}
unsafe impl Sync for Instance {}

impl Instance {
    fn load(path: &Path) -> Result<Self, String> {
        let bin = binary_path(path);
        unsafe {
            let lib = Library::new(&bin).map_err(|e| format!("cannot load {}: {e}", bin.display()))?;
            let main: MainProc = match lib.get::<MainProc>(b"VSTPluginMain\0") {
                Ok(f) => *f,
                Err(_) => match lib.get::<MainProc>(b"main_macho\0") {
                    Ok(f) => *f,
                    Err(_) => *lib.get::<MainProc>(b"main\0").map_err(|_| "not a VST2 plugin (no VSTPluginMain)".to_string())?,
                },
            };
            let effect = main(host_callback);
            if effect.is_null() || (*effect).magic != MAGIC {
                return Err("plugin returned an invalid AEffect".into());
            }
            let inst = Instance { effect, _lib: lib };
            inst.dispatch(EFF_OPEN, 0, 0, std::ptr::null_mut(), 0.0);
            Ok(inst)
        }
    }
    #[inline]
    fn dispatch(&self, op: i32, index: i32, value: isize, ptr: *mut c_void, opt: f32) -> isize {
        unsafe { ((*self.effect).dispatcher)(self.effect, op, index, value, ptr, opt) }
    }
    fn e(&self) -> &AEffect {
        unsafe { &*self.effect }
    }
    fn get_string(&self, op: i32, index: i32) -> String {
        let mut buf = [0u8; 256];
        self.dispatch(op, index, 0, buf.as_mut_ptr() as *mut c_void, 0.0);
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).trim().to_string()
    }
    fn is_synth(&self) -> bool {
        self.e().flags & FLAG_IS_SYNTH != 0 || self.dispatch(EFF_GET_PLUG_CATEGORY, 0, 0, std::ptr::null_mut(), 0.0) == 2
    }
    fn display_name(&self, path: &Path) -> String {
        let mut name = self.get_string(EFF_GET_EFFECT_NAME, 0);
        if name.is_empty() {
            name = self.get_string(EFF_GET_PRODUCT_STRING, 0);
        }
        if name.is_empty() {
            name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        }
        name
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.dispatch(EFF_STOP_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
        self.dispatch(EFF_MAINS_CHANGED, 0, 0, std::ptr::null_mut(), 0.0);
        self.dispatch(EFF_CLOSE, 0, 0, std::ptr::null_mut(), 0.0);
    }
}

pub fn scan(path: &Path) -> Result<PluginInfo, String> {
    let inst = Instance::load(path)?;
    Ok(PluginInfo {
        name: inst.display_name(path),
        vendor: inst.get_string(EFF_GET_VENDOR_STRING, 0),
        format: PluginFormat::Vst2,
        path: path.to_path_buf(),
        instrument: inst.is_synth(),
        class_id: String::new(),
    })
}

struct Shared {
    inst: Instance,
    name: String,
    instrument: bool,
    bypass: AtomicBool,
    editor: Mutex<Option<u64>>,
    /// Editor-side cached values for the generic UI (bits of f32).
    _last_touch: AtomicU64,
}

pub fn load(path: &Path) -> Result<Device, String> {
    let inst = Instance::load(path)?;
    if inst.e().flags & FLAG_CAN_REPLACING == 0 || inst.e().process_replacing.is_none() {
        return Err("plugin does not support processReplacing".into());
    }
    let name = inst.display_name(path);
    let instrument = inst.is_synth();
    let n_in = inst.e().num_inputs.max(0) as usize;
    let n_out = inst.e().num_outputs.max(0) as usize;
    let shared = Arc::new(Shared {
        inst,
        name,
        instrument,
        bypass: AtomicBool::new(false),
        editor: Mutex::new(None),
        _last_touch: AtomicU64::new(0),
    });
    let events = Box::new(VstEvents { num_events: 0, _reserved: 0, events: [std::ptr::null_mut(); MAX_EVENTS] });
    let proc = Vst2Processor {
        shared: shared.clone(),
        inputs: vec![vec![0.0; 1024]; n_in],
        outputs: vec![vec![0.0; 1024]; n_out.max(1)],
        midi: vec![
            VstMidiEvent {
                kind: 1,
                byte_size: std::mem::size_of::<VstMidiEvent>() as i32,
                delta_frames: 0,
                flags: 0,
                note_length: 0,
                note_offset: 0,
                midi_data: [0; 4],
                detune: 0,
                note_off_velocity: 0,
                _reserved1: 0,
                _reserved2: 0,
            };
            MAX_EVENTS
        ],
        events,
        active: false,
    };
    Ok(Device { processor: Box::new(proc), control: Arc::new(Vst2Control { shared }) })
}

// Raw pointers only reference memory owned by this struct.
unsafe impl Send for Vst2Processor {}

struct Vst2Processor {
    shared: Arc<Shared>,
    inputs: Vec<Vec<f32>>,
    outputs: Vec<Vec<f32>>,
    midi: Vec<VstMidiEvent>,
    events: Box<VstEvents>,
    active: bool,
}

impl Processor for Vst2Processor {
    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        let i = &self.shared.inst;
        if self.active {
            i.dispatch(EFF_STOP_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
            i.dispatch(EFF_MAINS_CHANGED, 0, 0, std::ptr::null_mut(), 0.0);
        }
        i.dispatch(EFF_SET_SAMPLE_RATE, 0, 0, std::ptr::null_mut(), sample_rate);
        i.dispatch(EFF_SET_BLOCK_SIZE, 0, max_block as isize, std::ptr::null_mut(), 0.0);
        i.dispatch(EFF_MAINS_CHANGED, 0, 1, std::ptr::null_mut(), 0.0);
        i.dispatch(EFF_START_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
        self.active = true;
        for b in self.inputs.iter_mut().chain(self.outputs.iter_mut()) {
            b.resize(max_block.max(1), 0.0);
        }
    }

    fn all_notes_off(&mut self) {
        // Delivered with the next block as CC 123 on all channels.
        let mut n = 0;
        for ch in 0..16u8 {
            self.midi[n].midi_data = [0xB0 | ch, 123, 0, 0];
            self.midi[n].delta_frames = 0;
            self.events.events[n] = &mut self.midi[n];
            n += 1;
        }
        self.events.num_events = n as i32;
        self.shared.inst.dispatch(EFF_PROCESS_EVENTS, 0, 0, &mut *self.events as *mut VstEvents as *mut c_void, 0.0);
    }

    fn process(&mut self, _ctx: &ProcessCtx, midi: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(self.outputs[0].len());
        if !midi.is_empty() {
            let count = midi.len().min(MAX_EVENTS);
            for (k, ev) in midi.iter().take(count).enumerate() {
                self.midi[k].delta_frames = ev.offset as i32;
                self.midi[k].midi_data = [ev.data[0], ev.data[1], ev.data[2], 0];
                self.events.events[k] = &mut self.midi[k];
            }
            self.events.num_events = count as i32;
            self.shared.inst.dispatch(EFF_PROCESS_EVENTS, 0, 0, &mut *self.events as *mut VstEvents as *mut c_void, 0.0);
        }
        let nin = self.inputs.len();
        if nin >= 1 {
            if nin == 1 {
                for i in 0..n {
                    self.inputs[0][i] = (l[i] + r[i]) * 0.5;
                }
            } else {
                self.inputs[0][..n].copy_from_slice(&l[..n]);
                self.inputs[1][..n].copy_from_slice(&r[..n]);
                for extra in self.inputs.iter_mut().skip(2) {
                    extra[..n].iter_mut().for_each(|x| *x = 0.0);
                }
            }
        }
        for o in &mut self.outputs {
            o[..n].iter_mut().for_each(|x| *x = 0.0);
        }
        let in_ptrs: [*const f32; 32] =
            std::array::from_fn(|k| self.inputs.get(k).map(|b| b.as_ptr()).unwrap_or(std::ptr::null()));
        let mut out_ptrs: [*mut f32; 32] =
            std::array::from_fn(|k| self.outputs.get_mut(k).map(|b| b.as_mut_ptr()).unwrap_or(std::ptr::null_mut()));
        let e = self.shared.inst.effect;
        if let Some(pr) = unsafe { (*e).process_replacing } {
            pr(e, in_ptrs.as_ptr(), out_ptrs.as_mut_ptr(), n as i32);
        }
        let o0 = &self.outputs[0];
        let o1 = self.outputs.get(1).unwrap_or(o0);
        if self.shared.instrument {
            for i in 0..n {
                l[i] += o0[i];
                r[i] += o1[i];
            }
        } else {
            l[..n].copy_from_slice(&o0[..n]);
            r[..n].copy_from_slice(&o1[..n]);
        }
    }
}

struct Vst2Control {
    shared: Arc<Shared>,
}

impl DeviceControl for Vst2Control {
    fn name(&self) -> String {
        self.shared.name.clone()
    }
    fn format(&self) -> DeviceFormat {
        DeviceFormat::Vst2
    }
    fn is_instrument(&self) -> bool {
        self.shared.instrument
    }
    fn param_count(&self) -> usize {
        self.shared.inst.e().num_params.max(0) as usize
    }
    fn param_info(&self, index: usize) -> ParamInfo {
        let mut name = self.shared.inst.get_string(EFF_GET_PARAM_NAME, index as i32);
        if name.is_empty() {
            name = format!("Param {}", index + 1);
        }
        ParamInfo { name, default: self.get_param(index) }
    }
    fn get_param(&self, index: usize) -> f32 {
        let e = self.shared.inst.effect;
        unsafe { ((*e).get_parameter)(e, index as i32) }
    }
    fn set_param(&self, index: usize, value: f32) {
        let e = self.shared.inst.effect;
        unsafe { ((*e).set_parameter)(e, index as i32, value.clamp(0.0, 1.0)) }
    }
    fn param_display(&self, index: usize) -> String {
        let d = self.shared.inst.get_string(EFF_GET_PARAM_DISPLAY, index as i32);
        let l = self.shared.inst.get_string(EFF_GET_PARAM_LABEL, index as i32);
        if d.is_empty() { format!("{:.3}", self.get_param(index)) } else { format!("{d} {l}").trim().to_string() }
    }
    fn bypassed(&self) -> bool {
        self.shared.bypass.load(Ordering::Relaxed)
    }
    fn set_bypassed(&self, bypass: bool) {
        self.shared.bypass.store(bypass, Ordering::Relaxed)
    }
    fn save_state(&self) -> Vec<u8> {
        let inst = &self.shared.inst;
        if inst.e().flags & FLAG_PROGRAM_CHUNKS != 0 {
            let mut ptr: *mut c_void = std::ptr::null_mut();
            let size = inst.dispatch(EFF_GET_CHUNK, 0, 0, &mut ptr as *mut *mut c_void as *mut c_void, 0.0);
            if size > 0 && !ptr.is_null() {
                let mut out = vec![1u8];
                out.extend_from_slice(unsafe { std::slice::from_raw_parts(ptr as *const u8, size as usize) });
                return out;
            }
        }
        let mut out = vec![0u8];
        for i in 0..self.param_count() {
            out.extend_from_slice(&self.get_param(i).to_le_bytes());
        }
        out
    }
    fn load_state(&self, data: &[u8]) {
        let Some((&tag, rest)) = data.split_first() else { return };
        if tag == 1 {
            let mut buf = rest.to_vec();
            self.shared.inst.dispatch(EFF_SET_CHUNK, 0, buf.len() as isize, buf.as_mut_ptr() as *mut c_void, 0.0);
        } else {
            for (i, c) in rest.chunks_exact(4).enumerate() {
                self.set_param(i, f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
            }
        }
    }
    fn has_editor(&self) -> bool {
        self.shared.inst.e().flags & FLAG_HAS_EDITOR != 0
    }
    fn open_editor(&self) -> Result<(), String> {
        let mut ed = self.shared.editor.lock();
        if ed.is_some() {
            return Ok(());
        }
        let inst = &self.shared.inst;
        let mut rect: *mut ERect = std::ptr::null_mut();
        inst.dispatch(EFF_EDIT_GET_RECT, 0, 0, &mut rect as *mut *mut ERect as *mut c_void, 0.0);
        let (mut w, mut h) = (640u32, 480u32);
        if !rect.is_null() {
            let r = unsafe { *rect };
            w = (r.right - r.left).max(50) as u32;
            h = (r.bottom - r.top).max(50) as u32;
        }
        let parent = editor_window::create_window(&self.shared.name, w, h)?;
        let win = parent.id;
        EDITOR_WINDOWS.lock().get_or_insert_with(HashMap::new).insert(inst.effect as usize, win);
        // X11 window id, HWND or NSView* depending on the platform
        inst.dispatch(EFF_EDIT_OPEN, 0, 0, parent.handle, 0.0);
        // Some plugins only know their size after opening.
        let mut rect: *mut ERect = std::ptr::null_mut();
        inst.dispatch(EFF_EDIT_GET_RECT, 0, 0, &mut rect as *mut *mut ERect as *mut c_void, 0.0);
        if !rect.is_null() {
            let r = unsafe { *rect };
            let (nw, nh) = ((r.right - r.left).max(50) as u32, (r.bottom - r.top).max(50) as u32);
            if (nw, nh) != (w, h) {
                editor_window::resize_window(win, nw, nh);
            }
        }
        *ed = Some(win);
        Ok(())
    }
    fn close_editor(&self) {
        let mut ed = self.shared.editor.lock();
        if let Some(win) = ed.take() {
            self.shared.inst.dispatch(EFF_EDIT_CLOSE, 0, 0, std::ptr::null_mut(), 0.0);
            if let Some(m) = EDITOR_WINDOWS.lock().as_mut() {
                m.remove(&(self.shared.inst.effect as usize));
            }
            editor_window::destroy_window(win);
        }
    }
    fn editor_open(&self) -> bool {
        self.shared.editor.lock().is_some()
    }
    fn idle(&self) {
        if self.shared.editor.lock().is_some() {
            self.shared.inst.dispatch(EFF_EDIT_IDLE, 0, 0, std::ptr::null_mut(), 0.0);
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Drop for Vst2Control {
    fn drop(&mut self) {
        self.close_editor();
    }
}

/// Returns the editor window id of a control if it is a VST2 editor.
pub fn editor_window(ctrl: &dyn DeviceControl) -> Option<u64> {
    ctrl.as_any().downcast_ref::<Vst2Control>().and_then(|c| *c.shared.editor.lock())
}
