//! Live inputs: capture cards (Blackmagic DeckLink / Intensity / UltraStudio through their
//! Desktop Video driver, Elgato, Magewell…), webcams and NDI webcams, read with FFmpeg from
//! Windows' DirectShow. A Video layer shows one when its media is "live:<device name>". The
//! newest frame is kept and shown; one reader per device, closed when nobody shows it.

use crate::video::{find_tool, PixFmt, VFrame};
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PREFIX: &str = "live:";

fn command(path: &std::path::Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Capture cards' own names, to point them out in the lists.
pub fn is_blackmagic(name: &str) -> bool {
    let n = name.to_lowercase();
    ["decklink", "blackmagic", "intensity", "ultrastudio"].iter().any(|k| n.contains(k))
}

/// NDI sources on the network are named "NDI: <source>" among the inputs.
pub const NDI_PREFIX: &str = "NDI: ";

/// (inputs found, a search running)
fn device_cache() -> &'static Mutex<(Option<Vec<String>>, bool)> {
    static C: OnceLock<Mutex<(Option<Vec<String>>, bool)>> = OnceLock::new();
    C.get_or_init(|| Mutex::new((None, false)))
}

/// The inputs found so far: capture devices (FFmpeg / DirectShow) and NDI sources. The search
/// runs in the background (NDI takes a moment); `refresh` starts a new one.
pub fn devices(refresh: bool) -> Vec<String> {
    let mut c = device_cache().lock().unwrap();
    if (refresh || c.0.is_none()) && !c.1 {
        c.1 = true;
        std::thread::spawn(|| {
            let mut v = list_devices();
            if let Ok(ndi) = crate::ndi::find_sources(1500) {
                v.extend(ndi.into_iter().map(|n| format!("{NDI_PREFIX}{n}")));
            }
            let mut c = device_cache().lock().unwrap();
            *c = (Some(v), false);
        });
    }
    c.0.clone().unwrap_or_default()
}

/// A search for inputs is running.
pub fn searching() -> bool {
    device_cache().lock().unwrap().1
}

/// A real camera (the laptop's webcam, a USB camera), not a virtual one like NDI Webcam.
pub fn is_webcam(name: &str) -> bool {
    let n = name.to_lowercase();
    let camera = ["webcam", "camera", "cam ", "integrated", "facetime"].iter().any(|k| n.contains(k)) || n.ends_with("cam");
    let virtual_cam = ["ndi", "virtual", "obs", "snap", "xsplit", "manycam"].iter().any(|k| n.contains(k));
    camera && !virtual_cam && !name.starts_with(NDI_PREFIX)
}

/// The first real webcam, if there is one (the laptop's own, usually).
pub fn webcam() -> Option<String> {
    devices(false).into_iter().find(|d| is_webcam(d))
}

/// How an input is shown in the lists.
pub fn label(name: &str) -> String {
    if name.starts_with(NDI_PREFIX) {
        format!("📡 {name}")
    } else if is_blackmagic(name) {
        format!("📹 {name}  (Blackmagic)")
    } else if is_webcam(name) {
        format!("📷 {name}  (webcam)")
    } else {
        format!("📹 {name}")
    }
}

fn list_devices() -> Vec<String> {
    let Some(ff) = find_tool("ffmpeg") else { return vec![] };
    let Ok(out) = command(&ff).args(["-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"]).stdin(Stdio::null()).output() else {
        return vec![];
    };
    let text = String::from_utf8_lossy(&out.stderr);
    let mut v = vec![];
    for line in text.lines() {
        // [dshow @ …] "Decklink Video Capture" (video)
        if !line.trim_end().ends_with("(video)") {
            continue;
        }
        if let (Some(a), Some(b)) = (line.find('"'), line.rfind('"')) {
            if b > a {
                v.push(line[a + 1..b].to_string());
            }
        }
    }
    // capture cards first, then real webcams, then the rest (virtual cameras)
    v.sort_by_key(|n| if is_blackmagic(n) { 0 } else if is_webcam(n) { 1 } else { 2 });
    v
}

/// One live input being read.
pub struct LiveClip {
    latest: Mutex<Option<Arc<VFrame>>>,
    pub error: Mutex<Option<String>>,
    pub touched: Mutex<Instant>,
    quit: Arc<AtomicBool>,
}

impl LiveClip {
    /// The newest frame (None until the first arrives).
    pub fn frame(&self) -> Option<Arc<VFrame>> {
        *self.touched.lock().unwrap() = Instant::now();
        self.latest.lock().unwrap().clone()
    }
}

impl Drop for LiveClip {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Relaxed);
    }
}

/// Start reading a capture device.
pub fn open(device: &str) -> Arc<LiveClip> {
    let quit = Arc::new(AtomicBool::new(false));
    let clip = Arc::new(LiveClip { latest: Mutex::new(None), error: Mutex::new(None), touched: Mutex::new(Instant::now()), quit: quit.clone() });
    if let Some(src) = device.strip_prefix(NDI_PREFIX) {
        // an NDI source: received with the NDI runtime, pictures in BGRA
        let (src, weak, q) = (src.to_string(), Arc::downgrade(&clip), quit.clone());
        std::thread::Builder::new()
            .name("ndi-in".into())
            .spawn(move || {
                let mut idx = 0usize;
                let w2 = weak.clone();
                let r = crate::ndi::receive(&src, q, move |f| {
                    let Some(c) = w2.upgrade() else { return false };
                    *c.latest.lock().unwrap() = Some(Arc::new(VFrame { idx, w: f.w, h: f.h, fmt: PixFmt::Bgra, bt709: true, data: f.bgra }));
                    idx += 1;
                    true
                });
                if let (Err(e), Some(c)) = (r, weak.upgrade()) {
                    *c.error.lock().unwrap() = Some(e);
                }
            })
            .ok();
        return clip;
    }
    let Some(ff) = find_tool("ffmpeg") else {
        *clip.error.lock().unwrap() = Some("FFmpeg non trovato: serve per gli ingressi live".into());
        return clip;
    };
    let device = device.to_string();
    let weak = Arc::downgrade(&clip);
    std::thread::Builder::new()
        .name("live".into())
        .spawn(move || {
            let child = command(&ff)
                .args(["-hide_banner", "-f", "dshow", "-rtbufsize", "256M", "-i", &format!("video={device}"), "-an", "-f", "rawvideo", "-pix_fmt", "nv12", "-"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) => {
                    if let Some(c) = weak.upgrade() {
                        *c.error.lock().unwrap() = Some(format!("FFmpeg non avviabile: {e}"));
                    }
                    return;
                }
            };
            // the picture size is in FFmpeg's description of the input
            let (tx, rx) = std::sync::mpsc::channel::<(usize, usize)>();
            let errlog = Arc::new(Mutex::new(String::new()));
            if let Some(err) = child.stderr.take() {
                let errlog = errlog.clone();
                std::thread::spawn(move || {
                    let mut sent = false;
                    for line in BufReader::new(err).lines().map_while(Result::ok) {
                        if !sent && line.contains("Video:") {
                            if let Some(wh) = size_in(&line) {
                                let _ = tx.send(wh);
                                sent = true;
                            }
                        }
                        let mut l = errlog.lock().unwrap();
                        if l.len() < 4000 {
                            l.push_str(&line);
                            l.push('\n');
                        }
                    }
                });
            }
            let Ok((w, h)) = rx.recv_timeout(Duration::from_secs(15)) else {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(c) = weak.upgrade() {
                    let log = errlog.lock().unwrap().clone();
                    let why = if log.contains("Could not find") || log.contains("I/O error") { "dispositivo non trovato o già in uso" } else { "nessuna immagine dal dispositivo" };
                    *c.error.lock().unwrap() = Some(format!("Ingresso live «{device}»: {why}"));
                }
                return;
            };
            let size = w * h + w * h.div_ceil(2);
            let mut out = child.stdout.take().unwrap();
            let mut idx = 0usize;
            loop {
                if quit.load(Ordering::Relaxed) {
                    break;
                }
                let mut buf = vec![0u8; size];
                if out.read_exact(&mut buf).is_err() {
                    if let Some(c) = weak.upgrade() {
                        *c.error.lock().unwrap() = Some(format!("Ingresso live «{device}» interrotto"));
                    }
                    break;
                }
                let Some(c) = weak.upgrade() else { break };
                *c.latest.lock().unwrap() = Some(Arc::new(VFrame { idx, w, h, fmt: PixFmt::Nv12, bt709: h >= 720, data: buf }));
                idx += 1;
            }
            let _ = child.kill();
            let _ = child.wait();
        })
        .ok();
    clip
}

/// "1920x1080" in a line of FFmpeg's stream description.
fn size_in(line: &str) -> Option<(usize, usize)> {
    for part in line.split([',', ' ']) {
        if let Some((a, b)) = part.split_once('x') {
            if let (Ok(w), Ok(h)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                if w >= 16 && h >= 16 && w <= 8192 && h <= 8192 {
                    return Some((w & !1, h & !1));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_size() {
        let l = "  Stream #0:0: Video: mjpeg (Baseline) (MJPG / 0x47504A4D), yuvj422p(pc, bt470bg/unknown/unknown), 1920x1080, 30 fps, 30 tbr, 10000k tbn";
        assert_eq!(super::size_in(l), Some((1920, 1080)));
        assert!(super::is_blackmagic("Decklink Video Capture"));
        assert!(super::is_webcam("ASUS FHD webcam"));
        assert!(super::is_webcam("Integrated Camera"));
        assert!(!super::is_webcam("NDI Webcam Video 1"));
    }
}
