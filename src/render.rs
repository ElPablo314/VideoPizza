//! Software compositor: turns the layers of a track into a picture for each screen.

use crate::model::*;
use crate::video::{is_video, VideoClip};
use std::collections::HashMap;
use std::sync::Arc;

pub type Px = [f32; 4];

pub const CLIP_FPS: f64 = 30.0;
pub const CLIP_FRAMES: f64 = 300.0;
pub const CLIPS: &[&str] = &["Plasma", "Color bars", "Rings", "Waves", "Countdown"];

/// A built-in clip's name, also for shows saved when the clips had Italian names.
pub fn clip_name(name: &str) -> &str {
    match name {
        "Barre colore" => "Color bars",
        "Anelli" => "Rings",
        "Onde" => "Waves",
        "Conto alla rovescia" => "Countdown",
        n => n,
    }
}

pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
}

#[derive(Clone)]
pub struct FrameCtx {
    pub beat: f64,
    pub playing: bool,
    pub dt: f64,
    pub wall: f64,
    pub jumped: bool,
    pub master: f32,
}

#[derive(Default)]
pub struct VState {
    pub frame: f64,
    pub was_active: bool,
    pub media: String,
    pub prev_media: Option<String>,
    pub prev_frame: f64,
    pub trans_start: f64,
}

#[derive(Default)]
pub struct Engine {
    pub images: HashMap<String, Option<Arc<Img>>>,
    pub videos: HashMap<String, Arc<VideoClip>>,
    /// Live inputs being read (capture cards, webcams), by device name.
    pub lives: HashMap<String, Arc<crate::live::LiveClip>>,
    /// The stage's screens this frame (for layers spread across several of them).
    pub stage_screens: Vec<Screen>,
    pub last_error: Option<String>,
    pub vstate: HashMap<u64, VState>,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp01((x - e0) / (e1 - e0).max(1e-6));
    t * t * (3.0 - 2.0 * t)
}
fn luma(c: &Px) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}
fn hash(x: u32, y: u32, z: u32) -> f32 {
    let mut h = x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263) ^ z.wrapping_mul(2147483647);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^= h >> 16;
    (h & 0xffffff) as f32 / 16777216.0
}

/// Stable pseudo-random number in 0..1 for placing things (people on the stage).
pub fn rnd(i: u32, k: u32) -> f32 {
    hash(i, k, 99)
}

pub fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i as i32 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// Size of the logo in the test pattern, as a share of the picture's height.
pub const LOGO_SIZE: f32 = 0.34;
/// Side of the logo picture in pixels.
pub const LOGO_PX: usize = 512;

/// The VideoPizza logo (the pizza), RGBA, made once.
pub fn logo_rgba() -> &'static [u8] {
    static L: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    L.get_or_init(|| crate::icon::pizza_rgba(LOGO_PX as u32))
}

/// The logo's colour at (x, y) in 0..1 (bilinear), straight alpha.
fn logo_at(x: f32, y: f32) -> Px {
    let img = logo_rgba();
    let n = LOGO_PX;
    let fx = (x * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
    let fy = (y * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
    let (x0, y0) = (fx as usize, fy as usize);
    let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let px = |x: usize, y: usize, k: usize| img[(y * n + x) * 4 + k] as f32 / 255.0;
    let mut o = [0.0; 4];
    for (k, ok) in o.iter_mut().enumerate() {
        let a = px(x0, y0, k) + (px(x1, y0, k) - px(x0, y0, k)) * tx;
        let b = px(x0, y1, k) + (px(x1, y1, k) - px(x0, y1, k)) * tx;
        *ok = a + (b - a) * ty;
    }
    o
}

/// Where a screen sits, seen from the front (world x and y of its left, right, top, bottom).
fn front_extent(s: &Screen) -> [f32; 4] {
    let c = s.offset;
    let ax = crate::view3d::rotate([1.0, 0.0, 0.0], s.rotation);
    let ay = crate::view3d::rotate([0.0, 1.0, 0.0], s.rotation);
    let (hw, hh) = (s.size[0] * 0.5, s.size[1] * 0.5);
    // the screen's own left/right/top/bottom edges (middle points), as the audience sees them
    let left = c[0] - ax[0] * hw;
    let right = c[0] + ax[0] * hw;
    let top = c[1] + ay[1] * hh;
    let bottom = c[1] - ay[1] * hh;
    [left, right, top, bottom]
}

/// For a layer spread across its screens: the part of the one big picture this screen shows
/// (left, top, right, bottom in 0..1 of the whole), the whole picture's width/height, and
/// whether the media is stretched to fill it all (else it keeps its proportions).
/// None when the layer isn't spread (or covers one screen only).
pub fn spread_rect(layer: &Layer, local: f64, screen: &Screen, all: &[Screen]) -> Option<([f32; 4], f32, bool)> {
    let mode = layer.value("spread", local).i();
    if mode == 0 {
        return None;
    }
    let screens: Vec<&Screen> = all.iter().filter(|s| layer.maps_to(s.id)).collect();
    if screens.len() < 2 {
        return None;
    }
    let mut bb = [f32::MAX, f32::MIN, f32::MIN, f32::MAX]; // left, right, top, bottom
    for s in &screens {
        let e = front_extent(s);
        bb[0] = bb[0].min(e[0].min(e[1]));
        bb[1] = bb[1].max(e[0].max(e[1]));
        bb[2] = bb[2].max(e[2].max(e[3]));
        bb[3] = bb[3].min(e[2].min(e[3]));
    }
    let (bw, bh) = ((bb[1] - bb[0]).max(1e-3), (bb[2] - bb[3]).max(1e-3));
    let e = front_extent(screen);
    Some(([(e[0] - bb[0]) / bw, (bb[2] - e[2]) / bh, (e[1] - bb[0]) / bw, (bb[2] - e[3]) / bh], bw / bh, mode == 1))
}

/// What a Video or Live input layer shows: its file or clip, or "live:<device>".
pub fn layer_media(layer: &Layer, local: f64) -> String {
    if layer.kind.is_live() {
        let d = layer.value("device", local).s().to_string();
        if d.is_empty() {
            String::new()
        } else {
            format!("{}{d}", crate::live::PREFIX)
        }
    } else {
        layer.value("video", local).s().to_string()
    }
}

/// A layer's result faded in over what was there by its opacity (0..1).
#[inline]
fn with_opacity(before: Px, after: Px, opacity: f32) -> Px {
    if opacity >= 1.0 {
        return after;
    }
    [mix(before[0], after[0], opacity), mix(before[1], after[1], opacity), mix(before[2], after[2], opacity), 1.0]
}

/// Composite one source pixel over the destination with one of the 22 blend modes.
pub fn blend(mode: usize, dst: Px, src: Px, b: f32) -> Px {
    let a = clamp01(src[3]);
    let s = [src[0], src[1], src[2]];
    let d = [dst[0], dst[1], dst[2]];
    let mut o = d;
    let sep = |f: &dyn Fn(f32, f32) -> f32, amount: f32| -> [f32; 3] {
        let mut r = [0.0; 3];
        for i in 0..3 {
            r[i] = mix(d[i], f(d[i], s[i]), amount);
        }
        r
    };
    match mode {
        0 => {
            for i in 0..3 {
                o[i] = mix(d[i], s[i] * b, a)
            }
        }
        1 => {
            for i in 0..3 {
                o[i] = mix(d[i], s[i], a * b)
            }
        }
        2 => {
            for i in 0..3 {
                o[i] = d[i] + s[i] * a * b
            }
        }
        3 => {
            for i in 0..3 {
                o[i] = d[i] * s[i] * b
            }
        }
        4 => {
            let m = luma(&src) * a;
            for i in 0..3 {
                o[i] = mix(d[i], d[i] * m, b)
            }
        }
        5 => {
            for i in 0..3 {
                o[i] = d[i] * mix(1.0, s[i], a * b)
            }
        }
        6 => {
            for i in 0..3 {
                o[i] = d[i] * mix(1.0, s[i] * b, a)
            }
        }
        7 => {
            for i in 0..3 {
                o[i] = s[i] * b + d[i] * (1.0 - a * b)
            }
        }
        8 => o = sep(&|d, s| 1.0 - (1.0 - d) * (1.0 - s), a * b),
        9 => o = sep(&|d, s| if d < 0.5 { 2.0 * d * s } else { 1.0 - 2.0 * (1.0 - d) * (1.0 - s) }, a * b),
        10 => o = sep(&|d, s| if s < 0.5 { 2.0 * d * s } else { 1.0 - 2.0 * (1.0 - d) * (1.0 - s) }, a * b),
        11 => o = sep(&|d, s| (1.0 - 2.0 * s) * d * d + 2.0 * s * d, a * b),
        12 => o = sep(&|d, s| if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - d) / s).min(1.0) }, a * b),
        13 => o = sep(&|d, s| d.min(s), a * b),
        14 => o = sep(&|d, s| d.max(s), a * b),
        15 => o = sep(&|d, s| (d - s).abs(), a * b),
        16 => o = sep(&|d, s| d + s - 2.0 * d * s, a * b),
        17 => o = sep(&|d, s| if s >= 1.0 { 1.0 } else { (d / (1.0 - s)).min(1.0) }, a * b),
        18 => o = sep(&|d, s| if d + s >= 1.0 { 1.0 } else { 0.0 }, a * b),
        19 => {
            for i in 0..3 {
                o[i] = mix(d[i], s[i] * b, a * b)
            }
        }
        20 => {
            let m = luma(&src) * a * b;
            for i in 0..3 {
                o[i] = mix(d[i], s[i], m)
            }
        }
        21 => {
            let m = (1.0 - luma(&src)) * a * b;
            for i in 0..3 {
                o[i] = mix(d[i], s[i], m)
            }
        }
        _ => {}
    }
    [clamp01(o[0]), clamp01(o[1]), clamp01(o[2]), 1.0]
}

/// The built-in moving pictures that stand in for video files.
pub fn clip_sample(name: &str, u: f32, v: f32, t: f32, aspect: f32) -> Px {
    let x = (u - 0.5) * aspect;
    let y = v - 0.5;
    let c = match clip_name(name) {
        "Color bars" => {
            let i = ((u + t * 0.08).rem_euclid(1.0) * 8.0).floor();
            let mut c = hsv(i / 8.0 + 0.02, 0.85, 1.0);
            let shade = 0.75 + 0.25 * (v * 3.14159).sin();
            for k in c.iter_mut() {
                *k *= shade;
            }
            c
        }
        "Rings" => {
            let d = (x * x + y * y).sqrt();
            let r = 0.5 + 0.5 * (d * 40.0 - t * 6.0).sin();
            let a = [0.25, 0.05, 0.45];
            let b = [1.0, 0.55, 0.1];
            [mix(a[0], b[0], r), mix(a[1], b[1], r), mix(a[2], b[2], r)]
        }
        "Waves" => {
            let w = (u * 12.0 + t * 2.0).sin() * 0.08 + (u * 5.0 - t * 1.3).sin() * 0.05;
            let dist = (y - w).abs();
            let line = 1.0 - smoothstep(0.0, 0.03, dist);
            let glow = 1.0 - smoothstep(0.0, 0.25, dist);
            [0.02 + 0.3 * line, 0.08 + 0.5 * glow + 0.4 * line, 0.25 + 0.5 * glow + 0.3 * line]
        }
        "Countdown" => {
            let progress = (t / 10.0).clamp(0.0, 1.0);
            let ang = (x.atan2(-y) / std::f32::consts::TAU).rem_euclid(1.0);
            let d = (x * x + y * y).sqrt();
            let inside = d < 0.4;
            let ring = (d - 0.4).abs() < 0.012;
            let tick = ((ang * 10.0).fract() < 0.01) && d > 0.34 && d < 0.4;
            if ring || tick || d < 0.02 {
                [0.95, 0.95, 0.95]
            } else if inside && ang < progress {
                [0.05, 0.45, 0.5]
            } else if inside {
                [0.06, 0.08, 0.1]
            } else {
                [0.02, 0.02, 0.03]
            }
        }
        _ => {
            // Plasma
            let px = x * 4.0;
            let py = y * 4.0;
            let s = (px + t).sin()
                + (py * 1.3 - t * 1.2).sin()
                + ((px + py) * 0.7 + t * 0.8).sin()
                + ((px * px + py * py).sqrt() * 1.5 - t).sin();
            hsv(s / 8.0 + t * 0.05, 0.8, 0.9)
        }
    };
    [c[0], c[1], c[2], 1.0]
}

/// Play position in seconds inside media of length `dur`, following the end-point rule
/// (Loop, Ping-pong, Pause).
fn media_time(raw: f64, at_end: usize, dur: f64) -> f64 {
    let n = dur.max(1e-3);
    let last = (n - 1e-4).max(0.0);
    let t = match at_end {
        0 => raw.rem_euclid(n),
        1 => {
            let p = raw.rem_euclid(2.0 * n);
            if p < n {
                p
            } else {
                2.0 * n - p
            }
        }
        _ => raw,
    };
    t.clamp(0.0, last)
}

/// What a video layer samples from this frame.
pub enum Src {
    Clip(String, f32),
    Img(Arc<Img>),
    Frame(Arc<crate::video::VFrame>),
    Loading(f32),
    Missing,
    Empty,
}

fn sample_src(src: &Src, u: f32, v: f32, aspect: f32) -> Px {
    match src {
        Src::Clip(name, t) => clip_sample(name, u, v, *t, aspect),
        Src::Img(img) => {
            let x = ((u * img.w as f32) as usize).min(img.w - 1);
            let y = ((v * img.h as f32) as usize).min(img.h - 1);
            img.px[y * img.w + x]
        }
        Src::Frame(f) => {
            let x = (u * f.w as f32) as usize;
            let y = (v * f.h as f32) as usize;
            let c = f.rgb_at(x, y);
            [c[0], c[1], c[2], 1.0]
        }
        Src::Loading(p) => {
            // Dark frame with a progress bar across the middle.
            if (0.46..0.54).contains(&v) && (0.1..0.9).contains(&u) {
                if (u - 0.1) / 0.8 <= *p {
                    [0.95, 0.6, 0.2, 1.0]
                } else {
                    [0.25, 0.25, 0.28, 1.0]
                }
            } else {
                [0.06, 0.06, 0.08, 1.0]
            }
        }
        Src::Missing => {
            // Missing file: a checkerboard so it is obvious.
            let c = if (((u * 16.0) as i32 + (v * 9.0) as i32) & 1) == 0 { 0.4 } else { 0.15 };
            [c, 0.0, c, 1.0]
        }
        Src::Empty => [0.0; 4],
    }
}

impl Engine {
    pub fn image(&mut self, path: &str) -> Option<Arc<Img>> {
        if let Some(i) = self.images.get(path) {
            return i.clone();
        }
        let loaded = image::open(path).ok().map(|img| {
            let img = img.thumbnail(3840, 3840).to_rgba8();
            let (w, h) = img.dimensions();
            let px = img
                .pixels()
                .map(|p| [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0, p[3] as f32 / 255.0])
                .collect();
            Arc::new(Img { w: w as usize, h: h as usize, px })
        });
        self.images.insert(path.to_string(), loaded.clone());
        loaded
    }

    /// Advance each video layer's playhead once per frame.
    pub fn update(&mut self, track: &Track, fc: &FrameCtx) {
        let spb = track.sec_per_beat();
        for layer in &track.layers {
            if layer.kind != ModuleKind::Video {
                continue;
            }
            let active = layer.active_at(fc.beat) && layer.enabled;
            // a video layer about to start (within 1.5 s): open its file and have its first
            // frames ready, so it starts at once instead of on a dark frame
            if !active && layer.enabled && fc.beat < layer.start && (layer.start - fc.beat) * spb < 1.5 {
                let media = layer.value("video", 0.0).s().to_string();
                if is_video(&media) {
                    let v = self.video(&media, layer.id);
                    let _ = v.request(0);
                }
            }
            let local = fc.beat - layer.start;
            let local_sec = local * spb;
            let speed = layer.value("speed", local).f() as f64;
            let mode = layer.value("mode", local).i();
            let media = layer.value("video", local).s().to_string();
            let st = self.vstate.entry(layer.id).or_default();
            if media != st.media {
                if !st.media.is_empty() && st.was_active {
                    st.prev_media = Some(st.media.clone());
                    st.prev_frame = st.frame;
                    st.trans_start = fc.wall;
                }
                st.media = media;
            }
            match mode {
                0 => st.frame = local_sec * CLIP_FPS * speed,
                1 => st.frame += fc.dt * CLIP_FPS * speed,
                _ => {
                    if !st.was_active || fc.jumped {
                        st.frame = local_sec * CLIP_FPS * speed;
                    } else if fc.playing {
                        st.frame += fc.dt * CLIP_FPS * speed;
                    }
                }
            }
            st.was_active = active;
        }
    }

    /// The stream of a video file for one layer (`stream`), started the first time it is asked for.
    pub fn video(&mut self, path: &str, stream: u64) -> Arc<VideoClip> {
        let key = format!("{stream}|{path}");
        if let Some(v) = self.videos.get(&key) {
            return v.clone();
        }
        let v = crate::video::open(path);
        self.videos.insert(key, v.clone());
        v
    }

    /// Stop the video streams nobody has shown for a few seconds (their decoders end).
    pub fn drop_idle_videos(&mut self) {
        let now = std::time::Instant::now();
        self.videos.retain(|_, v| now.duration_since(*v.touched.lock().unwrap()).as_secs_f32() < 4.0);
        self.lives.retain(|_, v| now.duration_since(*v.touched.lock().unwrap()).as_secs_f32() < 4.0);
    }

    /// Turn a media name and a play position (seconds) into something to sample from.
    /// `stream` tells layers apart, so each one showing a video has its own playhead.
    pub(crate) fn resolve(&mut self, media: &str, raw_sec: f64, at_end: usize, stream: u64) -> Src {
        if let Some(name) = media.strip_prefix("clip:") {
            let dur = CLIP_FRAMES / CLIP_FPS;
            let t = media_time(raw_sec, at_end, dur);
            return Src::Clip(clip_name(name).to_string(),((t * CLIP_FPS).floor() / CLIP_FPS) as f32);
        }
        if media.is_empty() {
            return Src::Empty;
        }
        if let Some(dev) = media.strip_prefix(crate::live::PREFIX) {
            let c = self.lives.entry(dev.to_string()).or_insert_with(|| crate::live::open(dev)).clone();
            if let Some(e) = c.error.lock().unwrap().clone() {
                // kept (untouched) until dropped as idle: it is tried again after a few seconds
                self.last_error = Some(e);
                return Src::Missing;
            }
            return match c.frame() {
                Some(f) => Src::Frame(f),
                None => Src::Loading(0.0),
            };
        }
        if is_video(media) {
            let v = self.video(media, stream);
            if let Some(e) = v.error.lock().unwrap().clone() {
                self.last_error = Some(e);
                return Src::Missing;
            }
            let dur = v.duration();
            let t = media_time(raw_sec, at_end, dur);
            // a quarter frame of margin: the playhead lands well inside a frame, so tiny timing
            // differences never make a frame repeat or get skipped
            let last = ((dur * v.fps()).ceil() as usize).saturating_sub(1);
            let idx = ((t * v.fps() + 0.25).floor().max(0.0) as usize).min(last);
            // until the first frame has arrived, a dark frame with a bar
            return match v.request(idx) {
                Some(f) => Src::Frame(f),
                None => Src::Loading(0.0),
            };
        }
        match self.image(media) {
            Some(img) => Src::Img(img),
            None => Src::Missing,
        }
    }

    pub(crate) fn media_aspect(&mut self, media: &str, canvas_aspect: f32) -> f32 {
        if media.starts_with("clip:") || media.is_empty() {
            return canvas_aspect;
        }
        if let Some(dev) = media.strip_prefix(crate::live::PREFIX) {
            return self.lives.get(dev).and_then(|c| c.frame()).map(|f| f.w as f32 / f.h.max(1) as f32).unwrap_or(canvas_aspect);
        }
        if is_video(media) {
            return match crate::video::probe(media) {
                Ok(p) if p.w > 0 && p.h > 0 => p.w as f32 / p.h as f32,
                _ => canvas_aspect,
            };
        }
        match self.image(media) {
            Some(img) => img.w as f32 / img.h.max(1) as f32,
            None => canvas_aspect,
        }
    }

    #[allow(dead_code)]
    pub fn render(&mut self, track: &Track, screen: &Screen, w: usize, h: usize, fc: &FrameCtx) -> Vec<Px> {
        self.render_multi(&[(track, fc)], screen, w, h, fc.master)
    }

    /// Several tracks playing at once, each at its own position, composited in order
    /// (later tracks on top).
    pub fn render_multi(&mut self, tracks: &[(&Track, &FrameCtx)], screen: &Screen, w: usize, h: usize, master: f32) -> Vec<Px> {
        let mut buf = vec![[0.0, 0.0, 0.0, 1.0]; w * h];
        for (track, fc) in tracks {
            let iso = track.any_isolated();
            let spb = track.sec_per_beat();
            let op = track.opacity.clamp(0.0, 1.0);
            if op <= 0.0 {
                continue;
            }
            // a see-through track: draw it, then fade it in over what was below
            let below = (op < 0.999).then(|| buf.clone());
            for layer in track.layers.iter().rev() {
                if !layer.enabled || !layer.render || (iso && !layer.isolated) || layer.kind == ModuleKind::Audio {
                    continue;
                }
                if !layer.active_at(fc.beat) || !layer.maps_to(screen.id) {
                    continue;
                }
                self.render_layer(layer, screen, &mut buf, w, h, fc, spb);
            }
            if let Some(below) = below {
                for (p, b) in buf.iter_mut().zip(below.iter()) {
                    *p = with_opacity(*b, *p, op);
                }
            }
        }
        let fc_master = master;
        // general brightness and this screen's master fade, so every view and output shows it
        let m = fc_master * screen.master_fade.clamp(0.0, 1.0);
        if m < 0.999 {
            for p in buf.iter_mut() {
                p[0] *= m;
                p[1] *= m;
                p[2] *= m;
            }
        }
        buf
    }

    #[allow(clippy::too_many_arguments)]
    fn render_layer(&mut self, layer: &Layer, screen: &Screen, buf: &mut [Px], w: usize, h: usize, fc: &FrameCtx, spb: f64) {
        let lb = fc.beat - layer.start;
        let ls = (lb * spb) as f32;
        let val = |k: &str| layer.value(k, lb);
        let mode = val("blendMode").i();
        let bright = clamp01(val("brightness").f());
        let opacity = clamp01(val("opacity").f());
        let tint = val("tint").c();
        let aspect = w as f32 / h as f32;
        let fw = w as f32;
        let fh = h as f32;
        // effects mix their result in by brightness: opacity scales that mix too
        let bright_fx = bright * opacity;

        match layer.kind {
            ModuleKind::Noise => {
                let bright = bright_fx;
                let rel = val("mode").i() == 0;
                let colour = val("colour").i() == 1;
                let strength = val("strength").f();
                let frame = (fc.wall * 30.0) as u32;
                par_rows(buf, w, |y, row| {
                    for x in 0..w {
                        let d = row[x];
                        let mut o = d;
                        for c in 0..3 {
                            let n = hash(x as u32, y as u32, frame.wrapping_mul(3).wrapping_add(if colour { c as u32 } else { 0 })) - 0.5;
                            o[c] = if rel { d[c] * (1.0 + n * strength * 2.0) } else { d[c] + n * strength };
                        }
                        for c in 0..3 {
                            row[x][c] = clamp01(mix(d[c], o[c], bright));
                        }
                    }
                });
                return;
            }
            ModuleKind::Kaleidoscope => {
                let bright = bright_fx;
                let src = buf.to_vec();
                let reps = val("repeats").f().round().max(1.0);
                let zoom = val("zoom").f().max(0.01);
                let rot = (val("rotation_offset").f() + val("rotation_speed").f() * ls).to_radians();
                let srot = (val("source_rotation_offset").f() + val("source_rotation_speed").f() * ls).to_radians();
                let seg = std::f32::consts::TAU / reps;
                let src = &src;
                par_rows(buf, w, |y, row| {
                    for x in 0..w {
                        let px = ((x as f32 + 0.5) / fw - 0.5) * aspect;
                        let py = (y as f32 + 0.5) / fh - 0.5;
                        let r = (px * px + py * py).sqrt() / zoom;
                        let mut a = (py.atan2(px) - rot).rem_euclid(seg);
                        if a > seg * 0.5 {
                            a = seg - a;
                        }
                        a += srot;
                        let qx = r * a.cos() / aspect + 0.5;
                        let qy = r * a.sin() + 0.5;
                        let sx = ((qx.rem_euclid(1.0)) * fw) as usize;
                        let sy = ((qy.rem_euclid(1.0)) * fh) as usize;
                        let s = src[sy.min(h - 1) * w + sx.min(w - 1)];
                        let i = y * w + x;
                        for c in 0..3 {
                            row[x][c] = mix(src[i][c], s[c], bright);
                        }
                    }
                });
                return;
            }
            _ => {}
        }

        // Generators and video: compute the source pixel, tint it and blend it.
        match layer.kind {
            ModuleKind::Video | ModuleKind::LiveInput | ModuleKind::NdiInput => {
                let at_end = val("at_end_point").i();
                let size = val("size").f();
                let scale = val("scale").v2();
                let pos = val("pos").v2();
                let rotr = val("rotation").f().to_radians();
                let (l, r, t, b) = (val("left").f(), val("right").f(), val("top").f(), val("bottom").f());
                let soft = val("cropSoftness").f();
                let trans = val("transition_time").f().max(0.0) as f64;
                let (media, frame, prev, pframe, tmix) = {
                    let st = self.vstate.get(&layer.id);
                    let media = layer_media(layer, lb);
                    match st {
                        Some(st) => {
                            let mut tm = 1.0f32;
                            let mut prev = None;
                            if let Some(p) = &st.prev_media {
                                if trans > 0.0 && fc.wall - st.trans_start < trans {
                                    tm = ((fc.wall - st.trans_start) / trans) as f32;
                                    prev = Some(p.clone());
                                }
                            }
                            (media, st.frame, prev, st.prev_frame, tm)
                        }
                        None => (media, lb * spb * CLIP_FPS, None, 0.0, 1.0),
                    }
                };
                let src_now = self.resolve(&media, frame / CLIP_FPS, at_end, layer.id);
                let src_prev = prev.as_ref().map(|p| self.resolve(p, pframe / CLIP_FPS, at_end, layer.id));
                // spread across the screens: this screen is a part of one bigger picture
                let (span, aspect, fill) = match spread_rect(layer, lb, screen, &self.stage_screens) {
                    Some((r, a, f)) => (r, a, f),
                    None => ([0.0, 0.0, 1.0, 1.0], aspect, false),
                };
                let ma = self.media_aspect(&media, aspect);
                let (cw, ch) = if fill {
                    (aspect, 1.0)
                } else if ma > aspect {
                    (aspect, aspect / ma)
                } else {
                    (ma, 1.0)
                };
                let (cr, sr) = (rotr.cos(), rotr.sin());
                let sx = (size * scale[0]).max(1e-4);
                let sy = (size * scale[1]).max(1e-4);
                let (src_now, src_prev) = (&src_now, &src_prev);
                par_rows(buf, w, |y, row| {
                    for x in 0..w {
                        let su = span[0] + (x as f32 + 0.5) / fw * (span[2] - span[0]);
                        let sv = span[1] + (y as f32 + 0.5) / fh * (span[3] - span[1]);
                        let px = (su - 0.5) * aspect - pos[0] * aspect;
                        let py = sv - 0.5 + pos[1];
                        let qx = (px * cr + py * sr) / sx;
                        let qy = (-px * sr + py * cr) / sy;
                        let u = qx / cw + 0.5;
                        let v = qy / ch + 0.5;
                        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                            continue;
                        }
                        let edge = (u - l).min(1.0 - r - u).min(v - t).min(1.0 - b - v);
                        if edge < 0.0 {
                            continue;
                        }
                        let mut s = sample_src(src_now, u, v, ma);
                        if let Some(p) = src_prev {
                            let ps = sample_src(p, u, v, ma);
                            for c in 0..4 {
                                s[c] = mix(ps[c], s[c], tmix);
                            }
                        }
                        if soft > 0.0 {
                            s[3] *= smoothstep(0.0, soft * 0.5, edge);
                        }
                        let s = [s[0] * tint[0], s[1] * tint[1], s[2] * tint[2], s[3] * tint[3]];
                        row[x] = with_opacity(row[x], blend(mode, row[x], s, bright), opacity);
                    }
                });
            }
            _ => {
                let gen = Gen::new(layer, lb, ls, screen, w, h);
                let is_grad = layer.kind == ModuleKind::Gradient;
                let gen = &gen;
                par_rows(buf, w, |y, row| {
                    for x in 0..w {
                        let mut s = gen.sample(x, y);
                        if !is_grad {
                            s = [s[0] * tint[0], s[1] * tint[1], s[2] * tint[2], s[3] * tint[3]];
                        }
                        row[x] = with_opacity(row[x], blend(mode, row[x], s, bright), opacity);
                    }
                });
            }
        }
    }
}

/// Run `f(y, row)` for every row of the picture, split across the CPU cores for big pictures.
fn par_rows<F: Fn(usize, &mut [Px]) + Sync>(buf: &mut [Px], w: usize, f: F) {
    use rayon::prelude::*;
    let h = buf.len() / w.max(1);
    if w * h < 20_000 {
        for (y, row) in buf.chunks_mut(w).enumerate() {
            f(y, row);
        }
        return;
    }
    // bands of a few rows on the shared pool of threads (no threads created per frame)
    let band = 8usize;
    buf.par_chunks_mut(band * w).enumerate().for_each(|(bi, chunk)| {
        for (k, row) in chunk.chunks_mut(w).enumerate() {
            f(bi * band + k, row);
        }
    });
}

/// Per-layer constants for the generator modules, read once per frame.
pub(crate) struct Gen {
    kind: ModuleKind,
    w: f32,
    h: f32,
    aspect: f32,
    pub(crate) p: [f32; 16],
    pub(crate) c1: [f32; 4],
    pub(crate) c2: [f32; 4],
    pub(crate) level: f32,
    res: [f32; 2],
}

impl Gen {
    pub(crate) fn new(layer: &Layer, lb: f64, ls: f32, screen: &Screen, w: usize, h: usize) -> Self {
        let v = |k: &str| layer.value(k, lb);
        let mut p = [0.0f32; 16];
        let mut c1 = v("tint").c();
        let mut c2 = [0.0; 4];
        let mut level = 1.0;
        match layer.kind {
            ModuleKind::Gradient => {
                p[0] = v("type").i() as f32;
                let pos = v("position").v2();
                p[1] = pos[0];
                p[2] = pos[1];
                p[3] = v("length").f().max(0.001);
                p[4] = v("angle").f().to_radians();
                p[5] = v("Inner_radius").f();
                let sc = v("scale").v2();
                p[6] = sc[0].max(1e-3);
                p[7] = sc[1].max(1e-3);
                p[8] = v("gamma").f().max(0.01);
                p[9] = v("interpolation").i() as f32;
                // angle worked out once per frame, not per pixel
                let (s, c) = p[4].sin_cos();
                p[10] = s;
                p[11] = c;
                let b1 = v("1st_brightness").f();
                let b2 = v("2nd_brightness").f();
                c2 = v("2nd_colour").c();
                for i in 0..3 {
                    c1[i] *= b1;
                    c2[i] *= b2;
                }
            }
            ModuleKind::Strobe => {
                let locked = v("locked").i() == 1;
                let cycle = v("cycle").f().max(0.01) as f64;
                let rate = v("rate").f() as f64;
                let pos = if locked { lb / cycle } else { ls as f64 * rate };
                let mut phase = pos.rem_euclid(1.0) as f32;
                let idx = pos.floor() as i64;
                let prop = v("proportion").f().clamp(0.0, 1.0);
                let attack = v("attack").f();
                let decay = v("decay").f();
                let env = if v("randomise").i() == 1 && hash(idx as u32, layer.id as u32, 7) < 0.5 {
                    phase = 1.0;
                    0.0
                } else if phase < prop {
                    if attack > 0.0 {
                        (phase / (attack * prop).max(1e-4)).min(1.0)
                    } else {
                        1.0
                    }
                } else if decay > 0.0 {
                    (1.0 - (phase - prop) / (decay * (1.0 - prop)).max(1e-4)).max(0.0)
                } else {
                    0.0
                };
                let _ = phase;
                let minb = v("min_brightness").f();
                level = minb + (1.0 - minb) * env;
            }
            ModuleKind::Chevron => {
                p[0] = v("firstBrightness").f();
                p[1] = v("speed").f() * ls;
                p[2] = v("angle").f().to_radians();
                p[3] = v("spacing").f().max(0.005);
                p[4] = v("width").f();
                p[5] = v("rotation").f().to_radians();
                // angles worked out once per frame, not per pixel
                let (rs, rc) = p[5].sin_cos();
                let (s, c) = p[2].sin_cos();
                p[6] = rs;
                p[7] = rc;
                p[8] = s;
                p[9] = c;
            }
            ModuleKind::TestPattern => {
                p[0] = v("circles").i() as f32;
                p[1] = v("circleRadius").f();
                p[3] = v("gridMode").i() as f32;
                p[4] = v("gridSpacing").f().max(1.0);
                p[5] = v("subGridSpacing").f().max(0.0);
                p[6] = v("logo").i() as f32;
            }
            _ => {}
        }
        Gen {
            kind: layer.kind,
            w: w as f32,
            h: h as f32,
            aspect: w as f32 / h as f32,
            p,
            c1,
            c2,
            level,
            res: [screen.resolution[0] as f32, screen.resolution[1] as f32],
        }
    }

    fn sample(&self, x: usize, y: usize) -> Px {
        let u = (x as f32 + 0.5) / self.w;
        let v = (y as f32 + 0.5) / self.h;
        let px = (u - 0.5) * self.aspect;
        let py = v - 0.5;
        let p = &self.p;
        match self.kind {
            ModuleKind::Colour => [1.0, 1.0, 1.0, 1.0],
            ModuleKind::Strobe => [self.level, self.level, self.level, 1.0],
            ModuleKind::Gradient => {
                let qx = (px - p[1] * self.aspect) / p[6];
                let qy = (py + p[2]) / p[7];
                let mut g = if p[0] < 0.5 {
                    let (s, c) = (p[10], p[11]);
                    (qx * c + qy * s) / p[3] + 0.5
                } else {
                    let r = (qx * qx + qy * qy).sqrt();
                    (r - p[5]) / (p[3] * 0.5 - p[5]).max(1e-3)
                };
                g = clamp01(g);
                if (p[8] - 1.0).abs() > 1e-4 {
                    g = g.powf(p[8]);
                }
                if p[9] > 0.5 {
                    g = g * g * (3.0 - 2.0 * g);
                }
                let mut o = [0.0; 4];
                for i in 0..4 {
                    o[i] = mix(self.c1[i], self.c2[i], g);
                }
                o
            }
            ModuleKind::Chevron => {
                let (rs, rc) = (p[6], p[7]);
                let rx = px * rc - py * rs;
                let ry = px * rs + py * rc;
                let (s, c) = (p[8], p[9]);
                let along = rx * c + ry * s;
                let across = -rx * s + ry * c;
                let d = along + across.abs();
                let ph = (d / p[3] - p[1]).rem_euclid(1.0);
                let on = if ph < p[4] { p[0] } else { 0.0 };
                [on, on, on, 1.0]
            }
            ModuleKind::TestPattern => {
                // Our own test card: soft colour field, grid, diagonals and a circle.
                let base = hsv(u * 0.8 + 0.55, 0.35, 0.22 + 0.1 * (1.0 - v));
                let mut c = [base[0], base[1], base[2]];
                let rx = u * self.res[0];
                let ry = v * self.res[1];
                let canvas_px = self.res[0] / self.w; // real pixels per canvas pixel
                let line = |spacing: f32, pos: f32| -> bool {
                    spacing > 0.0 && {
                        let m = pos.rem_euclid(spacing);
                        m < canvas_px * 0.9 || spacing - m < canvas_px * 0.1
                    }
                };
                if p[3] > 0.5 {
                    if line(p[5], rx) || line(p[5], ry) {
                        c = [0.35, 0.35, 0.38];
                    }
                    if line(p[4], rx) || line(p[4], ry) {
                        c = [0.85, 0.85, 0.85];
                    }
                }
                let thick = 1.2 / self.h;
                if ((v - u).abs() < thick * self.aspect) || ((v - (1.0 - u)).abs() < thick * self.aspect) {
                    c = [0.9, 0.9, 0.2];
                }
                if p[0] > 0.5 {
                    let d = (px * px + py * py).sqrt();
                    if (d - p[1] * 0.5 * 2.0 * 0.5).abs() < thick * 1.5 {
                        c = [1.0, 1.0, 1.0];
                    }
                }
                if p[6] > 0.5 {
                    // the VideoPizza logo in the middle, a third of the height
                    let lx = px / LOGO_SIZE + 0.5;
                    let ly = py / LOGO_SIZE + 0.5;
                    if (0.0..1.0).contains(&lx) && (0.0..1.0).contains(&ly) {
                        let lg = logo_at(lx, ly);
                        for k in 0..3 {
                            c[k] = mix(c[k], lg[k], lg[3]);
                        }
                    }
                }
                if u < 0.004 || u > 0.996 || v < 0.006 || v > 0.994 {
                    c = [1.0, 0.2, 0.2];
                }
                [c[0], c[1], c[2], 1.0]
            }
            _ => [0.0; 4],
        }
    }
}

/// Canvas size for a screen: its aspect ratio at a size the compositor can redraw every frame.
/// What a projector throws: for each pixel of its picture, the ray from the lens goes to the
/// nearest projection surface it meets and takes that surface's content there (no shadows).
/// Returns the picture and how many of its pixels hit a surface.
pub fn render_projector(p: &Projector, surfaces: &[(&Screen, usize, usize, &[Px])], w: usize, h: usize) -> (Vec<Px>, usize) {
    use crate::view3d::{add, dot, mul, sub};
    let mut buf = vec![[0.0, 0.0, 0.0, 1.0]; w * h];
    let frames: Vec<_> = surfaces
        .iter()
        .map(|(s, bw, bh, b)| {
            let (c, ax, ay, n) = s.frame();
            (c, ax, ay, n, s.size, s.content, *bw, *bh, *b)
        })
        .collect();
    let o = p.offset;
    let hits = std::sync::atomic::AtomicUsize::new(0);
    par_rows(&mut buf, w, |y, row| {
        for x in 0..w {
            let d = p.ray((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
            let mut best = f32::MAX;
            let mut col: Option<Px> = None;
            for (c, ax, ay, n, size, content, bw, bh, b) in &frames {
                let denom = dot(d, *n);
                if denom.abs() < 1e-6 {
                    continue;
                }
                let front = denom < 0.0;
                if (*content == 1 && !front) || (*content == 2 && front) {
                    continue;
                }
                let t = dot(sub(*c, o), *n) / denom;
                if t <= 0.0 || t >= best {
                    continue;
                }
                let rel = sub(add(o, mul(d, t)), *c);
                let lu = dot(rel, *ax) / size[0] + 0.5;
                let lv = 0.5 - dot(rel, *ay) / size[1];
                if !(0.0..1.0).contains(&lu) || !(0.0..1.0).contains(&lv) {
                    continue;
                }
                best = t;
                let ix = ((lu * *bw as f32) as usize).min(bw - 1);
                let iy = ((lv * *bh as f32) as usize).min(bh - 1);
                col = Some(b[iy * bw + ix]);
            }
            if let Some(c) = col {
                row[x] = c;
                hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    });
    (buf, hits.into_inner())
}

pub fn canvas_dims(res: [u32; 2], max: f32) -> (usize, usize) {
    let rw = res[0].max(1) as f32;
    let rh = res[1].max(1) as f32;
    let s = (max / rw.max(rh)).min(1.0);
    (((rw * s).round() as usize).max(4), ((rh * s).round() as usize).max(4))
}

/// `max` is the longest side in pixels: small for the previews, bigger when a video output shows it.
pub fn canvas_size(screen: &Screen, max: f32) -> (usize, usize) {
    let rw = screen.resolution[0].max(1) as f32;
    let rh = screen.resolution[1].max(1) as f32;
    let s = (max / rw.max(rh)).min(1.0);
    (((rw * s).round() as usize).max(4), ((rh * s).round() as usize).max(4))
}

/// Roughly how much of a projector's picture lands on projection surfaces (a coarse grid of
/// rays, geometry only): 0 means it lights none of them.
pub fn projector_hits(p: &Projector, surfaces: &[&Screen]) -> usize {
    use crate::view3d::{add, dot, mul, sub};
    let mut hits = 0;
    for j in 0..18 {
        for i in 0..32 {
            let d = p.ray((i as f32 + 0.5) / 32.0, (j as f32 + 0.5) / 18.0);
            for s in surfaces {
                let (c, ax, ay, n) = s.frame();
                let denom = dot(d, n);
                if denom.abs() < 1e-6 {
                    continue;
                }
                let t = dot(sub(c, p.offset), n) / denom;
                if t <= 0.0 {
                    continue;
                }
                let rel = sub(add(p.offset, mul(d, t)), c);
                let lu = dot(rel, ax) / s.size[0] + 0.5;
                let lv = 0.5 - dot(rel, ay) / s.size[1];
                if (0.0..1.0).contains(&lu) && (0.0..1.0).contains(&lv) {
                    hits += 1;
                    break;
                }
            }
        }
    }
    hits
}