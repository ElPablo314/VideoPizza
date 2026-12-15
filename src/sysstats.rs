//! Computer load shown next to the output fps: processor, graphics card and memory use in percent.
//! A background thread samples them twice a second; the interface only reads the last values.

use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub ram: Option<f32>,
}

static SHARED: OnceLock<Arc<Mutex<Stats>>> = OnceLock::new();

/// The latest sample (starts the sampler the first time it is asked).
pub fn get() -> Stats {
    let s = SHARED.get_or_init(|| {
        let s = Arc::new(Mutex::new(Stats::default()));
        let w = s.clone();
        let _ = std::thread::Builder::new().name("sysstats".into()).spawn(move || run(w));
        s
    });
    s.lock().map(|g| *g).unwrap_or_default()
}

/// %APPDATA%\VideoPizza\view.json: whether the fps and the load are shown (both by default).
fn view_file() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))?;
    Some(base.join("VideoPizza").join("view.json"))
}

/// (show fps, show load %).
pub fn load_view() -> (bool, bool) {
    let v: Option<serde_json::Value> = view_file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok());
    let b = |k: &str| v.as_ref().and_then(|v| v.get(k)).and_then(|x| x.as_bool()).unwrap_or(true);
    (b("show_fps"), b("show_usage"))
}

pub fn store_view(show_fps: bool, show_usage: bool) {
    if let Some(p) = view_file() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, serde_json::json!({ "show_fps": show_fps, "show_usage": show_usage }).to_string());
    }
}

#[cfg(windows)]
fn run(out: Arc<Mutex<Stats>>) {
    let mut cpu = win::Cpu::new();
    let mut gpu = win::Gpu::new();
    loop {
        let st = Stats { cpu: cpu.sample(), gpu: gpu.sample(), ram: win::ram() };
        if let Ok(mut g) = out.lock() {
            *g = st;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

#[cfg(not(windows))]
fn run(_out: Arc<Mutex<Stats>>) {}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }
    impl FileTime {
        fn v(self) -> u64 {
            ((self.hi as u64) << 32) | self.lo as u64
        }
    }

    #[repr(C)]
    struct MemStatus {
        len: u32,
        load: u32,
        rest: [u64; 7],
    }

    #[repr(C)]
    struct PdhValue {
        status: u32,
        _pad: u32,
        value: f64,
    }

    #[repr(C)]
    struct PdhItem {
        name: *const u16,
        value: PdhValue,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct NvUtil {
        gpu: u32,
        mem: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
        fn GlobalMemoryStatusEx(m: *mut MemStatus) -> i32;
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    #[link(name = "pdh")]
    extern "system" {
        fn PdhOpenQueryW(src: *const u16, user: usize, q: *mut isize) -> u32;
        fn PdhAddEnglishCounterW(q: isize, path: *const u16, user: usize, c: *mut isize) -> u32;
        fn PdhCollectQueryData(q: isize) -> u32;
        fn PdhGetFormattedCounterArrayW(c: isize, fmt: u32, size: *mut u32, count: *mut u32, items: *mut PdhItem) -> u32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Whole-computer processor use, from the idle/busy time between two samples.
    pub struct Cpu {
        last: Option<(u64, u64)>,
    }
    impl Cpu {
        pub fn new() -> Self {
            Cpu { last: None }
        }
        pub fn sample(&mut self) -> Option<f32> {
            let (mut i, mut k, mut u) = (FileTime::default(), FileTime::default(), FileTime::default());
            if unsafe { GetSystemTimes(&mut i, &mut k, &mut u) } == 0 {
                return None;
            }
            // Kernel time already includes idle time.
            let (idle, total) = (i.v(), k.v() + u.v());
            let r = self.last.and_then(|(li, lt)| {
                let dt = total.saturating_sub(lt);
                (dt > 0).then(|| (1.0 - idle.saturating_sub(li) as f32 / dt as f32).clamp(0.0, 1.0) * 100.0)
            });
            self.last = Some((idle, total));
            r
        }
    }

    pub fn ram() -> Option<f32> {
        let mut m = MemStatus { len: std::mem::size_of::<MemStatus>() as u32, load: 0, rest: [0; 7] };
        (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m.load as f32)
    }

    type NvInit = unsafe extern "C" fn() -> i32;
    type NvHandle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
    type NvRates = unsafe extern "C" fn(*mut c_void, *mut NvUtil) -> i32;

    /// Graphics card use: NVIDIA's own library when present, otherwise Windows' GPU counters
    /// (the same numbers Task Manager shows for the 3D engine).
    pub enum Gpu {
        Nvidia { dev: *mut c_void, rates: NvRates },
        Pdh { counter: isize, query: isize },
        None,
    }
    unsafe impl Send for Gpu {}

    impl Gpu {
        pub fn new() -> Self {
            if let Some(g) = Self::nvidia() {
                return g;
            }
            unsafe {
                let mut q = 0isize;
                if PdhOpenQueryW(std::ptr::null(), 0, &mut q) != 0 {
                    return Gpu::None;
                }
                let mut c = 0isize;
                let path = wide("\\GPU Engine(*engtype_3D)\\Utilization Percentage");
                if PdhAddEnglishCounterW(q, path.as_ptr(), 0, &mut c) != 0 {
                    return Gpu::None;
                }
                PdhCollectQueryData(q);
                Gpu::Pdh { counter: c, query: q }
            }
        }

        fn nvidia() -> Option<Self> {
            unsafe {
                let name = wide("nvml.dll");
                // Search System32 only (where the NVIDIA driver puts it).
                let h = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), 0x0000_0800);
                if h.is_null() {
                    return None;
                }
                let f = |n: &[u8]| GetProcAddress(h, n.as_ptr());
                let (pi, ph, pr) = (f(b"nvmlInit_v2\0"), f(b"nvmlDeviceGetHandleByIndex_v2\0"), f(b"nvmlDeviceGetUtilizationRates\0"));
                if pi.is_null() || ph.is_null() || pr.is_null() {
                    return None;
                }
                let init: NvInit = std::mem::transmute(pi);
                let handle: NvHandle = std::mem::transmute(ph);
                let rates: NvRates = std::mem::transmute(pr);
                if init() != 0 {
                    return None;
                }
                let mut dev = std::ptr::null_mut();
                if handle(0, &mut dev) != 0 || dev.is_null() {
                    return None;
                }
                Some(Gpu::Nvidia { dev, rates })
            }
        }

        pub fn sample(&mut self) -> Option<f32> {
            match self {
                Gpu::Nvidia { dev, rates } => {
                    let mut u = NvUtil::default();
                    (unsafe { rates(*dev, &mut u) } == 0).then_some(u.gpu.min(100) as f32)
                }
                Gpu::Pdh { counter, query } => unsafe {
                    if PdhCollectQueryData(*query) != 0 {
                        return None;
                    }
                    const DOUBLE: u32 = 0x0000_0200;
                    let (mut size, mut count) = (0u32, 0u32);
                    PdhGetFormattedCounterArrayW(*counter, DOUBLE, &mut size, &mut count, std::ptr::null_mut());
                    if size == 0 {
                        return Some(0.0);
                    }
                    let n = (size as usize).div_ceil(std::mem::size_of::<PdhItem>()) + 1;
                    let mut buf: Vec<PdhItem> = Vec::with_capacity(n);
                    if PdhGetFormattedCounterArrayW(*counter, DOUBLE, &mut size, &mut count, buf.as_mut_ptr()) != 0 {
                        return None;
                    }
                    buf.set_len(count as usize);
                    // Sum per adapter/engine, keep the busiest one (as Task Manager does).
                    let mut per: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
                    for it in &buf {
                        if it.value.status > 1 {
                            continue;
                        }
                        let name = if it.name.is_null() {
                            String::new()
                        } else {
                            let mut l = 0;
                            while *it.name.add(l) != 0 {
                                l += 1;
                            }
                            String::from_utf16_lossy(std::slice::from_raw_parts(it.name, l))
                        };
                        // "pid_1234_luid_0x..._phys_0_eng_0_engtype_3D" → key from "luid" on.
                        let key = name.find("luid").map(|p| name[p..].to_string()).unwrap_or(name);
                        *per.entry(key).or_default() += it.value.value;
                    }
                    let best = per.values().cloned().fold(0.0, f64::max);
                    Some(best.clamp(0.0, 100.0) as f32)
                },
                Gpu::None => None,
            }
        }
    }
}
