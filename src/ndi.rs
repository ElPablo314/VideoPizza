//! NDI output: sends a virtual output over the network as an NDI source.
//! Uses the NDI runtime installed on the computer (NDI Tools / NDI Runtime), loaded at run time.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub struct Frame {
    pub w: usize,
    pub h: usize,
    /// BGRA, 4 bytes per pixel, rows top to bottom.
    pub data: Vec<u8>,
    pub fps: u32,
}

#[repr(C)]
struct SendCreate {
    p_ndi_name: *const u8,
    p_groups: *const u8,
    clock_video: bool,
    clock_audio: bool,
}

#[repr(C)]
struct VideoFrameV2 {
    xres: i32,
    yres: i32,
    fourcc: u32,
    frame_rate_n: i32,
    frame_rate_d: i32,
    picture_aspect_ratio: f32,
    frame_format_type: i32,
    timecode: i64,
    p_data: *const u8,
    line_stride_in_bytes: i32,
    p_metadata: *const u8,
    timestamp: i64,
}

const FOURCC_BGRA: u32 = (b'B' as u32) | ((b'G' as u32) << 8) | ((b'R' as u32) << 16) | ((b'A' as u32) << 24);
const FORMAT_PROGRESSIVE: i32 = 1;
const TIMECODE_SYNTHESIZE: i64 = i64::MAX;

type FnInit = unsafe extern "C" fn() -> bool;
type FnSendCreate = unsafe extern "C" fn(*const SendCreate) -> *mut std::ffi::c_void;
type FnSendDestroy = unsafe extern "C" fn(*mut std::ffi::c_void);
type FnSendVideo = unsafe extern "C" fn(*mut std::ffi::c_void, *const VideoFrameV2);
type FnConnections = unsafe extern "C" fn(*mut std::ffi::c_void, u32) -> i32;

struct Lib {
    handle: usize,
    send_create: FnSendCreate,
    send_destroy: FnSendDestroy,
    send_video: FnSendVideo,
    connections: FnConnections,
}

static LIB: OnceLock<Result<Lib, String>> = OnceLock::new();

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        pub fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        pub fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
}

fn runtime_paths() -> Vec<std::path::PathBuf> {
    let mut v = vec![];
    for var in ["NDI_RUNTIME_DIR_V6", "NDI_RUNTIME_DIR_V5", "NDI_RUNTIME_DIR_V4", "NDI_RUNTIME_DIR_V3"] {
        if let Some(d) = std::env::var_os(var) {
            v.push(std::path::PathBuf::from(d).join("Processing.NDI.Lib.x64.dll"));
        }
    }
    v.push(std::path::PathBuf::from(r"C:\Program Files\NDI\NDI 6 Runtime\v6\Processing.NDI.Lib.x64.dll"));
    v.push(std::path::PathBuf::from(r"C:\Program Files\NDI\NDI 5 Runtime\v5\Processing.NDI.Lib.x64.dll"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            v.push(d.join("Processing.NDI.Lib.x64.dll"));
        }
    }
    v
}

#[cfg(windows)]
fn load() -> Result<Lib, String> {
    let path = runtime_paths().into_iter().find(|p| p.is_file()).ok_or_else(|| "Runtime NDI non trovato: installa NDI Tools o NDI Runtime".to_string())?;
    let mut w: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    w.push(0);
    unsafe {
        let h = sys::LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), 0x0000_0008);
        if h.is_null() {
            return Err(format!("Impossibile caricare {}", path.display()));
        }
        let sym = |n: &str| -> Result<*mut std::ffi::c_void, String> {
            let mut c = n.as_bytes().to_vec();
            c.push(0);
            let p = sys::GetProcAddress(h, c.as_ptr());
            if p.is_null() {
                Err(format!("Il runtime NDI non ha la funzione {n}"))
            } else {
                Ok(p)
            }
        };
        let init: FnInit = std::mem::transmute(sym("NDIlib_initialize")?);
        let lib = Lib {
            handle: h as usize,
            send_create: std::mem::transmute::<*mut std::ffi::c_void, FnSendCreate>(sym("NDIlib_send_create")?),
            send_destroy: std::mem::transmute::<*mut std::ffi::c_void, FnSendDestroy>(sym("NDIlib_send_destroy")?),
            send_video: std::mem::transmute::<*mut std::ffi::c_void, FnSendVideo>(sym("NDIlib_send_send_video_v2")?),
            connections: std::mem::transmute::<*mut std::ffi::c_void, FnConnections>(sym("NDIlib_send_get_no_connections")?),
        };
        if !init() {
            return Err("Il runtime NDI non si avvia su questo processore".into());
        }
        Ok(lib)
    }
}

#[cfg(not(windows))]
fn load() -> Result<Lib, String> {
    Err("Uscita NDI disponibile solo su Windows in questa versione".into())
}

fn lib() -> Result<&'static Lib, String> {
    match LIB.get_or_init(load) {
        Ok(l) => Ok(l),
        Err(e) => Err(e.clone()),
    }
}

/// One NDI source, sending frames from its own thread so the window never waits for the network.
pub struct NdiOut {
    pub name: String,
    tx: SyncSender<Frame>,
    stop: Arc<AtomicBool>,
    connections: Arc<AtomicI32>,
    error: Arc<std::sync::Mutex<Option<String>>>,
    pub last_send: f64,
}

impl NdiOut {
    pub fn start(name: &str) -> Result<NdiOut, String> {
        let lib = lib()?;
        let (tx, rx): (SyncSender<Frame>, Receiver<Frame>) = sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(AtomicI32::new(0));
        let error = Arc::new(std::sync::Mutex::new(None));
        let (s2, c2, e2) = (stop.clone(), connections.clone(), error.clone());
        let cname = std::ffi::CString::new(name.replace('\0', "")).map_err(|e| e.to_string())?;
        std::thread::spawn(move || {
            let desc = SendCreate { p_ndi_name: cname.as_ptr() as *const u8, p_groups: std::ptr::null(), clock_video: false, clock_audio: false };
            let inst = unsafe { (lib.send_create)(&desc) };
            if inst.is_null() {
                *e2.lock().unwrap() = Some("NDI non è riuscito a creare la sorgente".into());
                return;
            }
            let mut last_poll = Instant::now() - Duration::from_secs(5);
            while !s2.load(Ordering::Relaxed) {
                match rx.recv_timeout(Duration::from_millis(300)) {
                    Ok(f) => {
                        let vf = VideoFrameV2 {
                            xres: f.w as i32,
                            yres: f.h as i32,
                            fourcc: FOURCC_BGRA,
                            frame_rate_n: f.fps.max(1) as i32 * 1000,
                            frame_rate_d: 1000,
                            picture_aspect_ratio: f.w as f32 / f.h.max(1) as f32,
                            frame_format_type: FORMAT_PROGRESSIVE,
                            timecode: TIMECODE_SYNTHESIZE,
                            p_data: f.data.as_ptr(),
                            line_stride_in_bytes: (f.w * 4) as i32,
                            p_metadata: std::ptr::null(),
                            timestamp: 0,
                        };
                        unsafe { (lib.send_video)(inst, &vf) };
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => break,
                }
                if last_poll.elapsed() > Duration::from_millis(700) {
                    last_poll = Instant::now();
                    c2.store(unsafe { (lib.connections)(inst, 0) }, Ordering::Relaxed);
                }
            }
            unsafe { (lib.send_destroy)(inst) };
        });
        Ok(NdiOut { name: name.to_string(), tx, stop, connections, error, last_send: -1.0 })
    }

    /// Hand a frame to the sending thread; dropped if the previous one is still being sent.
    pub fn send(&self, f: Frame) {
        match self.tx.try_send(f) {
            Ok(()) | Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {}
        }
    }

    pub fn connections(&self) -> i32 {
        self.connections.load(Ordering::Relaxed)
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
}

impl Drop for NdiOut {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[repr(C)]
struct FindCreate {
    show_local_sources: bool,
    p_groups: *const u8,
    p_extra_ips: *const u8,
}

#[repr(C)]
struct Source {
    p_ndi_name: *const std::os::raw::c_char,
    p_url_address: *const std::os::raw::c_char,
}

/// Names of the NDI sources visible on the network (used to check our own source is there).
#[cfg(windows)]
pub fn find_sources(wait_ms: u32) -> Result<Vec<String>, String> {
    let lib = lib()?;
    unsafe {
        let h = lib.handle as *mut std::ffi::c_void;
        let get = |n: &str| {
            let mut c = n.as_bytes().to_vec();
            c.push(0);
            sys::GetProcAddress(h, c.as_ptr())
        };
        let (a, b, c, d) = (get("NDIlib_find_create_v2"), get("NDIlib_find_wait_for_sources"), get("NDIlib_find_get_current_sources"), get("NDIlib_find_destroy"));
        if a.is_null() || b.is_null() || c.is_null() || d.is_null() {
            return Err("Il runtime NDI non ha le funzioni di ricerca".into());
        }
        let create: unsafe extern "C" fn(*const FindCreate) -> *mut std::ffi::c_void = std::mem::transmute(a);
        let wait: unsafe extern "C" fn(*mut std::ffi::c_void, u32) -> bool = std::mem::transmute(b);
        let current: unsafe extern "C" fn(*mut std::ffi::c_void, *mut u32) -> *const Source = std::mem::transmute(c);
        let destroy: unsafe extern "C" fn(*mut std::ffi::c_void) = std::mem::transmute(d);
        let desc = FindCreate { show_local_sources: true, p_groups: std::ptr::null(), p_extra_ips: std::ptr::null() };
        let f = create(&desc);
        if f.is_null() {
            return Err("Ricerca NDI non avviata".into());
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(wait_ms as u64) {
            wait(f, 500);
        }
        let mut n = 0u32;
        let p = current(f, &mut n);
        let mut names = vec![];
        for i in 0..n as usize {
            let s = &*p.add(i);
            if !s.p_ndi_name.is_null() {
                names.push(std::ffi::CStr::from_ptr(s.p_ndi_name).to_string_lossy().to_string());
            }
        }
        destroy(f);
        Ok(names)
    }
}

#[cfg(not(windows))]
pub fn find_sources(_wait_ms: u32) -> Result<Vec<String>, String> {
    Err("NDI non disponibile".into())
}

#[repr(C)]
struct RecvCreate {
    source: Source,
    color_format: i32,
    bandwidth: i32,
    allow_video_fields: bool,
    p_ndi_recv_name: *const std::os::raw::c_char,
}

/// A received picture: BGRA, rows top first, tightly packed.
pub struct InFrame {
    pub w: usize,
    pub h: usize,
    pub bgra: Vec<u8>,
}

/// Receive an NDI source by name: calls `on_frame` with each picture until `stop` is set.
/// Returns an error when it can't start.
#[cfg(windows)]
pub fn receive(name: &str, stop: Arc<AtomicBool>, mut on_frame: impl FnMut(InFrame) -> bool) -> Result<(), String> {
    let lib = lib()?;
    unsafe {
        let h = lib.handle as *mut std::ffi::c_void;
        let get = |n: &str| {
            let mut c = n.as_bytes().to_vec();
            c.push(0);
            sys::GetProcAddress(h, c.as_ptr())
        };
        let (a, b, c, d) = (get("NDIlib_recv_create_v3"), get("NDIlib_recv_capture_v2"), get("NDIlib_recv_free_video_v2"), get("NDIlib_recv_destroy"));
        if a.is_null() || b.is_null() || c.is_null() || d.is_null() {
            return Err("Il runtime NDI non ha le funzioni di ricezione".into());
        }
        let create: unsafe extern "C" fn(*const RecvCreate) -> *mut std::ffi::c_void = std::mem::transmute(a);
        let capture: unsafe extern "C" fn(*mut std::ffi::c_void, *mut VideoFrameV2, *mut std::ffi::c_void, *mut std::ffi::c_void, u32) -> i32 = std::mem::transmute(b);
        let free: unsafe extern "C" fn(*mut std::ffi::c_void, *const VideoFrameV2) = std::mem::transmute(c);
        let destroy: unsafe extern "C" fn(*mut std::ffi::c_void) = std::mem::transmute(d);
        let cname = std::ffi::CString::new(name.replace('\0', "")).map_err(|e| e.to_string())?;
        let rname = std::ffi::CString::new("VideoPizza").unwrap();
        // BGRX/BGRA pictures, full quality
        let desc = RecvCreate {
            source: Source { p_ndi_name: cname.as_ptr(), p_url_address: std::ptr::null() },
            color_format: 0,
            bandwidth: 100,
            allow_video_fields: false,
            p_ndi_recv_name: rname.as_ptr(),
        };
        let r = create(&desc);
        if r.is_null() {
            return Err(format!("NDI: non riesco a ricevere «{name}»"));
        }
        while !stop.load(Ordering::Relaxed) {
            let mut vf: VideoFrameV2 = std::mem::zeroed();
            let t = capture(r, &mut vf, std::ptr::null_mut(), std::ptr::null_mut(), 200);
            if t == 1 && !vf.p_data.is_null() && vf.xres > 0 && vf.yres > 0 {
                let (w, hh) = (vf.xres as usize, vf.yres as usize);
                let stride = (vf.line_stride_in_bytes as usize).max(w * 4);
                let mut bgra = vec![0u8; w * hh * 4];
                for y in 0..hh {
                    std::ptr::copy_nonoverlapping(vf.p_data.add(y * stride), bgra.as_mut_ptr().add(y * w * 4), w * 4);
                }
                free(r, &vf);
                if !on_frame(InFrame { w, h: hh, bgra }) {
                    break;
                }
            } else if t == 1 {
                free(r, &vf);
            }
        }
        destroy(r);
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn receive(_name: &str, _stop: Arc<AtomicBool>, _on_frame: impl FnMut(InFrame) -> bool) -> Result<(), String> {
    Err("NDI non disponibile".into())
}