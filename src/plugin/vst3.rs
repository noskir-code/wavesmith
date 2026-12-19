//! VST3 host implementation (Linux), built on the `vst3` COM bindings.

#![allow(non_snake_case)]

use std::cell::{RefCell, UnsafeCell};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use libloading::Library;
use parking_lot::Mutex;
use vst3::Steinberg::Linux::*;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComRef, ComWrapper, Interface};

use super::editor_window;
use super::{PluginFormat, PluginInfo};
use crate::device::{Device, DeviceControl, DeviceFormat, MidiEvent, ParamInfo, ProcessCtx, Processor};

// ---------------------------------------------------------------------------
// Module loading
// ---------------------------------------------------------------------------

type GetFactoryProc = unsafe extern "system" fn() -> *mut IPluginFactory;

// Per-platform module entry points, as defined by the VST3 SDK:
//   Linux:   bool ModuleEntry(void* sharedLibraryHandle) / bool ModuleExit()
//   Windows: bool InitDll() / bool ExitDll()
//   macOS:   bool bundleEntry(CFBundleRef) / bool bundleExit()
#[cfg(all(unix, not(target_os = "macos")))]
type ModuleEntryProc = unsafe extern "system" fn(*mut c_void) -> bool;
#[cfg(windows)]
type ModuleEntryProc = unsafe extern "system" fn() -> bool;
#[cfg(target_os = "macos")]
type ModuleEntryProc = unsafe extern "C" fn(*mut c_void) -> bool;
type ModuleExitProc = unsafe extern "system" fn() -> bool;

#[cfg(all(unix, not(target_os = "macos")))]
const ENTRY: &[u8] = b"ModuleEntry\0";
#[cfg(all(unix, not(target_os = "macos")))]
const EXIT: &[u8] = b"ModuleExit\0";
#[cfg(windows)]
const ENTRY: &[u8] = b"InitDll\0";
#[cfg(windows)]
const EXIT: &[u8] = b"ExitDll\0";
#[cfg(target_os = "macos")]
const ENTRY: &[u8] = b"bundleEntry\0";
#[cfg(target_os = "macos")]
const EXIT: &[u8] = b"bundleExit\0";

/// Minimal CoreFoundation bindings to create the CFBundleRef that macOS
/// VST3 modules expect in `bundleEntry`.
#[cfg(target_os = "macos")]
mod cf {
    use std::ffi::c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(alloc: *const c_void, buf: *const u8, len: isize, is_dir: u8) -> *const c_void;
        fn CFBundleCreate(alloc: *const c_void, url: *const c_void) -> *mut c_void;
        pub fn CFRelease(cf: *const c_void);
    }

    pub fn bundle_for(path: &std::path::Path) -> *mut c_void {
        use std::os::unix::ffi::OsStrExt;
        let bytes = path.as_os_str().as_bytes();
        unsafe {
            let url = CFURLCreateFromFileSystemRepresentation(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize, 1);
            if url.is_null() {
                return std::ptr::null_mut();
            }
            let bundle = CFBundleCreate(std::ptr::null(), url);
            CFRelease(url);
            bundle
        }
    }
}

struct Module {
    factory: Option<ComPtr<IPluginFactory>>,
    /// CFBundleRef passed to bundleEntry (macOS only).
    bundle: *mut c_void,
    lib: Library,
}

unsafe impl Send for Module {}
unsafe impl Sync for Module {}

impl Drop for Module {
    fn drop(&mut self) {
        self.factory = None;
        unsafe {
            if let Ok(exit) = self.lib.get::<ModuleExitProc>(EXIT) {
                exit();
            }
            #[cfg(target_os = "macos")]
            if !self.bundle.is_null() {
                cf::CFRelease(self.bundle);
            }
        }
        let _ = self.bundle;
    }
}

static MODULES: Mutex<Option<HashMap<PathBuf, Weak<Module>>>> = Mutex::new(None);

/// Resolves the loadable binary inside a `.vst3` bundle
/// (`Contents/<arch>/<name>.so|.vst3` or `Contents/MacOS/<name>`).
fn binary_path(path: &Path) -> PathBuf {
    if path.is_dir() {
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let dir = path.join("Contents").join(crate::platform::vst3_arch_folder());
        let file = if cfg!(target_os = "macos") {
            stem.clone()
        } else if cfg!(windows) {
            format!("{stem}.vst3")
        } else {
            format!("{stem}.so")
        };
        let candidate = dir.join(file);
        if candidate.exists() {
            return candidate;
        }
        // fall back to any file inside the architecture folder
        if let Ok(rd) = std::fs::read_dir(&dir) {
            if let Some(e) = rd.flatten().find(|e| e.path().is_file()) {
                return e.path();
            }
        }
        candidate
    } else {
        // single-file .vst3 (Windows DLL / Linux .so)
        path.to_path_buf()
    }
}

fn load_module(path: &Path) -> Result<Arc<Module>, String> {
    let mut guard = MODULES.lock();
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some(m) = map.get(path).and_then(|w| w.upgrade()) {
        return Ok(m);
    }
    let bin = binary_path(path);
    unsafe {
        let lib = Library::new(&bin).map_err(|e| format!("cannot load {}: {e}", bin.display()))?;
        #[allow(unused_mut)]
        let mut bundle: *mut c_void = std::ptr::null_mut();
        if let Ok(entry) = lib.get::<ModuleEntryProc>(ENTRY) {
            #[cfg(all(unix, not(target_os = "macos")))]
            let ok = entry(std::ptr::null_mut());
            #[cfg(windows)]
            let ok = entry();
            #[cfg(target_os = "macos")]
            let ok = {
                bundle = cf::bundle_for(path);
                entry(bundle)
            };
            if !ok {
                return Err("module entry function failed".into());
            }
        }
        let get = lib.get::<GetFactoryProc>(b"GetPluginFactory\0").map_err(|_| "not a VST3 module (no GetPluginFactory)")?;
        let factory = ComPtr::from_raw(get()).ok_or("GetPluginFactory returned null")?;
        let m = Arc::new(Module { factory: Some(factory), bundle, lib });
        map.insert(path.to_path_buf(), Arc::downgrade(&m));
        Ok(m)
    }
}

fn cstr(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

fn wstr(buf: &[TChar]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn tuid_hex(t: &TUID) -> String {
    t.iter().map(|b| format!("{:02x}", *b as u8)).collect()
}

fn hex_tuid(s: &str) -> Option<TUID> {
    let bytes = super::hex_decode(s);
    if bytes.len() != 16 {
        return None;
    }
    let mut t: TUID = [0; 16];
    for (i, b) in bytes.iter().enumerate() {
        t[i] = *b as c_char;
    }
    Some(t)
}

pub fn scan(path: &Path) -> Result<Vec<PluginInfo>, String> {
    let module = load_module(path)?;
    let factory = module.factory.as_ref().unwrap();
    let mut out = Vec::new();
    unsafe {
        let mut finfo: PFactoryInfo = std::mem::zeroed();
        factory.getFactoryInfo(&mut finfo);
        let factory_vendor = cstr(&finfo.vendor);
        let f2 = factory.cast::<IPluginFactory2>();
        for i in 0..factory.countClasses() {
            let mut info: PClassInfo = std::mem::zeroed();
            if factory.getClassInfo(i, &mut info) != kResultOk {
                continue;
            }
            if cstr(&info.category) != "Audio Module Class" {
                continue;
            }
            let mut instrument = false;
            let mut vendor = factory_vendor.clone();
            if let Some(f2) = &f2 {
                let mut i2: PClassInfo2 = std::mem::zeroed();
                if f2.getClassInfo2(i, &mut i2) == kResultOk {
                    let sub = cstr(&i2.subCategories);
                    instrument = sub.split('|').any(|s| s == "Instrument");
                    let v = cstr(&i2.vendor);
                    if !v.is_empty() {
                        vendor = v;
                    }
                }
            }
            out.push(PluginInfo {
                name: cstr(&info.name),
                vendor,
                format: PluginFormat::Vst3,
                path: path.to_path_buf(),
                instrument,
                class_id: tuid_hex(&info.cid),
            });
        }
    }
    if out.is_empty() {
        return Err("no audio processor classes".into());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Host-side COM objects
// ---------------------------------------------------------------------------

struct HostApplication;

impl Class for HostApplication {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApplication {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        unsafe {
            let n: Vec<u16> = "Wavesmith".encode_utf16().collect();
            let dst = &mut *name;
            dst.iter_mut().for_each(|c| *c = 0);
            dst[..n.len()].copy_from_slice(&n);
        }
        kResultOk
    }
    unsafe fn createInstance(&self, cid: *mut TUID, iid: *mut TUID, obj: *mut *mut c_void) -> tresult {
        unsafe {
            let cid = &*cid;
            let iid = &*iid;
            let as_guid = |t: &TUID| -> [u8; 16] { std::array::from_fn(|i| t[i] as u8) };
            let (c, i) = (as_guid(cid), as_guid(iid));
            if c == IMessage::IID && i == IMessage::IID {
                let msg = ComWrapper::new(HostMessage::default());
                *obj = msg.to_com_ptr::<IMessage>().unwrap().into_raw() as *mut c_void;
                return kResultOk;
            }
            if c == IAttributeList::IID && i == IAttributeList::IID {
                let list = ComWrapper::new(AttrList::default());
                *obj = list.to_com_ptr::<IAttributeList>().unwrap().into_raw() as *mut c_void;
                return kResultOk;
            }
            *obj = std::ptr::null_mut();
            kResultFalse
        }
    }
}

#[derive(Clone)]
enum AttrValue {
    Int(i64),
    Float(f64),
    Str(Vec<u16>),
    Bin(Vec<u8>),
}

#[derive(Default)]
struct AttrList {
    map: RefCell<HashMap<String, AttrValue>>,
}

impl Class for AttrList {
    type Interfaces = (IAttributeList,);
}

unsafe fn key(id: *const c_char) -> String {
    if id.is_null() { String::new() } else { unsafe { CStr::from_ptr(id) }.to_string_lossy().to_string() }
}

impl IAttributeListTrait for AttrList {
    unsafe fn setInt(&self, id: *const c_char, value: i64) -> tresult {
        self.map.borrow_mut().insert(unsafe { key(id) }, AttrValue::Int(value));
        kResultOk
    }
    unsafe fn getInt(&self, id: *const c_char, value: *mut i64) -> tresult {
        match self.map.borrow().get(&unsafe { key(id) }) {
            Some(AttrValue::Int(v)) => {
                unsafe { *value = *v };
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn setFloat(&self, id: *const c_char, value: f64) -> tresult {
        self.map.borrow_mut().insert(unsafe { key(id) }, AttrValue::Float(value));
        kResultOk
    }
    unsafe fn getFloat(&self, id: *const c_char, value: *mut f64) -> tresult {
        match self.map.borrow().get(&unsafe { key(id) }) {
            Some(AttrValue::Float(v)) => {
                unsafe { *value = *v };
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn setString(&self, id: *const c_char, string: *const TChar) -> tresult {
        let mut v = Vec::new();
        if !string.is_null() {
            let mut i = 0;
            unsafe {
                while *string.add(i) != 0 {
                    v.push(*string.add(i));
                    i += 1;
                }
            }
        }
        self.map.borrow_mut().insert(unsafe { key(id) }, AttrValue::Str(v));
        kResultOk
    }
    unsafe fn getString(&self, id: *const c_char, string: *mut TChar, size_in_bytes: u32) -> tresult {
        match self.map.borrow().get(&unsafe { key(id) }) {
            Some(AttrValue::Str(v)) => {
                let max = (size_in_bytes as usize / 2).saturating_sub(1);
                let n = v.len().min(max);
                unsafe {
                    std::ptr::copy_nonoverlapping(v.as_ptr(), string, n);
                    *string.add(n) = 0;
                }
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn setBinary(&self, id: *const c_char, data: *const c_void, size_in_bytes: u32) -> tresult {
        let bytes = if data.is_null() {
            vec![]
        } else {
            unsafe { std::slice::from_raw_parts(data as *const u8, size_in_bytes as usize) }.to_vec()
        };
        self.map.borrow_mut().insert(unsafe { key(id) }, AttrValue::Bin(bytes));
        kResultOk
    }
    unsafe fn getBinary(&self, id: *const c_char, data: *mut *const c_void, size_in_bytes: *mut u32) -> tresult {
        match self.map.borrow().get(&unsafe { key(id) }) {
            Some(AttrValue::Bin(v)) => {
                unsafe {
                    *data = v.as_ptr() as *const c_void;
                    *size_in_bytes = v.len() as u32;
                }
                kResultOk
            }
            _ => kResultFalse,
        }
    }
}

struct HostMessage {
    id: RefCell<CString>,
    attrs: ComWrapper<AttrList>,
}

impl Default for HostMessage {
    fn default() -> Self {
        Self { id: RefCell::new(CString::default()), attrs: ComWrapper::new(AttrList::default()) }
    }
}

impl Class for HostMessage {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for HostMessage {
    unsafe fn getMessageID(&self) -> FIDString {
        self.id.borrow().as_ptr()
    }
    unsafe fn setMessageID(&self, id: FIDString) {
        if !id.is_null() {
            *self.id.borrow_mut() = unsafe { CStr::from_ptr(id) }.to_owned();
        }
    }
    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        self.attrs.as_com_ref::<IAttributeList>().unwrap().as_ptr()
    }
}

/// In-memory IBStream used for state save/restore.
#[derive(Default)]
struct MemStream {
    data: RefCell<Vec<u8>>,
    pos: RefCell<usize>,
}

impl Class for MemStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemStream {
    unsafe fn read(&self, buffer: *mut c_void, num_bytes: i32, num_read: *mut i32) -> tresult {
        let data = self.data.borrow();
        let mut pos = self.pos.borrow_mut();
        let n = (num_bytes.max(0) as usize).min(data.len().saturating_sub(*pos));
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr().add(*pos), buffer as *mut u8, n);
            if !num_read.is_null() {
                *num_read = n as i32;
            }
        }
        *pos += n;
        kResultOk
    }
    unsafe fn write(&self, buffer: *mut c_void, num_bytes: i32, num_written: *mut i32) -> tresult {
        let mut data = self.data.borrow_mut();
        let mut pos = self.pos.borrow_mut();
        let n = num_bytes.max(0) as usize;
        if data.len() < *pos + n {
            data.resize(*pos + n, 0);
        }
        unsafe {
            std::ptr::copy_nonoverlapping(buffer as *const u8, data.as_mut_ptr().add(*pos), n);
            if !num_written.is_null() {
                *num_written = n as i32;
            }
        }
        *pos += n;
        kResultOk
    }
    unsafe fn seek(&self, pos: i64, mode: i32, result: *mut i64) -> tresult {
        let len = self.data.borrow().len() as i64;
        let mut p = self.pos.borrow_mut();
        // The enum's integer type differs between platforms (u32 vs i32).
        use IBStream_::IStreamSeekMode_::*;
        let mode = mode as i64;
        let new = if mode == kIBSeekSet as i64 {
            pos
        } else if mode == kIBSeekCur as i64 {
            *p as i64 + pos
        } else if mode == kIBSeekEnd as i64 {
            len + pos
        } else {
            return kInvalidArgument;
        };
        *p = new.max(0) as usize;
        if !result.is_null() {
            unsafe { *result = *p as i64 };
        }
        kResultOk
    }
    unsafe fn tell(&self, pos: *mut i64) -> tresult {
        if !pos.is_null() {
            unsafe { *pos = *self.pos.borrow() as i64 };
        }
        kResultOk
    }
}

fn new_stream(data: Vec<u8>) -> ComWrapper<MemStream> {
    ComWrapper::new(MemStream { data: RefCell::new(data), pos: RefCell::new(0) })
}

/// Receives parameter edits made in the plugin's own editor.
struct ComponentHandler {
    to_processor: Sender<(ParamID, f64)>,
    restart: Arc<AtomicBool>,
}

impl Class for ComponentHandler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for ComponentHandler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        let _ = self.to_processor.try_send((id, value));
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn restartComponent(&self, _flags: i32) -> tresult {
        self.restart.store(true, Ordering::Relaxed);
        kResultOk
    }
}

/// Event list handed to the processor (audio thread only).
struct EventList {
    events: UnsafeCell<Vec<Event>>,
}

unsafe impl Sync for EventList {}

impl Class for EventList {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for EventList {
    unsafe fn getEventCount(&self) -> i32 {
        unsafe { (*self.events.get()).len() as i32 }
    }
    unsafe fn getEvent(&self, index: i32, e: *mut Event) -> tresult {
        unsafe {
            match (&*self.events.get()).get(index as usize) {
                Some(ev) => {
                    *e = *ev;
                    kResultOk
                }
                None => kInvalidArgument,
            }
        }
    }
    unsafe fn addEvent(&self, e: *mut Event) -> tresult {
        unsafe {
            let v = &mut *self.events.get();
            if v.len() < v.capacity() {
                v.push(*e);
                kResultOk
            } else {
                kResultFalse
            }
        }
    }
}

struct ParamQueue {
    id: UnsafeCell<ParamID>,
    points: UnsafeCell<Vec<(i32, f64)>>,
}

unsafe impl Sync for ParamQueue {}

impl Class for ParamQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        unsafe { *self.id.get() }
    }
    unsafe fn getPointCount(&self) -> i32 {
        unsafe { (*self.points.get()).len() as i32 }
    }
    unsafe fn getPoint(&self, index: i32, offset: *mut i32, value: *mut ParamValue) -> tresult {
        unsafe {
            match (&*self.points.get()).get(index as usize) {
                Some(&(o, v)) => {
                    *offset = o;
                    *value = v;
                    kResultOk
                }
                None => kInvalidArgument,
            }
        }
    }
    unsafe fn addPoint(&self, offset: i32, value: ParamValue, index: *mut i32) -> tresult {
        unsafe {
            let p = &mut *self.points.get();
            if p.len() >= p.capacity() {
                return kResultFalse;
            }
            p.push((offset, value));
            if !index.is_null() {
                *index = p.len() as i32 - 1;
            }
        }
        kResultOk
    }
}

const MAX_PARAM_QUEUES: usize = 128;

struct ParamChanges {
    queues: Vec<ComWrapper<ParamQueue>>,
    used: UnsafeCell<usize>,
}

unsafe impl Sync for ParamChanges {}

impl ParamChanges {
    fn new() -> Self {
        Self {
            queues: (0..MAX_PARAM_QUEUES)
                .map(|_| ComWrapper::new(ParamQueue { id: UnsafeCell::new(0), points: UnsafeCell::new(Vec::with_capacity(16)) }))
                .collect(),
            used: UnsafeCell::new(0),
        }
    }
    fn clear(&self) {
        unsafe {
            for q in &self.queues[..*self.used.get()] {
                (*q.points.get()).clear();
            }
            *self.used.get() = 0;
        }
    }
    fn add(&self, id: ParamID, value: f64) {
        unsafe {
            let used = &mut *self.used.get();
            for q in &self.queues[..*used] {
                if *q.id.get() == id {
                    let p = &mut *q.points.get();
                    p.clear();
                    p.push((0, value));
                    return;
                }
            }
            if *used < self.queues.len() {
                let q = &self.queues[*used];
                *q.id.get() = id;
                let p = &mut *q.points.get();
                p.clear();
                p.push((0, value));
                *used += 1;
            }
        }
    }
}

impl Class for ParamChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for ParamChanges {
    unsafe fn getParameterCount(&self) -> i32 {
        unsafe { *self.used.get() as i32 }
    }
    unsafe fn getParameterData(&self, index: i32) -> *mut IParamValueQueue {
        unsafe {
            if (index as usize) < *self.used.get() {
                self.queues[index as usize].as_com_ref::<IParamValueQueue>().unwrap().as_ptr()
            } else {
                std::ptr::null_mut()
            }
        }
    }
    unsafe fn addParameterData(&self, id: *const ParamID, index: *mut i32) -> *mut IParamValueQueue {
        unsafe {
            let id = *id;
            let used = &mut *self.used.get();
            for (i, q) in self.queues[..*used].iter().enumerate() {
                if *q.id.get() == id {
                    if !index.is_null() {
                        *index = i as i32;
                    }
                    return q.as_com_ref::<IParamValueQueue>().unwrap().as_ptr();
                }
            }
            if *used >= self.queues.len() {
                return std::ptr::null_mut();
            }
            let q = &self.queues[*used];
            *q.id.get() = id;
            (*q.points.get()).clear();
            if !index.is_null() {
                *index = *used as i32;
            }
            *used += 1;
            q.as_com_ref::<IParamValueQueue>().unwrap().as_ptr()
        }
    }
}

// ---- plug frame + Linux run loop ------------------------------------------

#[cfg(unix)]
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[cfg(unix)]
unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: std::ffi::c_ulong, timeout: i32) -> i32;
}

struct Timer {
    handler: ComPtr<ITimerHandler>,
    interval: Duration,
    last: Instant,
}

#[derive(Default)]
struct RunLoopState {
    handlers: Vec<(ComPtr<IEventHandler>, i32)>,
    timers: Vec<Timer>,
}

struct PlugFrame {
    window: u64,
    state: RefCell<RunLoopState>,
}

unsafe impl Send for PlugFrame {}
unsafe impl Sync for PlugFrame {}

impl Class for PlugFrame {
    type Interfaces = (IPlugFrame, IRunLoop);
}

impl IPlugFrameTrait for PlugFrame {
    unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
        unsafe {
            if new_size.is_null() {
                return kInvalidArgument;
            }
            let r = *new_size;
            editor_window::resize_window(self.window, (r.right - r.left).max(50) as u32, (r.bottom - r.top).max(50) as u32);
            if let Some(v) = ComRef::from_raw(view) {
                v.onSize(new_size);
            }
        }
        kResultOk
    }
}

impl IRunLoopTrait for PlugFrame {
    unsafe fn registerEventHandler(&self, handler: *mut IEventHandler, fd: FileDescriptor) -> tresult {
        match unsafe { ComRef::from_raw(handler) } {
            Some(h) => {
                self.state.borrow_mut().handlers.push((h.to_com_ptr(), fd));
                kResultOk
            }
            None => kInvalidArgument,
        }
    }
    unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> tresult {
        self.state.borrow_mut().handlers.retain(|(h, _)| h.as_ptr() != handler);
        kResultOk
    }
    unsafe fn registerTimer(&self, handler: *mut ITimerHandler, ms: TimerInterval) -> tresult {
        match unsafe { ComRef::from_raw(handler) } {
            Some(h) => {
                self.state.borrow_mut().timers.push(Timer {
                    handler: h.to_com_ptr(),
                    interval: Duration::from_millis(ms.max(1)),
                    last: Instant::now(),
                });
                kResultOk
            }
            None => kInvalidArgument,
        }
    }
    unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> tresult {
        self.state.borrow_mut().timers.retain(|t| t.handler.as_ptr() != handler);
        kResultOk
    }
}

impl PlugFrame {
    /// Dispatches ready file descriptors and due timers (UI thread).
    fn pump(&self) {
        // Collect work first: callbacks may (un)register handlers re-entrantly.
        let (fds, timers): (Vec<(ComPtr<IEventHandler>, i32)>, Vec<ComPtr<ITimerHandler>>) = {
            let mut st = self.state.borrow_mut();
            let now = Instant::now();
            let mut due = Vec::new();
            for t in &mut st.timers {
                if now.duration_since(t.last) >= t.interval {
                    t.last = now;
                    due.push(t.handler.clone());
                }
            }
            (st.handlers.clone(), due)
        };
        // File-descriptor handlers are a Linux concept (X11/XCB sockets).
        #[cfg(unix)]
        if !fds.is_empty() {
            let mut pfds: Vec<PollFd> = fds.iter().map(|(_, fd)| PollFd { fd: *fd, events: 1, revents: 0 }).collect();
            let r = unsafe { poll(pfds.as_mut_ptr(), pfds.len() as _, 0) };
            if r > 0 {
                for (i, p) in pfds.iter().enumerate() {
                    if p.revents != 0 {
                        unsafe { fds[i].0.onFDIsSet(fds[i].1) };
                    }
                }
            }
        }
        #[cfg(not(unix))]
        let _ = fds;
        for t in timers {
            unsafe { t.onTimer() };
        }
    }
}

// ---------------------------------------------------------------------------
// Plugin instance
// ---------------------------------------------------------------------------

struct Editor {
    view: ComPtr<IPlugView>,
    frame: ComWrapper<PlugFrame>,
    window: u64,
}

struct Param {
    id: ParamID,
    name: String,
    default: f64,
}

struct Shared {
    name: String,
    instrument: bool,
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    controller: Option<ComPtr<IEditController>>,
    separate_controller: bool,
    connections: Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)>,
    _host: ComWrapper<HostApplication>,
    _handler: Option<ComWrapper<ComponentHandler>>,
    params: Mutex<Vec<Param>>,
    bypass_param: Option<ParamID>,
    bypass: AtomicBool,
    to_processor: Sender<(ParamID, f64)>,
    restart: Arc<AtomicBool>,
    editor: Mutex<Option<Editor>>,
    active: AtomicBool,
    // Must be dropped last.
    _module: Arc<Module>,
}

unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            if let Some(ed) = self.editor.lock().take() {
                ed.view.removed();
                editor_window::destroy_window(ed.window);
            }
            if self.active.load(Ordering::Relaxed) {
                self.processor.setProcessing(0);
                self.component.setActive(0);
            }
            if let Some((a, b)) = &self.connections {
                a.disconnect(b.as_ptr());
                b.disconnect(a.as_ptr());
            }
            if let Some(c) = &self.controller {
                c.setComponentHandler(std::ptr::null_mut());
                if self.separate_controller {
                    c.terminate();
                }
            }
            self.component.terminate();
        }
    }
}

fn read_params(controller: &Option<ComPtr<IEditController>>) -> (Vec<Param>, Option<ParamID>) {
    let mut params = Vec::new();
    let mut bypass = None;
    if let Some(c) = controller {
        unsafe {
            for i in 0..c.getParameterCount() {
                let mut info: ParameterInfo = std::mem::zeroed();
                if c.getParameterInfo(i, &mut info) != kResultOk {
                    continue;
                }
                if info.flags & ParameterInfo_::ParameterFlags_::kIsBypass as i32 != 0 {
                    bypass = Some(info.id);
                }
                if info.flags & ParameterInfo_::ParameterFlags_::kIsHidden as i32 != 0 {
                    continue;
                }
                let mut name = wstr(&info.title);
                if name.is_empty() {
                    name = format!("Param {}", info.id);
                }
                params.push(Param { id: info.id, name, default: info.defaultNormalizedValue });
            }
        }
    }
    (params, bypass)
}

pub fn load(path: &Path, class_id: &str) -> Result<Device, String> {
    let module = load_module(path)?;
    let factory = module.factory.clone().unwrap();
    let cid = hex_tuid(class_id).ok_or("invalid class id")?;
    unsafe {
        let mut name = String::new();
        let mut instrument = false;
        for i in 0..factory.countClasses() {
            let mut info: PClassInfo = std::mem::zeroed();
            if factory.getClassInfo(i, &mut info) == kResultOk && info.cid == cid {
                name = cstr(&info.name);
                if let Some(f2) = factory.cast::<IPluginFactory2>() {
                    let mut i2: PClassInfo2 = std::mem::zeroed();
                    if f2.getClassInfo2(i, &mut i2) == kResultOk {
                        instrument = cstr(&i2.subCategories).split('|').any(|s| s == "Instrument");
                    }
                }
            }
        }
        let host = ComWrapper::new(HostApplication);
        let host_unknown = host.as_com_ref::<IHostApplication>().unwrap().as_ptr() as *mut FUnknown;

        let mut obj: *mut c_void = std::ptr::null_mut();
        let r = factory.createInstance(cid.as_ptr(), IComponent::IID.as_ptr() as FIDString, &mut obj);
        if r != kResultOk || obj.is_null() {
            return Err("createInstance(IComponent) failed".into());
        }
        let component = ComPtr::from_raw(obj as *mut IComponent).ok_or("null component")?;
        if component.initialize(host_unknown) != kResultOk {
            return Err("component initialize failed".into());
        }
        let processor = component.cast::<IAudioProcessor>().ok_or("component has no IAudioProcessor")?;

        // Edit controller: same object or a separate class.
        let mut separate_controller = false;
        let controller = match component.cast::<IEditController>() {
            Some(c) => Some(c),
            None => {
                let mut ccid: TUID = [0; 16];
                if component.getControllerClassId(&mut ccid) == kResultOk && ccid != [0; 16] {
                    let mut cobj: *mut c_void = std::ptr::null_mut();
                    if factory.createInstance(ccid.as_ptr(), IEditController::IID.as_ptr() as FIDString, &mut cobj)
                        == kResultOk
                    {
                        let c = ComPtr::from_raw(cobj as *mut IEditController);
                        if let Some(c) = &c {
                            c.initialize(host_unknown);
                            separate_controller = true;
                        }
                        c
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
        };

        let mut connections = None;
        if separate_controller {
            if let (Some(a), Some(b)) =
                (component.cast::<IConnectionPoint>(), controller.as_ref().and_then(|c| c.cast::<IConnectionPoint>()))
            {
                a.connect(b.as_ptr());
                b.connect(a.as_ptr());
                connections = Some((a, b));
            }
            // Sync controller with the component's initial state.
            if let Some(c) = &controller {
                let s = new_stream(vec![]);
                let sp = s.as_com_ref::<IBStream>().unwrap().as_ptr();
                if component.getState(sp) == kResultOk {
                    *s.pos.borrow_mut() = 0;
                    c.setComponentState(sp);
                }
            }
        }

        let (tx, rx) = crossbeam_channel::bounded::<(ParamID, f64)>(4096);
        let restart = Arc::new(AtomicBool::new(false));
        let handler = controller.as_ref().map(|c| {
            let h = ComWrapper::new(ComponentHandler { to_processor: tx.clone(), restart: restart.clone() });
            c.setComponentHandler(h.as_com_ref::<IComponentHandler>().unwrap().as_ptr());
            h
        });

        // Bus setup: stereo main in/out, event input.
        let n_ain = component.getBusCount(MediaTypes_::kAudio as i32, BusDirections_::kInput as i32);
        let n_aout = component.getBusCount(MediaTypes_::kAudio as i32, BusDirections_::kOutput as i32);
        let n_ein = component.getBusCount(MediaTypes_::kEvent as i32, BusDirections_::kInput as i32);
        let arrangement = |dir: i32, count: i32| -> Vec<SpeakerArrangement> {
            (0..count)
                .map(|i| {
                    if i == 0 {
                        SpeakerArr::kStereo
                    } else {
                        let mut a: SpeakerArrangement = 0;
                        processor.getBusArrangement(dir, i, &mut a);
                        a
                    }
                })
                .collect()
        };
        let mut ins = arrangement(BusDirections_::kInput as i32, n_ain);
        let mut outs = arrangement(BusDirections_::kOutput as i32, n_aout);
        processor.setBusArrangements(ins.as_mut_ptr(), n_ain, outs.as_mut_ptr(), n_aout);
        let channel_counts = |dir: i32, count: i32| -> Vec<usize> {
            (0..count)
                .map(|i| {
                    let mut info: BusInfo = std::mem::zeroed();
                    if component.getBusInfo(MediaTypes_::kAudio as i32, dir, i, &mut info) == kResultOk {
                        info.channelCount.max(0) as usize
                    } else {
                        0
                    }
                })
                .collect()
        };
        let in_channels = channel_counts(BusDirections_::kInput as i32, n_ain);
        let out_channels = channel_counts(BusDirections_::kOutput as i32, n_aout);
        if n_ain > 0 {
            component.activateBus(MediaTypes_::kAudio as i32, BusDirections_::kInput as i32, 0, 1);
        }
        if n_aout > 0 {
            component.activateBus(MediaTypes_::kAudio as i32, BusDirections_::kOutput as i32, 0, 1);
        }
        if n_ein > 0 {
            component.activateBus(MediaTypes_::kEvent as i32, BusDirections_::kInput as i32, 0, 1);
        }
        let instrument = instrument || (n_ain == 0 && n_ein > 0);

        let (params, bypass_param) = read_params(&controller);
        let shared = Arc::new(Shared {
            name: if name.is_empty() { path.file_stem().unwrap_or_default().to_string_lossy().to_string() } else { name },
            instrument,
            component,
            processor,
            controller,
            separate_controller,
            connections,
            _host: host,
            _handler: handler,
            params: Mutex::new(params),
            bypass_param,
            bypass: AtomicBool::new(false),
            to_processor: tx,
            restart,
            editor: Mutex::new(None),
            active: AtomicBool::new(false),
            _module: module,
        });

        let mk_bufs = |counts: &[usize]| -> Vec<Vec<Vec<f32>>> { counts.iter().map(|&c| vec![vec![0.0f32; 1024]; c]).collect() };
        let proc = Vst3Processor {
            shared: shared.clone(),
            rx,
            events: ComWrapper::new(EventList { events: UnsafeCell::new(Vec::with_capacity(2048)) }),
            params_in: ComWrapper::new(ParamChanges::new()),
            params_out: ComWrapper::new(ParamChanges::new()),
            in_bufs: mk_bufs(&in_channels),
            out_bufs: mk_bufs(&out_channels),
            in_ptrs: in_channels.iter().map(|&c| vec![std::ptr::null_mut(); c]).collect(),
            out_ptrs: out_channels.iter().map(|&c| vec![std::ptr::null_mut(); c]).collect(),
            in_buses: vec![],
            out_buses: vec![],
            notes_off: false,
            max_block: 1024,
        };
        Ok(Device { processor: Box::new(proc), control: Arc::new(Vst3Control { shared }) })
    }
}

struct Vst3Processor {
    shared: Arc<Shared>,
    rx: Receiver<(ParamID, f64)>,
    events: ComWrapper<EventList>,
    params_in: ComWrapper<ParamChanges>,
    params_out: ComWrapper<ParamChanges>,
    in_bufs: Vec<Vec<Vec<f32>>>,
    out_bufs: Vec<Vec<Vec<f32>>>,
    in_ptrs: Vec<Vec<*mut f32>>,
    out_ptrs: Vec<Vec<*mut f32>>,
    in_buses: Vec<AudioBusBuffers>,
    out_buses: Vec<AudioBusBuffers>,
    notes_off: bool,
    max_block: usize,
}

unsafe impl Send for Vst3Processor {}

impl Processor for Vst3Processor {
    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        let s = &self.shared;
        unsafe {
            if s.active.load(Ordering::Relaxed) {
                s.processor.setProcessing(0);
                s.component.setActive(0);
            }
            let mut setup = ProcessSetup {
                processMode: ProcessModes_::kRealtime as i32,
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
                maxSamplesPerBlock: max_block as i32,
                sampleRate: sample_rate as f64,
            };
            s.processor.setupProcessing(&mut setup);
            s.component.setActive(1);
            s.processor.setProcessing(1);
            s.active.store(true, Ordering::Relaxed);
        }
        self.max_block = max_block.max(1);
        for bus in self.in_bufs.iter_mut().chain(self.out_bufs.iter_mut()) {
            for ch in bus.iter_mut() {
                ch.resize(self.max_block, 0.0);
            }
        }
        // Rebuild stable pointer tables.
        for (b, bus) in self.in_bufs.iter_mut().enumerate() {
            for (c, ch) in bus.iter_mut().enumerate() {
                self.in_ptrs[b][c] = ch.as_mut_ptr();
            }
        }
        for (b, bus) in self.out_bufs.iter_mut().enumerate() {
            for (c, ch) in bus.iter_mut().enumerate() {
                self.out_ptrs[b][c] = ch.as_mut_ptr();
            }
        }
        let mk = |ptrs: &mut Vec<Vec<*mut f32>>| -> Vec<AudioBusBuffers> {
            ptrs.iter_mut()
                .map(|p| AudioBusBuffers {
                    numChannels: p.len() as i32,
                    silenceFlags: 0,
                    __field0: AudioBusBuffers__type0 { channelBuffers32: p.as_mut_ptr() },
                })
                .collect()
        };
        self.in_buses = mk(&mut self.in_ptrs);
        self.out_buses = mk(&mut self.out_ptrs);
    }

    fn all_notes_off(&mut self) {
        self.notes_off = true;
    }

    fn process(&mut self, ctx: &ProcessCtx, midi: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(self.max_block);
        if self.out_buses.is_empty() && !self.shared.instrument {
            return;
        }
        // Parameter changes from UI / plugin editor.
        self.params_in.clear();
        self.params_out.clear();
        while let Ok((id, v)) = self.rx.try_recv() {
            self.params_in.add(id, v);
        }
        if let Some(bp) = self.shared.bypass_param {
            // keep the plugin's own bypass in sync (soft bypass)
            let _ = bp;
        }
        // Events
        let evs = unsafe { &mut *self.events.events.get() };
        evs.clear();
        let mut push = |offset: i32, kind: u16, f0: Event__type0| {
            if evs.len() < evs.capacity() {
                evs.push(Event { busIndex: 0, sampleOffset: offset, ppqPosition: 0.0, flags: 0, r#type: kind, __field0: f0 });
            }
        };
        if self.notes_off {
            self.notes_off = false;
            for pitch in 0..128 {
                push(
                    0,
                    Event_::EventTypes_::kNoteOffEvent as u16,
                    Event__type0 { noteOff: NoteOffEvent { channel: 0, pitch, velocity: 0.0, noteId: -1, tuning: 0.0 } },
                );
            }
        }
        for e in midi {
            let st = e.data[0] & 0xF0;
            let ch = (e.data[0] & 0x0F) as i16;
            let off = (e.offset as i32).min(n as i32 - 1).max(0);
            match st {
                0x90 if e.data[2] > 0 => push(
                    off,
                    Event_::EventTypes_::kNoteOnEvent as u16,
                    Event__type0 {
                        noteOn: NoteOnEvent {
                            channel: ch,
                            pitch: e.data[1] as i16,
                            tuning: 0.0,
                            velocity: e.data[2] as f32 / 127.0,
                            length: 0,
                            noteId: -1,
                        },
                    },
                ),
                0x80 | 0x90 => push(
                    off,
                    Event_::EventTypes_::kNoteOffEvent as u16,
                    Event__type0 {
                        noteOff: NoteOffEvent {
                            channel: ch,
                            pitch: e.data[1] as i16,
                            velocity: e.data[2] as f32 / 127.0,
                            noteId: -1,
                            tuning: 0.0,
                        },
                    },
                ),
                _ => {}
            }
        }

        // Audio in
        if let Some(bus) = self.in_bufs.first_mut() {
            if bus.len() >= 2 {
                bus[0][..n].copy_from_slice(&l[..n]);
                bus[1][..n].copy_from_slice(&r[..n]);
            } else if bus.len() == 1 {
                for i in 0..n {
                    bus[0][i] = (l[i] + r[i]) * 0.5;
                }
            }
        }
        for bus in self.in_bufs.iter_mut().skip(1).chain(self.out_bufs.iter_mut()) {
            for ch in bus.iter_mut() {
                ch[..n].iter_mut().for_each(|x| *x = 0.0);
            }
        }

        let beats_per_bar = ctx.sig_num as f64 * 4.0 / ctx.sig_den.max(1) as f64;
        let mut context = ProcessContext {
            state: (if ctx.playing { ProcessContext_::StatesAndFlags_::kPlaying } else { 0 }
                | ProcessContext_::StatesAndFlags_::kTempoValid
                | ProcessContext_::StatesAndFlags_::kTimeSigValid
                | ProcessContext_::StatesAndFlags_::kProjectTimeMusicValid) as u32,
            sampleRate: ctx.sample_rate as f64,
            projectTimeSamples: ctx.pos_samples,
            systemTime: 0,
            continousTimeSamples: ctx.pos_samples,
            projectTimeMusic: ctx.pos_beats,
            barPositionMusic: (ctx.pos_beats / beats_per_bar).floor() * beats_per_bar,
            cycleStartMusic: 0.0,
            cycleEndMusic: 0.0,
            tempo: ctx.tempo,
            timeSigNumerator: ctx.sig_num as i32,
            timeSigDenominator: ctx.sig_den as i32,
            chord: unsafe { std::mem::zeroed() },
            smpteOffsetSubframes: 0,
            frameRate: unsafe { std::mem::zeroed() },
            samplesToNextClock: 0,
        };
        let mut data = ProcessData {
            processMode: ProcessModes_::kRealtime as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: n as i32,
            numInputs: self.in_buses.len() as i32,
            numOutputs: self.out_buses.len() as i32,
            inputs: if self.in_buses.is_empty() { std::ptr::null_mut() } else { self.in_buses.as_mut_ptr() },
            outputs: if self.out_buses.is_empty() { std::ptr::null_mut() } else { self.out_buses.as_mut_ptr() },
            inputParameterChanges: self.params_in.as_com_ref::<IParameterChanges>().unwrap().as_ptr(),
            outputParameterChanges: self.params_out.as_com_ref::<IParameterChanges>().unwrap().as_ptr(),
            inputEvents: self.events.as_com_ref::<IEventList>().unwrap().as_ptr(),
            outputEvents: std::ptr::null_mut(),
            processContext: &mut context,
        };
        unsafe {
            self.shared.processor.process(&mut data);
        }
        if let Some(out) = self.out_bufs.first() {
            if out.is_empty() {
                return;
            }
            let o0 = &out[0];
            let o1 = out.get(1).unwrap_or(o0);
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
}

struct Vst3Control {
    shared: Arc<Shared>,
}

impl Vst3Control {
    fn refresh_params_if_needed(&self) {
        if self.shared.restart.swap(false, Ordering::Relaxed) {
            let (p, _) = read_params(&self.shared.controller);
            *self.shared.params.lock() = p;
        }
    }
}

impl DeviceControl for Vst3Control {
    fn name(&self) -> String {
        self.shared.name.clone()
    }
    fn format(&self) -> DeviceFormat {
        DeviceFormat::Vst3
    }
    fn is_instrument(&self) -> bool {
        self.shared.instrument
    }
    fn param_count(&self) -> usize {
        self.refresh_params_if_needed();
        self.shared.params.lock().len()
    }
    fn param_info(&self, index: usize) -> ParamInfo {
        let p = self.shared.params.lock();
        p.get(index)
            .map(|p| ParamInfo { name: p.name.clone(), default: p.default as f32 })
            .unwrap_or(ParamInfo { name: "?".into(), default: 0.0 })
    }
    fn get_param(&self, index: usize) -> f32 {
        let Some(id) = self.shared.params.lock().get(index).map(|p| p.id) else { return 0.0 };
        match &self.shared.controller {
            Some(c) => unsafe { c.getParamNormalized(id) as f32 },
            None => 0.0,
        }
    }
    fn set_param(&self, index: usize, value: f32) {
        let Some(id) = self.shared.params.lock().get(index).map(|p| p.id) else { return };
        if let Some(c) = &self.shared.controller {
            unsafe { c.setParamNormalized(id, value as f64) };
        }
        let _ = self.shared.to_processor.try_send((id, value as f64));
    }
    fn param_display(&self, index: usize) -> String {
        let Some(id) = self.shared.params.lock().get(index).map(|p| p.id) else { return String::new() };
        let Some(c) = &self.shared.controller else { return String::new() };
        unsafe {
            let v = c.getParamNormalized(id);
            let mut s: String128 = [0; 128];
            if c.getParamStringByValue(id, v, &mut s) == kResultOk { wstr(&s) } else { format!("{v:.3}") }
        }
    }
    fn bypassed(&self) -> bool {
        self.shared.bypass.load(Ordering::Relaxed)
    }
    fn set_bypassed(&self, bypass: bool) {
        self.shared.bypass.store(bypass, Ordering::Relaxed)
    }
    fn save_state(&self) -> Vec<u8> {
        unsafe {
            let cs = new_stream(vec![]);
            self.shared.component.getState(cs.as_com_ref::<IBStream>().unwrap().as_ptr());
            let comp = cs.data.borrow().clone();
            let mut ctrl = vec![];
            if self.shared.separate_controller {
                if let Some(c) = &self.shared.controller {
                    let s = new_stream(vec![]);
                    c.getState(s.as_com_ref::<IBStream>().unwrap().as_ptr());
                    ctrl = s.data.borrow().clone();
                }
            }
            let mut out = (comp.len() as u32).to_le_bytes().to_vec();
            out.extend_from_slice(&comp);
            out.extend_from_slice(&ctrl);
            out
        }
    }
    fn load_state(&self, data: &[u8]) {
        if data.len() < 4 {
            return;
        }
        let n = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
        if data.len() < 4 + n {
            return;
        }
        let comp = data[4..4 + n].to_vec();
        let ctrl = data[4 + n..].to_vec();
        unsafe {
            let s = new_stream(comp.clone());
            self.shared.component.setState(s.as_com_ref::<IBStream>().unwrap().as_ptr());
            if let Some(c) = &self.shared.controller {
                if self.shared.separate_controller {
                    let s = new_stream(comp);
                    c.setComponentState(s.as_com_ref::<IBStream>().unwrap().as_ptr());
                    if !ctrl.is_empty() {
                        let s = new_stream(ctrl);
                        c.setState(s.as_com_ref::<IBStream>().unwrap().as_ptr());
                    }
                }
            }
        }
    }
    fn has_editor(&self) -> bool {
        self.shared.controller.is_some()
    }
    fn open_editor(&self) -> Result<(), String> {
        let mut ed = self.shared.editor.lock();
        if ed.is_some() {
            return Ok(());
        }
        let c = self.shared.controller.as_ref().ok_or("plugin has no edit controller")?;
        unsafe {
            let view_ptr = c.createView(c"editor".as_ptr());
            let view = ComPtr::from_raw(view_ptr).ok_or("plugin has no editor view")?;
            let platform = editor_window::vst3_platform_type();
            if view.isPlatformTypeSupported(platform) != kResultOk {
                return Err(format!("plugin editor does not support {}", CStr::from_ptr(platform).to_string_lossy()));
            }
            let mut rect = ViewRect { left: 0, top: 0, right: 640, bottom: 480 };
            view.getSize(&mut rect);
            let w = (rect.right - rect.left).max(50) as u32;
            let h = (rect.bottom - rect.top).max(50) as u32;
            let parent = editor_window::create_window(&self.shared.name, w, h)?;
            let window = parent.id;
            let frame = ComWrapper::new(PlugFrame { window, state: RefCell::new(RunLoopState::default()) });
            view.setFrame(frame.as_com_ref::<IPlugFrame>().unwrap().as_ptr());
            if view.attached(parent.handle, platform) != kResultOk {
                view.setFrame(std::ptr::null_mut());
                editor_window::destroy_window(window);
                return Err("plugin refused to attach its editor".into());
            }
            *ed = Some(Editor { view, frame, window });
        }
        Ok(())
    }
    fn close_editor(&self) {
        if let Some(e) = self.shared.editor.lock().take() {
            unsafe {
                e.view.removed();
                e.view.setFrame(std::ptr::null_mut());
            }
            drop(e.view);
            editor_window::destroy_window(e.window);
            drop(e.frame);
        }
    }
    fn editor_open(&self) -> bool {
        self.shared.editor.lock().is_some()
    }
    fn idle(&self) {
        if let Some(e) = self.shared.editor.lock().as_ref() {
            e.frame.pump();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Drop for Vst3Control {
    fn drop(&mut self) {
        self.close_editor();
    }
}

/// Returns the editor window id of a control if it is a VST3 editor.
pub fn editor_window(ctrl: &dyn DeviceControl) -> Option<u64> {
    ctrl.as_any().downcast_ref::<Vst3Control>().and_then(|c| c.shared.editor.lock().as_ref().map(|e| e.window))
}
