//! The show: tracks with layers and cues, and the stage with screens and projectors.

use crate::fields::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const BEATS_PER_BAR: f64 = 4.0;
pub const NEW_LAYER_BEATS: f64 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModuleKind {
    Video,
    Colour,
    Gradient,
    Strobe,
    Noise,
    TestPattern,
    Chevron,
    Kaleidoscope,
    Audio,
    /// A capture card or camera, live.
    LiveInput,
    /// A video source received over the network with NDI.
    NdiInput,
}

impl ModuleKind {
    pub const ALL: [ModuleKind; 11] = [
        ModuleKind::Video,
        ModuleKind::LiveInput,
        ModuleKind::NdiInput,
        ModuleKind::Colour,
        ModuleKind::Gradient,
        ModuleKind::Strobe,
        ModuleKind::Chevron,
        ModuleKind::TestPattern,
        ModuleKind::Noise,
        ModuleKind::Kaleidoscope,
        ModuleKind::Audio,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ModuleKind::Video => "Video",
            ModuleKind::Colour => "Colour",
            ModuleKind::Gradient => "Gradient",
            ModuleKind::Strobe => "Strobe",
            ModuleKind::Noise => "Noise",
            ModuleKind::TestPattern => "Test pattern",
            ModuleKind::Chevron => "Chevron",
            ModuleKind::Kaleidoscope => "Kaleidoscope",
            ModuleKind::Audio => "Audio",
            ModuleKind::LiveInput => "Live input",
            ModuleKind::NdiInput => "NDI input",
        }
    }

    /// The kind with this name (any case), also by the Italian names it had before.
    pub fn from_label(name: &str) -> Option<ModuleKind> {
        let old = match name.to_lowercase().as_str() {
            "colore" => "Colour",
            "color" => "Colour",
            "gradiente" => "Gradient",
            "strobo" => "Strobe",
            "rumore" => "Noise",
            "pattern di test" => "Test pattern",
            "caleidoscopio" => "Kaleidoscope",
            "ingresso live" => "Live input",
            "ingresso ndi" => "NDI input",
            _ => name,
        };
        Self::ALL.iter().copied().find(|m| m.label().eq_ignore_ascii_case(old))
    }

    /// Layers that show a live picture (capture card, camera, NDI): drawn like video.
    pub fn is_live(self) -> bool {
        matches!(self, ModuleKind::LiveInput | ModuleKind::NdiInput)
    }

    pub fn is_effect(self) -> bool {
        matches!(self, ModuleKind::Noise | ModuleKind::Kaleidoscope)
    }

    pub fn colour(self) -> [u8; 3] {
        match self {
            ModuleKind::Video => [88, 150, 214],
            ModuleKind::Colour => [214, 170, 80],
            ModuleKind::Gradient => [150, 120, 210],
            ModuleKind::Strobe => [220, 220, 230],
            ModuleKind::Noise => [130, 160, 140],
            ModuleKind::TestPattern => [200, 110, 110],
            ModuleKind::Chevron => [90, 190, 160],
            ModuleKind::Kaleidoscope => [210, 130, 190],
            ModuleKind::Audio => [96, 200, 120],
            ModuleKind::LiveInput => [230, 90, 90],
            ModuleKind::NdiInput => [70, 170, 235],
        }
    }

    pub fn specific(self) -> &'static [FieldDef] {
        match self {
            ModuleKind::Video => VIDEO,
            ModuleKind::Colour => COLOUR,
            ModuleKind::Gradient => GRADIENT,
            ModuleKind::Strobe => STROBE,
            ModuleKind::Noise => NOISE,
            ModuleKind::TestPattern => TEST_PATTERN,
            ModuleKind::Chevron => CHEVRON,
            ModuleKind::Kaleidoscope => KALEIDOSCOPE,
            ModuleKind::Audio => AUDIO,
            ModuleKind::LiveInput => LIVE,
            ModuleKind::NdiInput => NDI_IN,
        }
    }

    /// Shared picture settings (blend, brightness, tint); audio layers have none.
    fn common(self) -> &'static [FieldDef] {
        if self == ModuleKind::Audio {
            &[]
        } else {
            COMMON
        }
    }

    pub fn fields(self) -> Vec<&'static FieldDef> {
        self.specific().iter().chain(self.common().iter()).collect()
    }

    pub fn def(self, key: &str) -> Option<&'static FieldDef> {
        self.specific().iter().chain(self.common().iter()).find(|d| d.key == key)
    }

    pub fn default_blend(self) -> usize {
        match self {
            ModuleKind::Strobe | ModuleKind::Chevron => 2,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: u64,
    pub name: String,
    pub kind: ModuleKind,
    pub start: f64,
    pub length: f64,
    pub enabled: bool,
    pub render: bool,
    pub isolated: bool,
    pub locked: bool,
    pub anchored: bool,
    pub params: BTreeMap<String, FieldValue>,
    pub keys: BTreeMap<String, KeySeq>,
    /// Screen ids that receive this layer; empty means every screen.
    pub screens: Vec<u32>,
}

impl Layer {
    pub fn new(id: u64, kind: ModuleKind, name: &str, start: f64, length: f64) -> Self {
        let mut params = BTreeMap::new();
        for d in kind.fields() {
            params.insert(d.key.to_string(), d.default.value());
        }
        params.insert("blendMode".into(), FieldValue::I(kind.default_blend()));
        Layer {
            id,
            name: name.to_string(),
            kind,
            start,
            length,
            enabled: true,
            render: true,
            isolated: false,
            locked: false,
            anchored: false,
            params,
            keys: BTreeMap::new(),
            screens: Vec::new(),
        }
    }

    pub fn end(&self) -> f64 {
        self.start + self.length
    }

    pub fn active_at(&self, beat: f64) -> bool {
        beat >= self.start && beat < self.end()
    }

    pub fn static_value(&self, key: &str) -> FieldValue {
        if let Some(v) = self.params.get(key) {
            return v.clone();
        }
        self.kind.def(key).map(|d| d.default.value()).unwrap_or(FieldValue::F(0.0))
    }

    pub fn value(&self, key: &str, local: f64) -> FieldValue {
        if let Some(seq) = self.keys.get(key) {
            if let Some(v) = seq.eval(local) {
                return v;
            }
        }
        self.static_value(key)
    }

    pub fn is_sequenced(&self, key: &str) -> bool {
        self.keys.get(key).map(|s| !s.keys.is_empty()).unwrap_or(false)
    }

    /// Editing a sequenced field sets a key at the current time; otherwise the plain value.
    pub fn set_value(&mut self, key: &str, v: FieldValue, local: f64) {
        if self.is_sequenced(key) {
            self.keys.get_mut(key).unwrap().set(local, v);
        } else {
            self.params.insert(key.to_string(), v);
        }
    }

    pub fn add_key(&mut self, key: &str, local: f64) {
        let v = self.value(key, local);
        self.keys.entry(key.to_string()).or_default().set(local, v);
    }

    pub fn key_times(&self) -> Vec<f64> {
        let mut t: Vec<f64> = self.keys.values().flat_map(|s| s.keys.iter().map(|k| k.t)).collect();
        t.sort_by(|a, b| a.partial_cmp(b).unwrap());
        t.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
        t
    }

    pub fn maps_to(&self, screen: u32) -> bool {
        self.screens.is_empty() || self.screens.contains(&screen)
    }

    pub fn suffix(&self) -> String {
        let mut s = String::new();
        if self.locked {
            s.push_str(" [LOCKED]");
        }
        if self.anchored {
            s.push_str(" [ANCHORED]");
        }
        if !self.enabled {
            s.push_str(" [DISABLED]");
        }
        s
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub beat: f64,
    pub note: String,
    pub section: bool,
    /// For a section: what playback does at its end (index into SECTION_END).
    #[serde(default)]
    pub at_end: u8,
}

/// What happens when playback reaches the end of a section.
pub const SECTION_END: &[&str] = &["Continue", "Stop", "Repeat"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub name: String,
    pub bpm: f64,
    pub length_beats: f64,
    /// Snap step in beats: 0 (off), 1 or 4.
    pub quant: u8,
    /// Index 0 is the top of the timeline and composites last (on top).
    pub layers: Vec<Layer>,
    pub cues: Vec<Cue>,
    /// Follow the incoming SMPTE timecode: the track plays where the timecode says.
    #[serde(default)]
    pub tc_follow: bool,
    /// The timecode at which the track starts (seconds, e.g. 01:00:00:00 = 3600).
    #[serde(default)]
    pub tc_start: f64,
    /// How much the whole track shows over the tracks below it (0..1).
    #[serde(default = "full_opacity")]
    pub opacity: f32,
}

fn full_opacity() -> f32 {
    1.0
}

impl Track {
    pub fn new(name: &str) -> Self {
        Track { name: name.into(), bpm: 120.0, length_beats: 64.0, quant: 1, layers: vec![], cues: vec![], tc_follow: false, tc_start: 0.0, opacity: 1.0 }
    }

    pub fn sec_per_beat(&self) -> f64 {
        60.0 / self.bpm.max(1.0)
    }

    pub fn sort_cues(&mut self) {
        self.cues.sort_by(|a, b| a.beat.partial_cmp(&b.beat).unwrap());
    }

    fn section_starts(&self) -> Vec<f64> {
        let mut s = vec![0.0];
        for c in &self.cues {
            if c.section && c.beat > 0.0 && c.beat < self.length_beats {
                s.push(c.beat);
            }
        }
        s.sort_by(|a, b| a.partial_cmp(b).unwrap());
        s.dedup();
        s
    }

    /// (start, end) of the section containing `beat`.
    pub fn section_at(&self, beat: f64) -> (f64, f64) {
        let s = self.section_starts();
        let mut start = 0.0;
        let mut end = self.length_beats;
        for (i, &b) in s.iter().enumerate() {
            if b <= beat + 1e-9 {
                start = b;
                end = s.get(i + 1).copied().unwrap_or(self.length_beats);
            }
        }
        (start, end)
    }

    pub fn prev_section_start(&self, beat: f64) -> f64 {
        let (start, _) = self.section_at(beat);
        if beat - start > 0.5 {
            return start;
        }
        self.section_starts().into_iter().filter(|&b| b < start - 1e-9).last().unwrap_or(0.0)
    }

    pub fn next_section_start(&self, beat: f64) -> f64 {
        self.section_starts().into_iter().find(|&b| b > beat + 1e-9).unwrap_or(self.length_beats)
    }

    /// End behaviour of the section containing `beat` (0 continue, 1 hold, 2 loop).
    pub fn section_end(&self, beat: f64) -> u8 {
        self.cues.iter().filter(|c| c.section && c.beat <= beat + 1e-9).last().map(|c| c.at_end).unwrap_or(0)
    }

    /// Normal playback from `beat` by `d` beats, following each section's end behaviour:
    /// returns the new position, whether it is still playing, and whether it jumped.
    pub fn advance_play(&self, beat: f64, d: f64) -> (f64, bool, bool) {
        let (s, e) = self.section_at(beat);
        let nb = beat + d;
        if beat < e && nb >= e {
            match self.section_end(beat) {
                1 => return ((e - 0.001).max(s), false, false),
                2 => {
                    let span = (e - s).max(1e-6);
                    return (s + (nb - e).rem_euclid(span), true, true);
                }
                _ => {}
            }
        }
        if nb >= self.length_beats {
            return (self.length_beats, false, false);
        }
        (nb, true, false)
    }

    pub fn section_name(&self, beat: f64) -> String {
        self.cues
            .iter()
            .filter(|c| c.section && c.beat <= beat + 1e-9)
            .last()
            .map(|c| c.note.clone())
            .unwrap_or_default()
    }

    pub fn last_note(&self, beat: f64) -> Option<&Cue> {
        self.cues.iter().filter(|c| c.beat <= beat + 1e-9).last()
    }

    pub fn next_note(&self, beat: f64) -> Option<&Cue> {
        self.cues.iter().find(|c| c.beat > beat + 1e-9)
    }

    pub fn any_isolated(&self) -> bool {
        self.layers.iter().any(|l| l.isolated)
    }

    pub fn find(&self, id: u64) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    pub fn find_mut(&mut self, id: u64) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == id)
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }

    pub fn unique_name(&self, base: &str) -> String {
        if !self.layers.iter().any(|l| l.name == base) {
            return base.to_string();
        }
        let stem = base.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
        let stem = if stem.is_empty() { base } else { stem };
        let mut n = 2;
        loop {
            let name = format!("{stem} {n}");
            if !self.layers.iter().any(|l| l.name == name) {
                return name;
            }
            n += 1;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    pub id: u32,
    pub name: String,
    pub offset: [f32; 3],
    pub rotation: [f32; 3],
    /// Width and height in metres.
    pub size: [f32; 2],
    pub resolution: [u32; 2],
    pub alpha: f32,
    /// 0 both sides, 1 front only, 2 back only.
    pub content: usize,
    pub master_fade: f32,
    /// LED screen (lights itself) or projection surface (shows content only where a projector lights it).
    #[serde(default)]
    pub kind: ScreenKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreenKind {
    #[default]
    Led,
    Projection,
}

impl Screen {
    pub fn is_projection(&self) -> bool {
        self.kind == ScreenKind::Projection
    }
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            ScreenKind::Led => "LED screen",
            ScreenKind::Projection => "Projection surface",
        }
    }
    /// Centre, horizontal axis, vertical axis (both unit length) and facing direction.
    pub fn frame(&self) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        use crate::view3d::rotate;
        (self.offset, rotate([1.0, 0.0, 0.0], self.rotation), rotate([0.0, 1.0, 0.0], self.rotation), rotate([0.0, 0.0, 1.0], self.rotation))
    }
}

/// Sources of virtual-output regions: stage screens use their id, projector outputs use
/// PROJECTOR_SOURCE + projector id.
pub const PROJECTOR_SOURCE: u32 = 100_000;

fn default_projector_res() -> [u32; 2] {
    [1920, 1080]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Projector {
    pub id: u32,
    pub name: String,
    pub offset: [f32; 3],
    /// Pitch (x) and yaw (y) in degrees.
    pub rotation: [f32; 3],
    pub colour: [f32; 3],
    /// 0 Invisible, 1 Beam, 2 Wire, 3 Beam And Wire.
    pub render_mode: usize,
    pub lumens: f32,
    /// Horizontal field of view in degrees.
    pub fov: f32,
    pub throw: f32,
    /// Output resolution of the projector (its picture is what it throws onto the surfaces).
    #[serde(default = "default_projector_res")]
    pub resolution: [u32; 2],
}

impl Projector {
    pub fn source_key(&self) -> u32 {
        PROJECTOR_SOURCE + self.id
    }
    pub fn aspect(&self) -> f32 {
        self.resolution[0].max(1) as f32 / self.resolution[1].max(1) as f32
    }
    /// Direction of the ray through (u, v) of the projector's picture (0..1, top-left origin).
    pub fn ray(&self, u: f32, v: f32) -> [f32; 3] {
        let half = (self.fov.to_radians() * 0.5).tan();
        let d = [(u * 2.0 - 1.0) * half, (1.0 - v * 2.0) * half / self.aspect(), -1.0];
        crate::view3d::norm(crate::view3d::rotate(d, self.rotation))
    }
    /// How strongly this projector lights a point of a surface (0 = not at all), without shadows.
    pub fn light_at(&self, p: [f32; 3], normal: [f32; 3]) -> f32 {
        use crate::view3d::{dot, norm, rotate, sub};
        let to = sub(p, self.offset);
        let dist = dot(to, to).sqrt();
        if dist < 1e-3 || dist > self.throw * 3.0 {
            return 0.0;
        }
        // into the projector's own frame
        let inv = |v: [f32; 3]| {
            let fwd = rotate([0.0, 0.0, -1.0], self.rotation);
            let right = rotate([1.0, 0.0, 0.0], self.rotation);
            let up = rotate([0.0, 1.0, 0.0], self.rotation);
            [dot(v, right), dot(v, up), dot(v, fwd)]
        };
        let l = inv(to);
        if l[2] <= 0.0 {
            return 0.0;
        }
        let half = (self.fov.to_radians() * 0.5).tan();
        let (x, y) = (l[0] / l[2], l[1] / l[2]);
        if x.abs() > half || y.abs() > half / self.aspect() {
            return 0.0;
        }
        let facing = dot(norm(sub(self.offset, p)), normal).abs();
        (self.lumens / 20000.0).clamp(0.05, 1.5) * (0.35 + 0.65 * facing)
    }
}

pub const RENDER_MODES: &[&str] = &["Invisible", "Beam", "Wire", "Beam And Wire"];
pub const CONTENT_SIDES: &[&str] = &["Both sides", "Front only", "Back only"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub floor_size: [f32; 2],
    pub people: u32,
    pub screens: Vec<Screen>,
    pub projectors: Vec<Projector>,
}

/// Which stage screen a physical display (graphics card output) shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputMap {
    /// Windows display name, e.g. `\\.\DISPLAY2`.
    pub device: String,
    /// Older files: the stage screen shown directly (turned into a virtual output on load).
    #[serde(default)]
    pub screen: u32,
    #[serde(default)]
    pub stretch: bool,
    /// Index into OUTPUT_QUALITY.
    #[serde(default = "default_quality")]
    pub quality: usize,
    /// The virtual output this display shows (0 = none).
    #[serde(default)]
    pub feed: u32,
    /// How the virtual output sits on the display: 0 keep proportions, 1 fill, 2 pixel 1:1.
    #[serde(default)]
    pub fit: u8,
}

fn default_quality() -> usize {
    3
}

pub const OUTPUT_QUALITY: &[(&str, f32)] = &[("Low (640 px)", 640.0), ("Medium (1280 px)", 1280.0), ("High (1920 px)", 1920.0), ("Full (native resolution)", 16384.0)];
/// How sharp the previews are (Stage, mapping thumbnails): longest side in pixels, never above the screen's own resolution.
pub const PREVIEW_QUALITY: &[(&str, f32)] = &[("Low (480 px)", 480.0), ("Medium (960 px)", 960.0), ("High (1920 px)", 1920.0), ("Full (native resolution)", 16384.0)];
pub const OUTPUT_FIT: &[&str] = &["Keep proportions", "Fill", "Pixel 1:1"];

/// One piece of a virtual output: a part of a stage screen (input mapping) placed,
/// scaled and turned on the output (output mapping).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    /// Stage screen the picture comes from.
    pub source: u32,
    /// Part of the screen taken: x, y, width, height as fractions 0..1.
    pub input: [f32; 4],
    /// Where it goes on the virtual output: x, y, width, height in pixels.
    pub output: [f32; 4],
    /// Quarter turns clockwise (0..3).
    pub rotation: u8,
    pub flip_h: bool,
    pub flip_v: bool,
    pub opacity: f32,
    /// Keystone, warp grid and point correction applied on the output.
    #[serde(default)]
    pub deform: Deform,
}

/// One point of the point correction: a spot of the region (0..1) pushed by an offset in
/// pixels, fading to nothing at `radius` (fraction of the region's larger side).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointFix {
    pub at: [f32; 2],
    pub offset: [f32; 2],
    pub radius: f32,
}

/// Geometric correction of a region on its virtual output.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Deform {
    /// Keystone: each corner moved by an offset in pixels (top-left, top-right, bottom-right, bottom-left).
    pub keystone: bool,
    pub corners: [[f32; 2]; 4],
    /// Warp: a grid of `cols` × `rows` control points, each moved by an offset in pixels.
    pub warp: bool,
    pub cols: usize,
    pub rows: usize,
    pub grid: Vec<[f32; 2]>,
    /// Point correction: local pushes around single points.
    pub points_on: bool,
    pub points: Vec<PointFix>,
}

impl Deform {
    pub fn any(&self) -> bool {
        self.keystone || (self.warp && self.grid.len() >= 4) || (self.points_on && !self.points.is_empty())
    }
    /// Make the warp grid `cols` × `rows` (at least 2 × 2), clearing it if the size changes.
    pub fn set_grid(&mut self, cols: usize, rows: usize) {
        let (c, r) = (cols.clamp(2, 12), rows.clamp(2, 12));
        if c != self.cols || r != self.rows || self.grid.len() != c * r {
            self.cols = c;
            self.rows = r;
            self.grid = vec![[0.0, 0.0]; c * r];
        }
    }
}

/// A virtual output: a canvas of its own resolution made of regions, sent to a real display.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    pub id: u32,
    pub name: String,
    pub resolution: [u32; 2],
    pub regions: Vec<Region>,
    /// Also send this output on the network as an NDI source.
    #[serde(default)]
    pub ndi: bool,
    #[serde(default = "default_ndi_fps")]
    pub ndi_fps: u32,
    /// Send at half the resolution (less network and processor).
    #[serde(default)]
    pub ndi_half: bool,
}

fn default_ndi_fps() -> u32 {
    30
}

pub const NDI_FPS: &[u32] = &[25, 30, 50, 60];

impl Feed {
    pub fn new(id: u32, name: &str, resolution: [u32; 2], regions: Vec<Region>) -> Self {
        Feed { id, name: name.to_string(), resolution, regions, ndi: false, ndi_fps: 30, ndi_half: false }
    }
    pub fn ndi_name(&self) -> String {
        format!("VideoPizza - {}", self.name)
    }
}

impl Region {
    /// The whole of a source (a screen, or a projector's output) at pixel size 1:1.
    pub fn from_source(source: u32, res: [u32; 2], x: f32, y: f32) -> Self {
        Region {
            source,
            input: [0.0, 0.0, 1.0, 1.0],
            output: [x, y, res[0] as f32, res[1] as f32],
            rotation: 0,
            flip_h: false,
            flip_v: false,
            opacity: 1.0,
            deform: Deform::default(),
        }
    }

    pub fn full(screen: &Screen, x: f32, y: f32) -> Self {
        Region {
            source: screen.id,
            input: [0.0, 0.0, 1.0, 1.0],
            output: [x, y, screen.resolution[0] as f32, screen.resolution[1] as f32],
            rotation: 0,
            flip_h: false,
            flip_v: false,
            opacity: 1.0,
            deform: Deform::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub outputs: Vec<OutputMap>,
    #[serde(default)]
    pub feeds: Vec<Feed>,
    /// Where each screen / projector output sits in the screen preview (pixels).
    #[serde(default)]
    pub preview_layout: BTreeMap<u32, [f32; 2]>,
    pub name: String,
    pub stage: Stage,
    pub tracks: Vec<Track>,
    pub current: usize,
    pub master_brightness: f32,
    /// The project's frame rate (timecode, NDI).
    pub fps: f64,
    pub next_id: u64,
    /// How many pictures a second the screens and every output are drawn: 0 follows the
    /// display's refresh, -1 the project's frame rate, otherwise that many.
    #[serde(default)]
    pub output_fps: f64,
    /// MIDI input port (control and MIDI Timecode), by name.
    #[serde(default)]
    pub midi_port: String,
    /// Where SMPTE timecode comes from, and the sound input for LTC.
    #[serde(default)]
    pub tc_source: crate::midi::TcSource,
    #[serde(default)]
    pub ltc_device: String,
    /// MIDI controls linked to values.
    #[serde(default)]
    pub midi_maps: Vec<MidiMap>,
}

/// What a MIDI control drives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MidiTarget {
    Master,
    PlayStop,
    Stop,
    Home,
    NextSection,
    PrevSection,
    /// A layer's setting (layer id, setting key).
    LayerField(u64, String),
    /// A screen's master fade.
    ScreenFade(u32),
}

/// One MIDI control (a CC or a note on a channel) linked to a value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MidiMap {
    pub note: bool,
    pub channel: u8,
    pub number: u8,
    pub target: MidiTarget,
}

pub const PROJECT_FPS: &[(f64, &str)] = &[(23.976, "23,976"), (24.0, "24"), (25.0, "25"), (29.97, "29,97"), (30.0, "30"), (50.0, "50"), (59.94, "59,94"), (60.0, "60")];
pub const OUTPUT_FPS: &[(f64, &str)] = &[
    (0.0, "Automatic (screen refresh rate)"),
    (-1.0, "Same as the project"),
    (24.0, "24"),
    (25.0, "25"),
    (30.0, "30"),
    (50.0, "50"),
    (60.0, "60"),
    (120.0, "120"),
    (144.0, "144"),
];

impl Project {
    pub fn track(&self) -> &Track {
        &self.tracks[self.current.min(self.tracks.len() - 1)]
    }
    pub fn track_mut(&mut self) -> &mut Track {
        let i = self.current.min(self.tracks.len() - 1);
        &mut self.tracks[i]
    }
    pub fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    pub fn new_screen_id(&self) -> u32 {
        self.stage.screens.iter().map(|s| s.id).max().unwrap_or(0) + 1
    }
    pub fn new_projector_id(&self) -> u32 {
        self.stage.projectors.iter().map(|s| s.id).max().unwrap_or(0) + 1
    }
    pub fn new_feed_id(&self) -> u32 {
        self.feeds.iter().map(|f| f.id).max().unwrap_or(0) + 1
    }

    /// Older files mapped a display straight to a screen: give each such display a virtual output.
    pub fn migrate_outputs(&mut self) {
        for i in 0..self.outputs.len() {
            if self.outputs[i].feed != 0 || self.outputs[i].screen == 0 {
                continue;
            }
            let Some(s) = self.stage.screens.iter().find(|s| s.id == self.outputs[i].screen).cloned() else { continue };
            let id = self.new_feed_id();
            self.feeds.push(Feed::new(id, &format!("Output {}", s.name), s.resolution, vec![Region::full(&s, 0.0, 0.0)]));
            self.outputs[i].feed = id;
            self.outputs[i].fit = if self.outputs[i].stretch { 1 } else { 0 };
            self.outputs[i].screen = 0;
        }
    }

    /// The show the app opens with (and "New show"): one LED screen in the centre,
    /// 50 people and a test pattern layer.
    pub fn blank() -> Self {
        let screen = Screen {
            id: 1,
            name: "Centre LED".into(),
            offset: [0.0, 3.2, 0.0],
            rotation: [0.0, 0.0, 0.0],
            size: [9.6, 5.4],
            resolution: [1920, 1080],
            alpha: 1.0,
            content: 1,
            master_fade: 1.0,
            kind: ScreenKind::Led,
        };
        let mut t = Track::new("Track 1");
        t.cues.push(Cue { beat: 0.0, note: "Start".into(), section: true, at_end: 0 });
        // four layers ready to fill: video, picture, sound, and the test pattern underneath
        let len = t.length_beats;
        let empty = |id: u64, kind: ModuleKind, name: &str, key: &str| {
            let mut l = Layer::new(id, kind, name, 0.0, len);
            l.params.insert(key.into(), FieldValue::S(String::new()));
            l
        };
        let pattern = Layer::new(4, ModuleKind::TestPattern, "Test pattern", 0.0, len);
        t.layers = vec![empty(1, ModuleKind::Video, "Video", "video"), empty(2, ModuleKind::Video, "Picture", "video"), empty(3, ModuleKind::Audio, "Audio", "audio"), pattern];
        let feeds = vec![Feed::new(1, "Centre LED output", [1920, 1080], vec![Region::full(&screen, 0.0, 0.0)])];
        Project {
            outputs: vec![],
            feeds,
            preview_layout: BTreeMap::new(),
            name: "New show".into(),
            stage: Stage { floor_size: [30.0, 30.0], people: 50, screens: vec![screen], projectors: vec![] },
            tracks: vec![t],
            current: 0,
            master_brightness: 1.0,
            fps: 30.0,
            output_fps: 0.0,
            midi_port: String::new(),
            tc_source: Default::default(),
            ltc_device: String::new(),
            midi_maps: vec![],
            next_id: 4,
        }
    }

    /// A small example show so the app opens with something to look at.
    pub fn demo() -> Self {
        let screens = vec![
            Screen {
                id: 1,
                name: "Centre LED".into(),
                offset: [0.0, 3.0, -2.0],
                rotation: [0.0, 0.0, 0.0],
                size: [9.6, 5.4],
                resolution: [1920, 1080],
                alpha: 1.0,
                content: 1,
                master_fade: 1.0,
                kind: ScreenKind::Led,
            },
            Screen {
                id: 2,
                name: "Left LED".into(),
                offset: [-7.6, 3.2, -0.6],
                rotation: [0.0, 32.0, 0.0],
                size: [3.2, 5.6],
                resolution: [576, 1008],
                alpha: 1.0,
                content: 1,
                master_fade: 1.0,
                kind: ScreenKind::Led,
            },
            Screen {
                id: 3,
                name: "Right LED".into(),
                offset: [7.6, 3.2, -0.6],
                rotation: [0.0, -32.0, 0.0],
                size: [3.2, 5.6],
                resolution: [576, 1008],
                alpha: 1.0,
                content: 1,
                master_fade: 1.0,
                kind: ScreenKind::Led,
            },
            Screen {
                id: 4,
                name: "Stage strip".into(),
                offset: [0.0, 0.5, 1.2],
                rotation: [0.0, 0.0, 0.0],
                size: [12.0, 0.6],
                resolution: [2400, 120],
                alpha: 1.0,
                content: 1,
                master_fade: 1.0,
                kind: ScreenKind::Led,
            },
            Screen {
                id: 5,
                name: "Top screen".into(),
                offset: [0.0, 9.2, -3.0],
                rotation: [0.0, 0.0, 0.0],
                size: [18.0, 3.2],
                resolution: [1920, 340],
                alpha: 1.0,
                content: 0,
                master_fade: 1.0,
                kind: ScreenKind::Projection,
            },
        ];
        let projectors = vec![
            Projector {
                id: 1,
                name: "Projector 1".into(),
                offset: [-4.0, 7.5, 14.0],
                rotation: [-14.0, -12.0, 0.0],
                colour: [0.2, 0.8, 1.0],
                render_mode: 3,
                lumens: 20000.0,
                fov: 40.0,
                throw: 15.0,
                resolution: [1920, 1080],
            },
            Projector {
                id: 2,
                name: "Projector 2".into(),
                offset: [4.0, 7.5, 14.0],
                rotation: [-14.0, 12.0, 0.0],
                colour: [1.0, 0.6, 0.2],
                render_mode: 2,
                lumens: 20000.0,
                fov: 40.0,
                throw: 15.0,
                resolution: [1920, 1080],
            },
            Projector {
                id: 3,
                name: "Screen projector".into(),
                offset: [0.0, 9.2, 13.0],
                rotation: [0.0, 0.0, 0.0],
                colour: [0.85, 0.5, 1.0],
                render_mode: 2,
                lumens: 25000.0,
                fov: 62.0,
                throw: 16.0,
                resolution: [1920, 1080],
            },
        ];

        let mut t = Track::new("Main show");
        t.bpm = 120.0;
        t.length_beats = 64.0;
        t.cues = vec![
            Cue { beat: 0.0, note: "Intro".into(), section: true, at_end: 0 },
            Cue { beat: 16.0, note: "Verse".into(), section: true, at_end: 0 },
            Cue { beat: 28.0, note: "lights down".into(), section: false, at_end: 0 },
            Cue { beat: 32.0, note: "Chorus".into(), section: true, at_end: 0 },
            Cue { beat: 48.0, note: "Finale".into(), section: true, at_end: 0 },
        ];

        let mut id = 0u64;
        let mut next = || {
            id += 1;
            id
        };
        let mut layers = Vec::new();

        let mut strobe = Layer::new(next(), ModuleKind::Strobe, "Final strobe", 52.0, 12.0);
        strobe.screens = vec![1];
        strobe.params.insert("brightness".into(), FieldValue::F(0.7));
        layers.push(strobe);

        let mut noise = Layer::new(next(), ModuleKind::Noise, "Grain", 40.0, 16.0);
        noise.params.insert("strength".into(), FieldValue::F(0.25));
        layers.push(noise);

        let mut kal = Layer::new(next(), ModuleKind::Kaleidoscope, "Kaleidoscope", 24.0, 8.0);
        kal.screens = vec![1];
        layers.push(kal);

        let mut chev = Layer::new(next(), ModuleKind::Chevron, "Chevron", 16.0, 32.0);
        chev.params.insert("tint".into(), FieldValue::C([0.2, 1.0, 0.8, 1.0]));
        chev.params.insert("brightness".into(), FieldValue::F(0.6));
        chev.screens = vec![2, 3, 4, 5];
        layers.push(chev);

        let mut bars = Layer::new(next(), ModuleKind::Video, "Bars video", 32.0, 32.0);
        bars.params.insert("video".into(), FieldValue::S("clip:Color bars".into()));
        bars.params.insert("mode".into(), FieldValue::I(0));
        bars.params.insert("blendMode".into(), FieldValue::I(8));
        bars.screens = vec![1, 4];
        bars.keys.insert(
            "rotation".into(),
            KeySeq {
                keys: vec![
                    Key { t: 0.0, v: FieldValue::F(0.0), interp: 2 },
                    Key { t: 8.0, v: FieldValue::F(12.0), interp: 2 },
                    Key { t: 16.0, v: FieldValue::F(-12.0), interp: 2 },
                ],
                looping: false,
            },
        );
        layers.push(bars);

        let mut plasma = Layer::new(next(), ModuleKind::Video, "Plasma video", 0.0, 48.0);
        plasma.params.insert("video".into(), FieldValue::S("clip:Plasma".into()));
        plasma.screens = vec![1];
        plasma.keys.insert(
            "brightness".into(),
            KeySeq {
                keys: vec![
                    Key { t: 0.0, v: FieldValue::F(0.0), interp: 1 },
                    Key { t: 4.0, v: FieldValue::F(1.0), interp: 1 },
                    Key { t: 44.0, v: FieldValue::F(1.0), interp: 1 },
                    Key { t: 48.0, v: FieldValue::F(0.0), interp: 1 },
                ],
                looping: false,
            },
        );
        plasma.params.insert("blendMode".into(), FieldValue::I(1));
        layers.push(plasma);

        let mut grad = Layer::new(next(), ModuleKind::Gradient, "Gradient background", 0.0, 64.0);
        grad.params.insert("tint".into(), FieldValue::C([0.9, 0.2, 0.5, 1.0]));
        grad.params.insert("angle".into(), FieldValue::F(90.0));
        grad.keys.insert(
            "angle".into(),
            KeySeq {
                keys: vec![
                    Key { t: 0.0, v: FieldValue::F(90.0), interp: 1 },
                    Key { t: 64.0, v: FieldValue::F(450.0), interp: 1 },
                ],
                looping: false,
            },
        );
        layers.push(grad);

        let test = Layer::new(next(), ModuleKind::TestPattern, "Test pattern", 0.0, 64.0);
        let mut test = test;
        test.enabled = false;
        layers.push(test);

        t.layers = layers;

        // a second, short track to play over the main one from the track list
        let mut t2 = Track::new("Light effects");
        t2.bpm = 128.0;
        t2.length_beats = 32.0;
        t2.cues = vec![
            Cue { beat: 0.0, note: "Flashes".into(), section: true, at_end: 0 },
            Cue { beat: 16.0, note: "Waves".into(), section: true, at_end: 2 },
        ];
        let mut fx1 = Layer::new(next(), ModuleKind::Strobe, "White flashes", 0.0, 16.0);
        fx1.params.insert("brightness".into(), FieldValue::F(0.5));
        fx1.screens = vec![2, 3];
        let mut fx2 = Layer::new(next(), ModuleKind::Video, "Waves on the screen", 16.0, 16.0);
        fx2.params.insert("video".into(), FieldValue::S("clip:Waves".into()));
        fx2.params.insert("blendMode".into(), FieldValue::I(2));
        fx2.screens = vec![5];
        t2.layers = vec![fx1, fx2];
        let next_id = id;

        // Two example virtual outputs: the centre LED on its own, and the side LEDs and the
        // stage strip packed into one 1920×1200 output (half of the strip turned 90°).
        let feeds = vec![
            Feed::new(1, "Centre LED output", [1920, 1080], vec![Region::full(&screens[0], 0.0, 0.0)]),
            Feed::new(
                2,
                "Side LEDs + strip output",
                [1920, 1200],
                vec![
                    Region::full(&screens[1], 0.0, 0.0),
                    Region::full(&screens[2], 576.0, 0.0),
                    Region { input: [0.0, 0.0, 0.5, 1.0], output: [0.0, 1008.0, 1200.0, 120.0], ..Region::full(&screens[3], 0.0, 0.0) },
                    Region { input: [0.5, 0.0, 0.5, 1.0], output: [1152.0, 0.0, 120.0, 1200.0], rotation: 1, ..Region::full(&screens[3], 0.0, 0.0) },
                ],
            ),
            // what the projector throws on the projection screen, ready for its video output
            Feed::new(3, "Screen projector output", [1920, 1080], vec![Region::from_source(projectors[2].source_key(), [1920, 1080], 0.0, 0.0)]),
        ];
        Project {
            outputs: vec![],
            feeds,
            preview_layout: BTreeMap::new(),
            name: "Test show".into(),
            stage: Stage { floor_size: [30.0, 30.0], people: 60, screens, projectors },
            tracks: vec![t, t2],
            current: 0,
            master_brightness: 1.0,
            fps: 30.0,
            output_fps: 0.0,
            midi_port: String::new(),
            tc_source: Default::default(),
            ltc_device: String::new(),
            midi_maps: vec![],
            next_id,
        }
    }
}

pub fn bar_beat(beat: f64) -> String {
    let b = beat.max(0.0);
    let bar = (b / BEATS_PER_BAR).floor() as i64 + 1;
    let bb = (b % BEATS_PER_BAR).floor() as i64 + 1;
    let frac = ((b.fract()) * 100.0).floor() as i64;
    format!("{bar}.{bb}.{frac:02}")
}

pub fn timecode(sec: f64, fps: f64) -> String {
    let s = sec.max(0.0);
    let total = s.floor() as i64;
    let ff = ((s - total as f64) * fps).floor() as i64;
    format!("{:02}:{:02}:{:02}:{:02}", total / 3600, (total / 60) % 60, total % 60, ff)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(at_end: u8) -> Track {
        let mut t = Track::new("t");
        t.length_beats = 32.0;
        t.cues = vec![
            Cue { beat: 0.0, note: "A".into(), section: true, at_end },
            Cue { beat: 16.0, note: "B".into(), section: true, at_end: 0 },
        ];
        t
    }

    #[test]
    fn section_continue_goes_on() {
        let (b, playing, jumped) = track(0).advance_play(15.8, 0.5);
        assert!((b - 16.3).abs() < 1e-9 && playing && !jumped);
    }

    #[test]
    fn section_hold_stops_at_its_end() {
        let (b, playing, _) = track(1).advance_play(15.8, 0.5);
        assert!(b < 16.0 && b > 15.9 && !playing);
    }

    #[test]
    fn section_loop_wraps_to_its_start() {
        let (b, playing, jumped) = track(2).advance_play(15.8, 0.5);
        assert!((b - 0.3).abs() < 1e-9 && playing && jumped);
    }

    #[test]
    fn track_end_stops() {
        let (b, playing, _) = track(0).advance_play(31.9, 0.5);
        assert!((b - 32.0).abs() < 1e-9 && !playing);
    }

    #[test]
    fn every_layer_kind_has_a_name_and_fields() {
        let mut names = std::collections::HashSet::new();
        for k in ModuleKind::ALL {
            assert!(!k.label().is_empty());
            assert!(names.insert(k.label()), "repeated name: {}", k.label());
            assert!(!k.fields().is_empty(), "{} has no values", k.label());
            let mut keys = std::collections::HashSet::new();
            for f in k.fields() {
                assert!(keys.insert(f.key), "{}: repeated key {}", k.label(), f.key);
            }
        }
    }

    #[test]
    fn italian_names_from_older_shows_still_work() {
        assert_eq!(ModuleKind::from_label("Strobo"), Some(ModuleKind::Strobe));
        assert_eq!(ModuleKind::from_label("ingresso ndi"), Some(ModuleKind::NdiInput));
        assert_eq!(ModuleKind::from_label("Kaleidoscope"), Some(ModuleKind::Kaleidoscope));
        assert_eq!(ModuleKind::from_label("nothing"), None);
        assert_eq!(crate::render::clip_name("Barre colore"), "Color bars");
        assert_eq!(crate::render::clip_name("Plasma"), "Plasma");
        assert!(crate::render::CLIPS.contains(&crate::render::clip_name("Conto alla rovescia")));
    }

    #[test]
    fn only_the_inputs_are_live() {
        for k in ModuleKind::ALL {
            assert_eq!(k.is_live(), matches!(k, ModuleKind::LiveInput | ModuleKind::NdiInput), "{}", k.label());
        }
        // an NDI layer has the same values as a live input layer
        let keys = |k: ModuleKind| k.fields().iter().map(|f| f.key).collect::<Vec<_>>();
        assert_eq!(keys(ModuleKind::NdiInput), keys(ModuleKind::LiveInput));
    }

    #[test]
    fn a_saved_show_opens_the_same() {
        for p in [Project::demo(), Project::blank()] {
            let saved = serde_json::to_string(&p).unwrap();
            let opened: Project = serde_json::from_str(&saved).unwrap();
            assert_eq!(serde_json::to_string(&opened).unwrap(), saved);
            assert!(!opened.tracks.is_empty());
        }
    }

    #[test]
    fn new_ids_are_new() {
        let mut p = Project::demo();
        let mut seen: std::collections::HashSet<u64> = p.tracks.iter().flat_map(|t| t.layers.iter().map(|l| l.id)).collect();
        for _ in 0..50 {
            assert!(seen.insert(p.new_id()));
        }
    }

    #[test]
    fn timecode_text() {
        assert_eq!(super::timecode(3661.5, 25.0), "01:01:01:12");
        assert_eq!(super::bar_beat(0.0), "1.1.00");
        assert_eq!(super::bar_beat(BEATS_PER_BAR * 2.0 + 1.5), "3.2.50");
    }
}
