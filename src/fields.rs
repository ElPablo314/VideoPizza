//! Field definitions for every module type, values and keyframe sequences.
//! Each layer kind lists its fields here: key, label, group, kind and default.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FieldValue {
    F(f32),
    V2([f32; 2]),
    C([f32; 4]),
    I(usize),
    S(String),
}

impl FieldValue {
    pub fn f(&self) -> f32 {
        match self {
            FieldValue::F(v) => *v,
            FieldValue::I(i) => *i as f32,
            FieldValue::V2(v) => v[0],
            _ => 0.0,
        }
    }
    pub fn v2(&self) -> [f32; 2] {
        match self {
            FieldValue::V2(v) => *v,
            FieldValue::F(f) => [*f, *f],
            _ => [0.0, 0.0],
        }
    }
    pub fn c(&self) -> [f32; 4] {
        match self {
            FieldValue::C(c) => *c,
            _ => [1.0; 4],
        }
    }
    pub fn i(&self) -> usize {
        match self {
            FieldValue::I(i) => *i,
            FieldValue::F(f) => f.max(0.0).round() as usize,
            _ => 0,
        }
    }
    pub fn s(&self) -> &str {
        match self {
            FieldValue::S(s) => s,
            _ => "",
        }
    }

    /// Blend between two values; numbers and colours interpolate, choices and media step.
    pub fn lerp(a: &FieldValue, b: &FieldValue, t: f32) -> FieldValue {
        let l = |x: f32, y: f32| x + (y - x) * t;
        match (a, b) {
            (FieldValue::F(x), FieldValue::F(y)) => FieldValue::F(l(*x, *y)),
            (FieldValue::V2(x), FieldValue::V2(y)) => FieldValue::V2([l(x[0], y[0]), l(x[1], y[1])]),
            (FieldValue::C(x), FieldValue::C(y)) => {
                FieldValue::C([l(x[0], y[0]), l(x[1], y[1]), l(x[2], y[2]), l(x[3], y[3])])
            }
            _ => {
                if t >= 1.0 {
                    b.clone()
                } else {
                    a.clone()
                }
            }
        }
    }
}

/// A default value that can live in a static table.
#[derive(Clone, Copy, Debug)]
pub enum D {
    F(f32),
    V2(f32, f32),
    C(f32, f32, f32, f32),
    I(usize),
    S(&'static str),
}

impl D {
    pub fn value(self) -> FieldValue {
        match self {
            D::F(v) => FieldValue::F(v),
            D::V2(a, b) => FieldValue::V2([a, b]),
            D::C(r, g, b, a) => FieldValue::C([r, g, b, a]),
            D::I(i) => FieldValue::I(i),
            D::S(s) => FieldValue::S(s.to_string()),
        }
    }
}

/// The number typed in a value box, which may be a calculation: "1920/2", "3*4+1",
/// "(10+5)*2", decimals with dot or comma. Starting with an operator works on the current
/// value: "*2" doubles it, "/4", "+10" (a leading "-" is just a negative number).
pub fn calc(text: &str, current: f64) -> Option<f64> {
    let s: String = text.trim().chars().filter(|c| !c.is_whitespace()).map(|c| match c {
        ',' => '.',
        'x' | 'X' | '×' => '*',
        '÷' | ':' => '/',
        '−' => '-',
        c => c,
    }).collect();
    if s.is_empty() {
        return None;
    }
    let s = if s.starts_with(['*', '/', '+']) { format!("({current}){s}") } else { s };
    let b = s.as_bytes();
    let mut i = 0usize;
    fn expr(b: &[u8], i: &mut usize) -> Option<f64> {
        let mut v = term(b, i)?;
        while *i < b.len() && (b[*i] == b'+' || b[*i] == b'-') {
            let op = b[*i];
            *i += 1;
            let r = term(b, i)?;
            v = if op == b'+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn term(b: &[u8], i: &mut usize) -> Option<f64> {
        let mut v = factor(b, i)?;
        while *i < b.len() && (b[*i] == b'*' || b[*i] == b'/') {
            let op = b[*i];
            *i += 1;
            let r = factor(b, i)?;
            v = if op == b'*' { v * r } else if r != 0.0 { v / r } else { return None };
        }
        Some(v)
    }
    fn factor(b: &[u8], i: &mut usize) -> Option<f64> {
        match b.get(*i)? {
            b'-' => {
                *i += 1;
                Some(-factor(b, i)?)
            }
            b'+' => {
                *i += 1;
                factor(b, i)
            }
            b'(' => {
                *i += 1;
                let v = expr(b, i)?;
                if b.get(*i) != Some(&b')') {
                    return None;
                }
                *i += 1;
                Some(v)
            }
            _ => {
                let start = *i;
                while *i < b.len() && (b[*i].is_ascii_digit() || b[*i] == b'.' || ((b[*i] == b'e' || b[*i] == b'E') && *i > start)) {
                    *i += 1;
                }
                std::str::from_utf8(&b[start..*i]).ok()?.parse().ok()
            }
        }
    }
    let v = expr(b, &mut i)?;
    (i == b.len() && v.is_finite()).then_some(v)
}

/// A value box that also takes calculations (see `calc`).
pub fn dv<'a, N: eframe::egui::emath::Numeric>(value: &'a mut N) -> eframe::egui::DragValue<'a> {
    let current = value.to_f64();
    eframe::egui::DragValue::new(value).custom_parser(move |s| calc(s, current))
}

/// A slider whose number box also takes calculations.
pub fn slider<'a, N: eframe::egui::emath::Numeric>(value: &'a mut N, range: std::ops::RangeInclusive<N>) -> eframe::egui::Slider<'a> {
    let current = value.to_f64();
    eframe::egui::Slider::new(value, range).custom_parser(move |s| calc(s, current))
}

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Float { min: f32, max: f32, speed: f32 },
    Int { min: i32, max: i32 },
    Choice(&'static [&'static str]),
    Colour,
    Vec2 { speed: f32 },
    Media,
    /// An audio file.
    AudioFile,
    /// A live input device (capture card, camera).
    LiveDevice,
}

#[derive(Clone, Copy, Debug)]
pub struct FieldDef {
    pub key: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub kind: Kind,
    pub default: D,
}

const fn fl(key: &'static str, label: &'static str, group: &'static str, min: f32, max: f32, speed: f32, d: f32) -> FieldDef {
    FieldDef { key, label, group, kind: Kind::Float { min, max, speed }, default: D::F(d) }
}
const fn int(key: &'static str, label: &'static str, group: &'static str, min: i32, max: i32, d: f32) -> FieldDef {
    FieldDef { key, label, group, kind: Kind::Int { min, max }, default: D::F(d) }
}
const fn ch(key: &'static str, label: &'static str, group: &'static str, opts: &'static [&'static str], d: usize) -> FieldDef {
    FieldDef { key, label, group, kind: Kind::Choice(opts), default: D::I(d) }
}
const fn col(key: &'static str, label: &'static str, group: &'static str, r: f32, g: f32, b: f32, a: f32) -> FieldDef {
    FieldDef { key, label, group, kind: Kind::Colour, default: D::C(r, g, b, a) }
}
const fn v2(key: &'static str, label: &'static str, group: &'static str, speed: f32, x: f32, y: f32) -> FieldDef {
    FieldDef { key, label, group, kind: Kind::Vec2 { speed }, default: D::V2(x, y) }
}

pub const BLEND_MODES: &[&str] = &[
    "Over", "Alpha", "Add", "Multiply", "Mask", "Multiply-fade", "Multiply-alpha", "Premult-Alpha", "Screen",
    "Overlay", "Hard Light", "Soft Light", "Colour Burn", "Darken", "Lighten", "Difference", "Exclusion",
    "Colour Dodge", "Hard Mix", "Over-alpha", "Luma-Matte", "Inv-Luma-Matte",
];
pub const NO_YES: &[&str] = &["No", "Yes"];

pub const COMMON: &[FieldDef] = &[
    ch("blendMode", "Blend", "Compositing", BLEND_MODES, 0),
    fl("opacity", "Opacity", "Compositing", 0.0, 1.0, 0.005, 1.0),
    fl("brightness", "Brightness", "Compositing", 0.0, 1.0, 0.005, 1.0),
    col("tint", "Tint", "Compositing", 1.0, 1.0, 1.0, 1.0),
];

pub const VIDEO: &[FieldDef] = &[
    FieldDef { key: "video", label: "Video", group: "Media", kind: Kind::Media, default: D::S("clip:Plasma") },
    fl("speed", "Speed", "Media", -4.0, 4.0, 0.01, 1.0),
    ch("mode", "Mode", "Media", &["Locked", "Free-run", "Normal"], 2),
    ch("at_end_point", "At clip end", "Media", &["Loop", "Ping-pong", "Pause"], 0),
    fl("transition_time", "Transition time (s)", "Media", 0.0, 10.0, 0.01, 0.0),
    ch("spread", "Mapping", "Transform", SPREAD, 0),
    fl("size", "Size", "Transform", 0.0, 10.0, 0.005, 1.0),
    v2("scale", "Scale", "Transform", 0.005, 1.0, 1.0),
    v2("pos", "Position", "Transform", 0.002, 0.0, 0.0),
    fl("rotation", "Rotation", "Transform", -720.0, 720.0, 0.5, 0.0),
    fl("left", "Left", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("right", "Right", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("top", "Top", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("bottom", "Bottom", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("cropSoftness", "Soft edge", "Crop", 0.0, 1.0, 0.002, 0.0),
];

/// How a video or picture goes on its screens: whole on each, or one picture spread across
/// all of them as the audience sees them.
pub const SPREAD: &[&str] = &["Whole on each screen", "Spread across the screens (fill)", "Spread (original proportions)"];

/// Live input layers: a capture card (Blackmagic…) or camera, placed like a video.
pub const LIVE: &[FieldDef] = &[
    FieldDef { key: "device", label: "Input", group: "Live input", kind: Kind::LiveDevice, default: D::S("") },
    ch("spread", "Mapping", "Transform", SPREAD, 0),
    fl("size", "Size", "Transform", 0.0, 10.0, 0.005, 1.0),
    v2("scale", "Scale", "Transform", 0.005, 1.0, 1.0),
    v2("pos", "Position", "Transform", 0.002, 0.0, 0.0),
    fl("rotation", "Rotation", "Transform", -720.0, 720.0, 0.5, 0.0),
    fl("left", "Left", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("right", "Right", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("top", "Top", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("bottom", "Bottom", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("cropSoftness", "Soft edge", "Crop", 0.0, 1.0, 0.002, 0.0),
];

/// NDI input layers: a source on the network ("NDI: COMPUTER (name)"), placed like a video.
pub const NDI_IN: &[FieldDef] = &[
    FieldDef { key: "device", label: "NDI source", group: "NDI input", kind: Kind::LiveDevice, default: D::S("") },
    ch("spread", "Mapping", "Transform", SPREAD, 0),
    fl("size", "Size", "Transform", 0.0, 10.0, 0.005, 1.0),
    v2("scale", "Scale", "Transform", 0.005, 1.0, 1.0),
    v2("pos", "Position", "Transform", 0.002, 0.0, 0.0),
    fl("rotation", "Rotation", "Transform", -720.0, 720.0, 0.5, 0.0),
    fl("left", "Left", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("right", "Right", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("top", "Top", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("bottom", "Bottom", "Crop", 0.0, 1.0, 0.002, 0.0),
    fl("cropSoftness", "Soft edge", "Crop", 0.0, 1.0, 0.002, 0.0),
];

pub const COLOUR: &[FieldDef] = &[];

/// Audio layers: a sound file played in step with the timeline.
pub const AUDIO: &[FieldDef] = &[
    FieldDef { key: "audio", label: "Audio", group: "Audio", kind: Kind::AudioFile, default: D::S("") },
    fl("volume", "Volume", "Audio", 0.0, 2.0, 0.005, 1.0),
    fl("fade_in", "Fade in (s)", "Audio", 0.0, 30.0, 0.05, 0.0),
    fl("fade_out", "Fade out (s)", "Audio", 0.0, 30.0, 0.05, 0.0),
];

pub const GRADIENT: &[FieldDef] = &[
    ch("type", "Type", "Gradient", &["Linear", "Radial"], 0),
    fl("1st_brightness", "1st brightness", "Gradient", 0.0, 1.0, 0.005, 1.0),
    col("2nd_colour", "2nd colour", "Gradient", 0.05, 0.1, 0.55, 1.0),
    fl("2nd_brightness", "2nd brightness", "Gradient", 0.0, 1.0, 0.005, 1.0),
    v2("position", "Position", "Gradient", 0.002, 0.0, 0.0),
    fl("length", "Length", "Gradient", 0.01, 10.0, 0.005, 1.0),
    fl("angle", "Angle", "Gradient", -720.0, 720.0, 0.5, 0.0),
    fl("Inner_radius", "Inner radius", "Gradient", 0.0, 2.0, 0.002, 0.0),
    v2("scale", "Aspect scale", "Gradient", 0.005, 1.0, 1.0),
    fl("gamma", "Gamma", "Gradient", 0.1, 5.0, 0.01, 1.0),
    ch("interpolation", "Interpolation", "Gradient", &["Linear", "SmoothStep"], 0),
];

pub const STROBE: &[FieldDef] = &[
    fl("rate", "Rate (Hz)", "Strobe", 0.0, 30.0, 0.05, 4.0),
    fl("proportion", "Proportion", "Strobe", 0.0, 1.0, 0.005, 0.5),
    fl("attack", "Attack", "Strobe", 0.0, 1.0, 0.005, 0.0),
    fl("decay", "Decay", "Strobe", 0.0, 1.0, 0.005, 0.0),
    fl("cycle", "Cycle (beats)", "Strobe", 0.125, 16.0, 0.01, 1.0),
    ch("randomise", "Random", "Strobe", NO_YES, 0),
    ch("locked", "Locked to the beat", "Strobe", NO_YES, 1),
    fl("min_brightness", "Minimum brightness", "Strobe", 0.0, 1.0, 0.005, 0.0),
];

pub const NOISE: &[FieldDef] = &[
    ch("mode", "Mode", "Noise", &["Relative", "Absolute"], 0),
    ch("colour", "Colour", "Noise", &["Greyscale", "Colour"], 0),
    fl("strength", "Strength", "Noise", 0.0, 1.0, 0.005, 0.3),
];

pub const TEST_PATTERN: &[FieldDef] = &[
    ch("circles", "Circles", "Pattern", NO_YES, 1),
    fl("circleRadius", "Circle radius", "Pattern", 0.0, 1.0, 0.002, 0.45),
    ch("label", "Label", "Pattern", NO_YES, 1),
    ch("logo", "VideoPizza logo in the middle", "Pattern", NO_YES, 1),
    ch("gridMode", "Grid", "Pattern", &["Off", "Lines"], 1),
    int("gridSpacing", "Grid spacing (px)", "Pattern", 8, 2000, 120.0),
    int("subGridSpacing", "Sub-grid spacing (px)", "Pattern", 0, 2000, 30.0),
];

pub const CHEVRON: &[FieldDef] = &[
    fl("firstBrightness", "Brightness", "Chevron", 0.0, 1.0, 0.005, 1.0),
    fl("speed", "Speed", "Chevron", -10.0, 10.0, 0.01, 1.0),
    fl("angle", "Angle", "Chevron", -720.0, 720.0, 0.5, 0.0),
    fl("spacing", "Spacing", "Chevron", 0.01, 2.0, 0.002, 0.2),
    fl("width", "Width", "Chevron", 0.0, 1.0, 0.005, 0.5),
    fl("rotation", "Rotation", "Chevron", -720.0, 720.0, 0.5, 0.0),
];

pub const KALEIDOSCOPE: &[FieldDef] = &[
    int("repeats", "Repeats", "Kaleidoscope", 1, 32, 6.0),
    fl("zoom", "Zoom", "Kaleidoscope", 0.05, 10.0, 0.005, 1.0),
    fl("source_rotation_offset", "Source rotation", "Kaleidoscope", -720.0, 720.0, 0.5, 0.0),
    fl("source_rotation_speed", "Source rotation speed", "Kaleidoscope", -360.0, 360.0, 0.5, 0.0),
    fl("rotation_offset", "Rotation", "Kaleidoscope", -720.0, 720.0, 0.5, 0.0),
    fl("rotation_speed", "Rotation speed (°/s)", "Kaleidoscope", -360.0, 360.0, 0.5, 10.0),
];

pub const INTERP: &[&str] = &["Step", "Linear", "Smooth"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    /// Beats from the start of the layer.
    pub t: f64,
    pub v: FieldValue,
    /// How the value travels to the next key (index into INTERP).
    pub interp: u8,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct KeySeq {
    pub keys: Vec<Key>,
    pub looping: bool,
}

impl KeySeq {
    pub fn eval(&self, t: f64) -> Option<FieldValue> {
        let keys = &self.keys;
        if keys.is_empty() {
            return None;
        }
        let first = &keys[0];
        let last = &keys[keys.len() - 1];
        let mut t = t;
        if self.looping && keys.len() > 1 && last.t > first.t {
            let span = last.t - first.t;
            if t > last.t {
                t = first.t + (t - first.t).rem_euclid(span);
            }
        }
        if t <= first.t {
            return Some(first.v.clone());
        }
        if t >= last.t {
            return Some(last.v.clone());
        }
        for w in keys.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            if t >= a.t && t < b.t {
                let span = (b.t - a.t).max(1e-9);
                let mut x = ((t - a.t) / span) as f32;
                match a.interp {
                    0 => x = 0.0,
                    2 => x = x * x * (3.0 - 2.0 * x),
                    _ => {}
                }
                return Some(FieldValue::lerp(&a.v, &b.v, x));
            }
        }
        Some(last.v.clone())
    }

    pub fn index_at(&self, t: f64) -> Option<usize> {
        self.keys.iter().position(|k| (k.t - t).abs() < 1e-3)
    }

    pub fn set(&mut self, t: f64, v: FieldValue) {
        if let Some(i) = self.index_at(t) {
            self.keys[i].v = v;
            return;
        }
        let interp = self.keys.last().map(|k| k.interp).unwrap_or(1);
        let pos = self.keys.iter().position(|k| k.t > t).unwrap_or(self.keys.len());
        self.keys.insert(pos, Key { t, v, interp });
    }
}


#[cfg(test)]
mod calc_tests {
    use super::calc;
    #[test]
    fn sums_and_products() {
        assert_eq!(calc("1920/2", 0.0), Some(960.0));
        assert_eq!(calc("3*4+1", 0.0), Some(13.0));
        assert_eq!(calc("(10+5)*2", 0.0), Some(30.0));
        assert_eq!(calc("2,5 x 4", 0.0), Some(10.0));
        assert_eq!(calc("-3+1", 0.0), Some(-2.0));
        assert_eq!(calc("10 ÷ 4", 0.0), Some(2.5));
        assert_eq!(calc("*2", 7.0), Some(14.0));
        assert_eq!(calc("+10", 5.0), Some(15.0));
        assert_eq!(calc("/4", 100.0), Some(25.0));
        assert_eq!(calc("1/0", 0.0), None);
        assert_eq!(calc("abc", 0.0), None);
    }
}