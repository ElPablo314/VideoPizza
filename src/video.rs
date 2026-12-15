//! Video files, played as streams at full resolution: a background thread per playing video
//! runs the FFmpeg program (decoding on the NVIDIA card when it can) and keeps a few frames
//! ready ahead of the playhead. Frames stay in the video's own colour format (NV12 for normal
//! video, RGBA for formats with alpha or RGB such as HAP); the graphics card converts them.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Frames decoded ahead of the playhead.
pub const AHEAD: usize = 6;
/// Frames kept behind the playhead (small reverse steps don't need a new decode).
pub const HISTORY: usize = 3;
/// Largest picture decoded (bigger videos are scaled down to this width).
pub const MAX_WIDTH: u32 = 7680;

pub const VIDEO_EXTS: &[&str] = &["mp4", "mov", "avi", "mkv", "webm", "m4v", "mpg", "mpeg", "wmv", "mxf"];

pub fn is_video(path: &str) -> bool {
    Path::new(path)
        .extension()
        .map(|e| VIDEO_EXTS.contains(&e.to_string_lossy().to_lowercase().as_str()))
        .unwrap_or(false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixFmt {
    /// Full-size Y plane, then half-size interleaved U/V plane.
    Nv12,
    Rgba,
    /// Blue, green, red, alpha (NDI pictures).
    Bgra,
    /// A HAP frame's compressed texture, uploaded to the card as it is.
    Hap(crate::hap::Tex),
}

/// One decoded frame.
pub struct VFrame {
    pub idx: usize,
    pub w: usize,
    pub h: usize,
    pub fmt: PixFmt,
    /// BT.709 colours (HD and larger) rather than BT.601.
    pub bt709: bool,
    pub data: Vec<u8>,
}

impl VFrame {
    /// Colour of one pixel (0..1), for the processor compositor.
    pub fn rgb_at(&self, x: usize, y: usize) -> [f32; 3] {
        let (x, y) = (x.min(self.w - 1), y.min(self.h - 1));
        match self.fmt {
            PixFmt::Rgba => {
                let i = (y * self.w + x) * 4;
                [self.data[i] as f32 / 255.0, self.data[i + 1] as f32 / 255.0, self.data[i + 2] as f32 / 255.0]
            }
            PixFmt::Nv12 => {
                let yv = self.data[y * self.w + x] as f32;
                let uvi = self.w * self.h + (y / 2) * self.w + (x / 2) * 2;
                let u = self.data.get(uvi).copied().unwrap_or(128) as f32;
                let v = self.data.get(uvi + 1).copied().unwrap_or(128) as f32;
                yuv_to_rgb(yv, u, v, self.bt709)
            }
            PixFmt::Bgra => {
                let i = (y * self.w + x) * 4;
                [self.data[i + 2] as f32 / 255.0, self.data[i + 1] as f32 / 255.0, self.data[i] as f32 / 255.0]
            }
            PixFmt::Hap(t) => crate::hap::pixel(t, &self.data, self.w, x, y),
        }
    }
    fn size(w: usize, h: usize, fmt: PixFmt) -> usize {
        match fmt {
            PixFmt::Nv12 => w * h + w * h.div_ceil(2),
            PixFmt::Rgba | PixFmt::Bgra => w * h * 4,
            PixFmt::Hap(t) => t.frame_bytes(w, h),
        }
    }
}

/// Limited-range YUV (0..255 values) to RGB 0..1.
pub fn yuv_to_rgb(y: f32, u: f32, v: f32, bt709: bool) -> [f32; 3] {
    let y = (y - 16.0) / 219.0;
    let u = (u - 128.0) / 224.0;
    let v = (v - 128.0) / 224.0;
    let (r, g, b) = if bt709 {
        (y + 1.5748 * v, y - 0.1873 * u - 0.4681 * v, y + 1.8556 * u)
    } else {
        (y + 1.402 * v, y - 0.344136 * u - 0.714136 * v, y + 1.772 * u)
    };
    [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)]
}

#[derive(Clone, Debug)]
pub struct Probe {
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub duration: f64,
    pub fmt: PixFmt,
    /// HAP codec (played natively when the file allows).
    pub hap: bool,
}

struct State {
    want: usize,
    frames: VecDeque<Arc<VFrame>>,
    shown: Option<Arc<VFrame>>,
    quit: bool,
    hw: &'static str,
}

/// One playing stream of a video file (each layer that shows it has its own).
pub struct VideoClip {
    pub fps: f64,
    probe_duration: f64,
    /// Frame count once the end has been reached (0 until then).
    pub nframes: Arc<AtomicUsize>,
    pub error: Arc<Mutex<Option<String>>>,
    shared: Arc<(Mutex<State>, Condvar)>,
    pub touched: Mutex<Instant>,
    /// New frames asked for, and how many were ready in time (the rest showed an older one).
    pub asked: std::sync::atomic::AtomicU64,
    pub ready: std::sync::atomic::AtomicU64,
    last_asked: AtomicUsize,
}

impl VideoClip {
    pub fn fps(&self) -> f64 {
        self.fps
    }
    /// Length in seconds.
    pub fn duration(&self) -> f64 {
        let n = self.nframes.load(Ordering::Relaxed);
        if n > 0 {
            n as f64 / self.fps.max(1e-3)
        } else if self.probe_duration > 0.0 {
            self.probe_duration
        } else {
            3600.0
        }
    }
    /// Ask for frame `idx`: the decoder moves there, and the nearest frame ready now is
    /// returned (the one asked for when it has arrived; the previous one while it decodes).
    pub fn request(&self, idx: usize) -> Option<Arc<VFrame>> {
        *self.touched.lock().unwrap() = Instant::now();
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap();
        if st.want != idx {
            st.want = idx;
            cv.notify_all();
        }
        let window = (self.fps as usize).max(2);
        let mut best: Option<Arc<VFrame>> = None;
        for f in st.frames.iter() {
            if f.idx == idx {
                best = Some(f.clone());
                break;
            }
            if f.idx < idx && f.idx + window >= idx {
                best = Some(f.clone());
            }
        }
        if self.last_asked.swap(idx, Ordering::Relaxed) != idx {
            self.asked.fetch_add(1, Ordering::Relaxed);
            if best.as_ref().map(|b| b.idx == idx).unwrap_or(false) {
                self.ready.fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Some(b) = &best {
            st.shown = Some(b.clone());
            return best;
        }
        st.shown.clone()
    }
}

impl Drop for VideoClip {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap().quit = true;
        cv.notify_all();
    }
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

/// Find the FFmpeg programs: beside this app, on PATH, or where winget puts them.
pub fn find_tool(base: &str) -> Option<PathBuf> {
    let name = exe_name(base);
    let mut dirs: Vec<PathBuf> = vec![];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        dirs.push(local.join("Microsoft").join("WinGet").join("Links"));
        let pk = local.join("Microsoft").join("WinGet").join("Packages");
        if let Ok(rd) = std::fs::read_dir(&pk) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().to_lowercase().contains("ffmpeg") {
                    if let Ok(sub) = std::fs::read_dir(e.path()) {
                        for s in sub.flatten() {
                            dirs.push(s.path().join("bin"));
                        }
                    }
                }
            }
        }
    }
    dirs.into_iter().map(|d| d.join(&name)).find(|p| p.is_file())
}

fn decoders() -> &'static Mutex<HashMap<String, &'static str>> {
    static D: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    D.get_or_init(|| Mutex::new(HashMap::new()))
}

/// How a video file was last decoded ("scheda video (NVDEC)" or "processore"; empty before).
pub fn decoder_for(file: &str) -> &'static str {
    decoders().lock().unwrap().get(file).copied().unwrap_or("")
}

fn tools() -> Option<(PathBuf, PathBuf)> {
    static T: OnceLock<Option<(PathBuf, PathBuf)>> = OnceLock::new();
    T.get_or_init(|| Some((find_tool("ffmpeg")?, find_tool("ffprobe")?))).clone()
}

fn command(path: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c
}

fn run_probe(ffprobe: &Path, file: &str) -> Result<Probe, String> {
    let out = command(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,r_frame_rate,pix_fmt,codec_name:format=duration",
            "-of",
            "default=nw=1",
            file,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("FFprobe non avviabile: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (mut w, mut h, mut fps, mut duration) = (0u32, 0u32, 25.0f64, 0.0f64);
    let (mut pix, mut codec) = (String::new(), String::new());
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "width" => w = v.trim().parse().unwrap_or(0),
            "height" => h = v.trim().parse().unwrap_or(0),
            "r_frame_rate" => {
                if let Some((a, b)) = v.trim().split_once('/') {
                    let (a, b): (f64, f64) = (a.parse().unwrap_or(25.0), b.parse().unwrap_or(1.0));
                    if b > 0.0 && a > 0.0 {
                        fps = a / b;
                    }
                }
            }
            "duration" => duration = v.trim().parse().unwrap_or(0.0),
            "pix_fmt" => pix = v.trim().to_string(),
            "codec_name" => codec = v.trim().to_string(),
            _ => {}
        }
    }
    if w == 0 || h == 0 {
        return Err(format!("Non riesco a leggere il video Â«{}Â»", Path::new(file).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()));
    }
    // RGB and alpha formats (HAP, ProRes 4444, PNG/QuickTime Animation...) stay RGBA; ordinary
    // video stays YUV and is converted by the graphics card
    let rgb = codec == "hap" || pix.starts_with("rgb") || pix.starts_with("bgr") || pix.starts_with("gbr") || pix.starts_with("argb") || pix.starts_with("abgr") || pix.starts_with("yuva") || pix.contains("pal8");
    let fps = if fps > 0.0 && fps <= 240.0 { fps } else { 25.0 };
    // scale down only beyond 8K, keeping even sizes for YUV
    let (mut w, mut h) = (w, h);
    if w > MAX_WIDTH {
        h = ((h as f64 * MAX_WIDTH as f64 / w as f64) as u32).max(2);
        w = MAX_WIDTH;
    }
    if !rgb {
        w = (w & !1).max(2);
        h = (h & !1).max(2);
    }
    Ok(Probe { w, h, fps, duration, fmt: if rgb { PixFmt::Rgba } else { PixFmt::Nv12 }, hap: codec == "hap" })
}

/// Size, frame rate, length and colour format of a video file (asked once per file).
pub fn probe(file: &str) -> Result<Probe, String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Result<Probe, String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(p) = cache.lock().unwrap().get(file) {
        return p.clone();
    }
    let r = match tools() {
        Some((_, ffprobe)) => run_probe(&ffprobe, file),
        None => Err("FFmpeg non trovato: installalo per usare i file video".into()),
    };
    cache.lock().unwrap().insert(file.to_string(), r.clone());
    r
}

/// The FFmpeg run feeding one stream, started at frame `from`.
struct Decoder {
    child: Child,
    out: ChildStdout,
}

impl Decoder {
    fn start(ffmpeg: &Path, file: &str, p: &Probe, from: usize, hw: bool) -> Option<Decoder> {
        let mut c = command(ffmpeg);
        c.args(["-v", "error", "-nostdin"]);
        if hw {
            // decode on the NVIDIA card (NVDEC); the frames come back already in NV12
            c.args(["-hwaccel", "cuda"]);
        }
        if from > 0 {
            c.args(["-ss", &format!("{:.4}", from as f64 / p.fps)]);
        }
        c.args(["-i", file, "-an", "-sn"]);
        let mut vf = vec![];
        if (p.w, p.h) != (0, 0) {
            vf.push(format!("scale={}:{}:flags=fast_bilinear", p.w, p.h));
        }
        c.args(["-vf", &vf.join(",")]);
        c.args(["-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", if p.fmt == PixFmt::Nv12 { "nv12" } else { "rgba" }, "-"]);
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let out = child.stdout.take()?;
        Some(Decoder { child, out })
    }
    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Start a stream of a video file; frames arrive in the background.
pub fn open(file: &str) -> Arc<VideoClip> {
    let shared = Arc::new((Mutex::new(State { want: 0, frames: VecDeque::new(), shown: None, quit: false, hw: "" }), Condvar::new()));
    let error = Arc::new(Mutex::new(None));
    let nframes = Arc::new(AtomicUsize::new(0));
    let p = match probe(file) {
        Ok(p) => p,
        Err(e) => {
            *error.lock().unwrap() = Some(e);
            return Arc::new(VideoClip { fps: 25.0, probe_duration: 0.0, nframes, error, shared, touched: Mutex::new(Instant::now()), asked: Default::default(), ready: Default::default(), last_asked: AtomicUsize::new(usize::MAX) });
        }
    };
    let clip = Arc::new(VideoClip {
        fps: p.fps,
        probe_duration: p.duration,
        nframes: nframes.clone(),
        error: error.clone(),
        shared: shared.clone(),
        touched: Mutex::new(Instant::now()),
        asked: Default::default(),
        ready: Default::default(),
        last_asked: AtomicUsize::new(usize::MAX),
    });
    let file = file.to_string();
    if p.hap && std::env::var("PALCO_HAP_FFMPEG").is_err() {
        if let Some(s) = crate::hap::open(Path::new(&file)) {
            nframes.store(s.offsets.len(), Ordering::Relaxed);
            decoders().lock().unwrap().insert(file.clone(), "HAP diretto sulla scheda video");
            std::thread::Builder::new().name("hap".into()).spawn(move || hap_loop(&file, s, &shared, &error)).ok();
            return clip;
        }
    }
    let Some((ffmpeg, _)) = tools() else {
        *error.lock().unwrap() = Some("FFmpeg non trovato: installalo per usare i file video".into());
        return clip;
    };
    std::thread::Builder::new()
        .name("video".into())
        .spawn(move || decode_loop(&ffmpeg, &file, &p, &shared, &nframes, &error))
        .ok();
    clip
}

/// HAP streams: any frame can be read straight from the file, so keep the frames around the
/// playhead ready (a few ahead, wrapping round for loops) and jump at once when it moves.
fn hap_loop(file: &str, s: crate::hap::Samples, shared: &(Mutex<State>, Condvar), error: &Mutex<Option<String>>) {
    let mut f = match std::fs::File::open(file) {
        Ok(f) => f,
        Err(e) => {
            *error.lock().unwrap() = Some(format!("Non riesco ad aprire il video: {e}"));
            return;
        }
    };
    use std::io::{Seek, SeekFrom};
    let n = s.offsets.len();
    let len = s.tex.frame_bytes(s.w, s.h);
    let mut buf: Vec<u8> = vec![];
    shared.0.lock().unwrap().hw = "HAP diretto sulla scheda video";
    let mut bad = 0u32;
    loop {
        let next = {
            let (lock, cv) = shared;
            let mut st = lock.lock().unwrap();
            if st.quit {
                break;
            }
            let want = st.want.min(n - 1);
            let keep = |i: usize| {
                let d = (i + n - want) % n;
                d <= AHEAD || n - d <= HISTORY
            };
            st.frames.retain(|f| keep(f.idx));
            match (0..=AHEAD.min(n - 1)).map(|k| (want + k) % n).find(|i| !st.frames.iter().any(|f| f.idx == *i)) {
                Some(i) => i,
                None => {
                    let _ = cv.wait_timeout(st, Duration::from_millis(30));
                    continue;
                }
            }
        };
        buf.resize(s.sizes[next] as usize, 0);
        let ok = f.seek(SeekFrom::Start(s.offsets[next])).is_ok() && f.read_exact(&mut buf).is_ok();
        let data = if ok { crate::hap::decode(&buf, len) } else { None };
        let data = match data {
            Some(d) => {
                bad = 0;
                d
            }
            None => {
                bad += 1;
                if bad > 30 {
                    *error.lock().unwrap() = Some("Fotogrammi HAP non leggibili".into());
                    break;
                }
                vec![0u8; len]
            }
        };
        let fr = Arc::new(VFrame { idx: next, w: s.w, h: s.h, fmt: PixFmt::Hap(s.tex), bt709: false, data });
        shared.0.lock().unwrap().frames.push_back(fr);
    }
}

fn decode_loop(ffmpeg: &Path, file: &str, p: &Probe, shared: &(Mutex<State>, Condvar), nframes: &AtomicUsize, error: &Mutex<Option<String>>) {
    let (w, h) = (p.w as usize, p.h as usize);
    let size = VFrame::size(w, h, p.fmt);
    let bt709 = h >= 720;
    let mut hw = std::env::var("PALCO_SWDEC").is_err();
    let mut dec: Option<Decoder> = None;
    let mut pos = 0usize; // index of the next frame the decoder will give
    let mut start_pos = 0usize; // where the current decoder started
    let mut hw_proven = false; // the NVIDIA decoder has given frames for this file
    let mut empty_runs = 0u32;
    let reach = ((p.fps * 0.5) as usize).max(4);
    loop {
        // decide what to do next
        let (seek_to, wait) = {
            let (lock, cv) = shared;
            let mut st = lock.lock().unwrap();
            if st.quit {
                break;
            }
            let want = st.want;
            let exact = st.frames.iter().position(|f| f.idx == want);
            let near = exact.or_else(|| st.frames.iter().rposition(|f| f.idx < want && f.idx + reach >= want));
            if let Some(cp) = near {
                let drop = cp.saturating_sub(HISTORY);
                st.frames.drain(..drop);
            }
            let cp = near.map(|c| c.min(HISTORY));
            let ahead = cp.map(|c| st.frames.len() - 1 - c).unwrap_or(0);
            // a decoder a little behind keeps going (starting a new one costs more than catching
            // up); only a real jump, or falling 2 s behind, starts again at the playhead
            let far = ((p.fps * 2.0) as usize).max(8);
            let approaching = dec.is_some() && want >= pos && want <= pos + far;
            if exact.is_none() && approaching && st.frames.len() > 1 {
                // behind the playhead: what is decoded is already late, keep only the newest
                let keep = st.frames.len() - 1;
                st.frames.drain(..keep);
            }
            if exact.is_none() && !approaching && !(near.is_some() && dec.is_some() && pos > want && pos <= want + AHEAD + 1) {
                (Some(want), false)
            } else if exact.is_some() && ahead >= AHEAD {
                (None, true)
            } else if exact.is_some() && st.frames.len() > HISTORY + AHEAD + reach {
                // decoding far ahead of a paused or slow playhead: hold
                let _ = cv.wait_timeout(st, Duration::from_millis(20));
                continue;
            } else {
                (None, false)
            }
        };
        if wait {
            let (lock, cv) = shared;
            let st = lock.lock().unwrap();
            let _ = cv.wait_timeout(st, Duration::from_millis(30));
            continue;
        }
        if let Some(to) = seek_to {
            if let Some(d) = dec.take() {
                d.stop();
            }
            shared.0.lock().unwrap().frames.clear();
            let n = nframes.load(Ordering::Relaxed);
            let to = if n > 0 { to.min(n - 1) } else { to };
            dec = Decoder::start(ffmpeg, file, p, to, hw);
            if dec.is_none() {
                *error.lock().unwrap() = Some("FFmpeg non avviabile".into());
                break;
            }
            pos = to;
            start_pos = to;
            let how = if hw { "scheda video (NVDEC)" } else { "processore" };
            shared.0.lock().unwrap().hw = how;
            decoders().lock().unwrap().insert(file.to_string(), how);
        }
        // read one frame
        let mut buf = vec![0u8; size];
        let ok = dec.as_mut().map(|d| d.out.read_exact(&mut buf).is_ok()).unwrap_or(false);
        if ok {
            empty_runs = 0;
            let f = Arc::new(VFrame { idx: pos, w, h, fmt: p.fmt, bt709, data: buf });
            shared.0.lock().unwrap().frames.push_back(f);
            pos += 1;
            continue;
        }
        // end of the file (or the decoder failed)
        let read = pos - start_pos;
        if let Some(d) = dec.take() {
            d.stop();
        }
        if read == 0 && hw && !hw_proven {
            // no frames with the NVIDIA decoder: try again on the processor, same place
            hw = false;
            continue;
        }
        if read == 0 && start_pos == 0 {
            *error.lock().unwrap() = Some("Il video non contiene fotogrammi leggibili".into());
            break;
        }
        if read > 0 {
            hw_proven = true;
        }
        let n = nframes.load(Ordering::Relaxed);
        if pos > 0 && (n == 0 || pos < n) {
            nframes.store(pos, Ordering::Relaxed);
        }
        empty_runs += 1;
        if empty_runs > 3 {
            std::thread::sleep(Duration::from_millis(30));
        }
        // start over from the beginning, so a loop finds its first frames ready
        dec = Decoder::start(ffmpeg, file, p, 0, hw);
        pos = 0;
        start_pos = 0;
        if dec.is_none() {
            break;
        }
    }
    if let Some(d) = dec.take() {
        d.stop();
    }
}
