//! The MCP commands that build and change a show: stage screens and projectors, which layers go
//! on which screens, virtual outputs and their regions, displays, tracks, cues, keyframes, show
//! settings, plus a general reader/writer for any value of the show file. Every change goes
//! through the same undo history as changes made by hand.

use crate::app::{App, StageSel};
use crate::model::*;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};

/// Does `key` (an id, or a name) point at this item?
fn named(key: &Value, id: u64, name: &str) -> bool {
    match key {
        Value::Number(n) => n.as_u64() == Some(id),
        Value::String(s) => name.eq_ignore_ascii_case(s.trim()) || s.trim().parse::<u64>().ok() == Some(id),
        _ => false,
    }
}

fn choice(v: &Value, opts: &[&str]) -> Option<usize> {
    match v {
        Value::Number(n) => n.as_u64().map(|i| i as usize).filter(|i| *i < opts.len()),
        Value::String(s) => {
            let s = s.trim().to_lowercase();
            opts.iter().position(|o| o.to_lowercase() == s).or_else(|| opts.iter().position(|o| o.to_lowercase().starts_with(&s)))
        }
        _ => None,
    }
}

/// Friendly forms accepted for some fields (labels instead of numbers).
fn normalize(a: &Value) -> Value {
    let mut a = a.clone();
    if let Some(m) = a.as_object_mut() {
        if let Some(Value::String(k)) = m.get("kind") {
            let k = k.to_lowercase();
            let v = if k.contains("proie") || k.contains("proj") || k.contains("superf") { "Projection" } else { "Led" };
            m.insert("kind".into(), json!(v));
        }
        if let Some(v) = m.get("content").filter(|v| v.is_string()).cloned() {
            let s = v.as_str().unwrap_or("").to_lowercase();
            let i = choice(&v, CONTENT_SIDES).or(if s.contains("front") || s.contains("davanti") {
                Some(1)
            } else if s.contains("back") || s.contains("dietro") {
                Some(2)
            } else {
                Some(0)
            });
            m.insert("content".into(), json!(i));
        }
        if let Some(v) = m.get("render_mode").filter(|v| v.is_string()).cloned() {
            if let Some(i) = choice(&v, RENDER_MODES) {
                m.insert("render_mode".into(), json!(i));
            }
        }
    }
    a
}

/// Replace some fields of a value with those given; unknown fields and wrong types are refused,
/// and nothing changes then.
fn patch<T: Serialize + DeserializeOwned>(obj: &mut T, a: &Value, skip: &[&str]) -> Result<Vec<String>, String> {
    let mut v = serde_json::to_value(&*obj).map_err(|e| e.to_string())?;
    let m = v.as_object_mut().ok_or("non modificabile")?;
    let mut changed = vec![];
    if let Some(args) = a.as_object() {
        for (k, val) in args {
            if skip.contains(&k.as_str()) {
                continue;
            }
            if k == "id" {
                return Err("l'id non si può cambiare".into());
            }
            if !m.contains_key(k) {
                return Err(format!("campo sconosciuto «{k}». Campi: {}", m.keys().filter(|k| *k != "id").cloned().collect::<Vec<_>>().join(", ")));
            }
            m.insert(k.clone(), val.clone());
            changed.push(k.clone());
        }
    }
    *obj = serde_json::from_value(v).map_err(|e| format!("valore non valido: {e}"))?;
    Ok(changed)
}

fn path_parts(p: &str) -> Vec<String> {
    p.replace('[', ".").replace(']', "").split(['.', '/']).filter(|s| !s.is_empty()).map(|s| s.to_string()).collect()
}

fn step<'a>(v: &'a mut Value, part: &str) -> Result<&'a mut Value, String> {
    match v {
        Value::Object(m) => {
            let keys = m.keys().cloned().collect::<Vec<_>>().join(", ");
            m.get_mut(part).ok_or_else(|| format!("«{part}» non c'è; ci sono: {keys}"))
        }
        Value::Array(list) => {
            let n = list.len();
            let i: usize = part.parse().map_err(|_| format!("«{part}»: serve un numero (0..{})", n.saturating_sub(1)))?;
            list.get_mut(i).ok_or_else(|| format!("indice {i} fuori dall'elenco (ne ha {n})"))
        }
        _ => Err(format!("«{part}»: questo valore non ha parti")),
    }
}

/// Region placement on a virtual output: side by side, left to right.
fn next_x(f: &Feed) -> f32 {
    f.regions.iter().map(|r| r.output[0] + r.output[2]).fold(0.0, f32::max)
}

impl App {
    pub(crate) fn screen_json(&self, s: &Screen) -> Value {
        let mut j = serde_json::to_value(s).unwrap_or(json!({}));
        j["kind_label"] = json!(s.kind_label());
        j["content_label"] = json!(CONTENT_SIDES.get(s.content).copied().unwrap_or("?"));
        j["layers_on_it"] = json!(self.project.track().layers.iter().filter(|l| l.maps_to(s.id)).map(|l| l.name.clone()).collect::<Vec<_>>());
        j["virtual_outputs"] = json!(self.project.feeds.iter().filter(|f| f.regions.iter().any(|r| r.source == s.id)).map(|f| f.name.clone()).collect::<Vec<_>>());
        j
    }

    pub(crate) fn layer_screens_json(&self, l: &Layer) -> Value {
        if l.screens.is_empty() {
            return json!("tutti");
        }
        let list: Vec<Value> = self.project.stage.screens.iter().filter(|s| l.screens.contains(&s.id)).map(|s| json!({ "id": s.id, "name": s.name })).collect();
        if list.is_empty() {
            json!("nessuno")
        } else {
            json!(list)
        }
    }

    fn projector_json(&self, p: &Projector) -> Value {
        let mut j = serde_json::to_value(p).unwrap_or(json!({}));
        j["render_mode_label"] = json!(RENDER_MODES.get(p.render_mode).copied().unwrap_or("?"));
        j["source_id"] = json!(p.source_key());
        j["lights"] = json!(self
            .project
            .stage
            .screens
            .iter()
            .filter(|s| s.is_projection())
            .filter(|s| {
                let (c, _, _, n) = s.frame();
                p.light_at(c, n) > 0.0
            })
            .map(|s| s.name.clone())
            .collect::<Vec<_>>());
        j
    }

    fn source_name(&self, key: u32) -> String {
        if key >= PROJECTOR_SOURCE {
            self.project.stage.projectors.iter().find(|p| p.source_key() == key).map(|p| format!("Proiettore · {}", p.name)).unwrap_or_else(|| "?".into())
        } else {
            self.project.stage.screens.iter().find(|s| s.id == key).map(|s| s.name.clone()).unwrap_or_else(|| "?".into())
        }
    }

    fn feed_json(&self, f: &Feed) -> Value {
        let mut j = serde_json::to_value(f).unwrap_or(json!({}));
        if let Some(rs) = j.get_mut("regions").and_then(|r| r.as_array_mut()) {
            for (i, (r, fr)) in rs.iter_mut().zip(&f.regions).enumerate() {
                r["index"] = json!(i);
                r["source_name"] = json!(self.source_name(fr.source));
            }
        }
        j["shown_on_displays"] = json!(self.project.outputs.iter().filter(|o| o.feed == f.id).map(|o| json!({ "device": o.device, "on": self.active_outputs.contains(&o.device) })).collect::<Vec<_>>());
        j
    }

    fn screen_idx(&self, v: Option<&Value>) -> Result<usize, String> {
        let v = v.ok_or("manca \"screen\" (id o nome)")?;
        self.project.stage.screens.iter().position(|s| named(v, s.id as u64, &s.name)).ok_or_else(|| format!("schermo {v} non trovato"))
    }

    fn projector_idx(&self, v: Option<&Value>) -> Result<usize, String> {
        let v = v.ok_or("manca \"projector\" (id o nome)")?;
        self.project.stage.projectors.iter().position(|p| named(v, p.id as u64, &p.name)).ok_or_else(|| format!("proiettore {v} non trovato"))
    }

    fn feed_idx(&self, v: Option<&Value>) -> Result<usize, String> {
        let v = v.ok_or("manca \"virtual_output\" (id o nome dell'uscita virtuale)")?;
        self.project.feeds.iter().position(|f| named(v, f.id as u64, &f.name)).ok_or_else(|| format!("uscita virtuale {v} non trovata"))
    }

    /// A track by index or name; the open one when not given.
    fn track_idx(&self, v: Option<&Value>) -> Result<usize, String> {
        match v {
            None | Some(Value::Null) => Ok(self.project.current),
            Some(Value::Number(n)) => n.as_u64().map(|i| i as usize).filter(|i| *i < self.project.tracks.len()).ok_or_else(|| "traccia non trovata".into()),
            Some(Value::String(s)) => self
                .project
                .tracks
                .iter()
                .position(|t| t.name.eq_ignore_ascii_case(s.trim()))
                .or_else(|| s.trim().parse::<usize>().ok().filter(|i| *i < self.project.tracks.len()))
                .ok_or_else(|| format!("traccia «{s}» non trovata")),
            Some(v) => Err(format!("traccia {v} non valida")),
        }
    }

    /// The picture source named by "screen" or "projector": its key and resolution.
    fn source_of(&self, a: &Value) -> Result<(u32, [u32; 2]), String> {
        if a.get("screen").is_some() {
            let s = &self.project.stage.screens[self.screen_idx(a.get("screen"))?];
            Ok((s.id, s.resolution))
        } else if a.get("projector").is_some() {
            let p = &self.project.stage.projectors[self.projector_idx(a.get("projector"))?];
            Ok((p.source_key(), p.resolution))
        } else {
            Err("indica \"screen\" o \"projector\"".into())
        }
    }

    fn screen_ids(&self, list: &Value) -> Result<Vec<u32>, String> {
        let items = match list {
            Value::Array(v) => v.clone(),
            v => vec![v.clone()],
        };
        items.iter().map(|v| self.screen_idx(Some(v)).map(|i| self.project.stage.screens[i].id)).collect()
    }

    /// A position in the open track: beat, seconds, timecode or bar ("9.1").
    fn beat_from(&self, a: &Value) -> Option<f64> {
        let spb = self.project.track().sec_per_beat();
        if let Some(b) = a.get("beat").and_then(|v| v.as_f64()) {
            Some(b)
        } else if let Some(s) = a.get("seconds").and_then(|v| v.as_f64()) {
            Some(s / spb)
        } else if let Some(t) = a.get("timecode").and_then(|v| v.as_str()) {
            crate::midi::parse_tc(t, self.project.fps).map(|s| s / spb)
        } else if let Some(b) = a.get("bar").and_then(|v| v.as_str()) {
            let p: Vec<f64> = b.split('.').filter_map(|x| x.parse().ok()).collect();
            Some((p.first().copied().unwrap_or(1.0).max(1.0) - 1.0) * BEATS_PER_BAR + (p.get(1).copied().unwrap_or(1.0).max(1.0) - 1.0))
        } else {
            None
        }
    }

    /// None when `cmd` isn't one of these commands.
    pub fn remote_edit(&mut self, cmd: &str, a: &Value) -> Option<Result<Value, String>> {
        let r = match cmd {
            "projectors" => Ok(json!(self.project.stage.projectors.iter().map(|p| self.projector_json(p)).collect::<Vec<_>>())),
            "virtual_output" => self.feed_idx(a.get("virtual_output")).map(|i| self.feed_json(&self.project.feeds[i])),
            "cues" => self.track_idx(a.get("track")).map(|ti| {
                json!(self.project.tracks[ti]
                    .cues
                    .iter()
                    .enumerate()
                    .map(|(i, c)| json!({ "index": i, "bar": bar_beat(c.beat), "beat": c.beat, "note": c.note, "section": c.section, "at_end": SECTION_END.get(c.at_end as usize).copied().unwrap_or("?") }))
                    .collect::<Vec<_>>())
            }),
            "keyframes" => self.cmd_keyframes(a),
            "show_data" => (|| {
                let mut v = serde_json::to_value(&self.project).map_err(|e| e.to_string())?;
                let mut cur = &mut v;
                for p in path_parts(a.get("path").and_then(|p| p.as_str()).unwrap_or("")) {
                    cur = step(cur, &p)?;
                }
                Ok(cur.clone())
            })(),

            // ---- stage
            "add_screen" => self.cmd_add_screen(a),
            "update_screen" => (|| {
                let i = self.screen_idx(a.get("screen"))?;
                let a = normalize(a);
                patch(&mut self.project.stage.screens[i], &a, &["screen"])?;
                Ok(self.screen_json(&self.project.stage.screens[i]))
            })(),
            "delete_screen" => (|| {
                let i = self.screen_idx(a.get("screen"))?;
                let s = self.project.stage.screens.remove(i);
                for f in self.project.feeds.iter_mut() {
                    f.regions.retain(|r| r.source != s.id);
                }
                for t in self.project.tracks.iter_mut() {
                    for l in t.layers.iter_mut() {
                        if l.screens.contains(&s.id) {
                            l.screens.retain(|x| *x != s.id);
                            if l.screens.is_empty() {
                                l.screens.push(0); // it was only on this screen: now on none
                            }
                        }
                    }
                }
                if self.stage_sel == StageSel::Screen(s.id) {
                    self.stage_sel = StageSel::None;
                }
                if self.ctx_obj == StageSel::Screen(s.id) {
                    self.ctx_obj = StageSel::None;
                }
                Ok(json!(format!("schermo «{}» eliminato", s.name)))
            })(),
            "add_projector" => (|| {
                let id = self.project.new_projector_id();
                let mut p = Projector {
                    id,
                    name: format!("Proiettore {id}"),
                    offset: [0.0, 7.0, 3.0],
                    rotation: [-15.0, 0.0, 0.0],
                    colour: [0.6, 1.0, 0.4],
                    render_mode: 3,
                    lumens: 15000.0,
                    fov: 40.0,
                    throw: 15.0,
                    resolution: [1920, 1080],
                };
                patch(&mut p, &normalize(a), &[])?;
                let j = self.projector_json(&p);
                self.project.stage.projectors.push(p);
                Ok(j)
            })(),
            "update_projector" => (|| {
                let i = self.projector_idx(a.get("projector"))?;
                patch(&mut self.project.stage.projectors[i], &normalize(a), &["projector"])?;
                Ok(self.projector_json(&self.project.stage.projectors[i]))
            })(),
            "delete_projector" => (|| {
                let i = self.projector_idx(a.get("projector"))?;
                let p = self.project.stage.projectors.remove(i);
                let key = p.source_key();
                for f in self.project.feeds.iter_mut() {
                    f.regions.retain(|r| r.source != key);
                }
                if self.stage_sel == StageSel::Projector(p.id) {
                    self.stage_sel = StageSel::None;
                }
                if self.ctx_obj == StageSel::Projector(p.id) {
                    self.ctx_obj = StageSel::None;
                }
                Ok(json!(format!("proiettore «{}» eliminato", p.name)))
            })(),
            "set_stage" => (|| {
                let mut st = self.project.stage.clone();
                patch(&mut st, a, &["screens", "projectors"])?;
                self.project.stage = st;
                Ok(json!({ "floor_size": self.project.stage.floor_size, "people": self.project.stage.people }))
            })(),

            // ---- layers: which screens, timing, keyframes
            "layer_screens" => (|| {
                let id = self.find_layer_id_pub(a.get("layer"))?;
                let all: Vec<u32> = self.project.stage.screens.iter().map(|s| s.id).collect();
                let cur: Vec<u32> = {
                    let l = self.project.track().find(id).ok_or("layer non trovato")?;
                    if l.screens.is_empty() {
                        all.clone()
                    } else {
                        l.screens.iter().copied().filter(|s| all.contains(s)).collect()
                    }
                };
                let mut want = match a.get("screens") {
                    Some(Value::String(s)) if ["all", "tutti", "tutto"].contains(&s.trim().to_lowercase().as_str()) => all.clone(),
                    Some(Value::String(s)) if ["none", "nessuno"].contains(&s.trim().to_lowercase().as_str()) => vec![],
                    Some(v) => self.screen_ids(v)?,
                    None => cur,
                };
                if let Some(v) = a.get("add") {
                    for s in self.screen_ids(v)? {
                        if !want.contains(&s) {
                            want.push(s);
                        }
                    }
                }
                if let Some(v) = a.get("remove") {
                    let r = self.screen_ids(v)?;
                    want.retain(|s| !r.contains(s));
                }
                let l = self.project.track_mut().find_mut(id).ok_or("layer non trovato")?;
                l.screens = if !all.is_empty() && all.iter().all(|s| want.contains(s)) {
                    vec![]
                } else if want.is_empty() {
                    vec![0]
                } else {
                    want
                };
                let l = l.clone();
                Ok(json!({ "layer": l.name, "screens": self.layer_screens_json(&l) }))
            })(),
            "update_layer" => (|| {
                let id = self.find_layer_id_pub(a.get("layer"))?;
                let start = a.get("start_beat").and_then(|v| v.as_f64()).or_else(|| a.get("bar").and_then(|_| self.beat_from(&json!({ "bar": a["bar"] }))));
                let t = self.project.track_mut();
                let i = t.layers.iter().position(|l| l.id == id).ok_or("layer non trovato")?;
                {
                    let l = &mut t.layers[i];
                    if let Some(n) = a.get("name").and_then(|v| v.as_str()) {
                        l.name = n.to_string();
                    }
                    if let Some(s) = start {
                        l.start = s.max(0.0);
                    }
                    if let Some(len) = a.get("length_beats").and_then(|v| v.as_f64()) {
                        l.length = len.max(0.25);
                    }
                    if let Some(b) = a.get("locked").and_then(|v| v.as_bool()) {
                        l.locked = b;
                    }
                    if let Some(b) = a.get("anchored").and_then(|v| v.as_bool()) {
                        l.anchored = b;
                    }
                }
                if let Some(row) = a.get("row").and_then(|v| v.as_u64()) {
                    let l = t.layers.remove(i);
                    let row = (row as usize).min(t.layers.len());
                    t.layers.insert(row, l);
                }
                let l = self.project.track().find(id).cloned().ok_or("layer non trovato")?;
                Ok(json!({ "id": l.id, "name": l.name, "start": bar_beat(l.start), "start_beat": l.start, "length_beats": l.length, "row": self.project.track().layers.iter().position(|x| x.id == id), "locked": l.locked }))
            })(),
            "set_keyframe" => (|| {
                let id = self.find_layer_id_pub(a.get("layer"))?;
                let beat = self.beat_from(a).unwrap_or(self.beat);
                let key = a.get("key").and_then(|k| k.as_str()).ok_or("manca \"key\"")?.to_string();
                let v = a.get("value").ok_or("manca \"value\"")?;
                let l = self.project.track_mut().find_mut(id).ok_or("layer non trovato")?;
                let d = l.kind.def(&key).ok_or_else(|| format!("il layer {} non ha il valore «{key}»", l.kind.label()))?;
                let fv = crate::remote::parse_value(d.kind, v)?;
                let local = beat - l.start;
                l.keys.entry(key.clone()).or_default().set(local, fv);
                let n = l.keys.get(&key).map(|s| s.keys.len()).unwrap_or(0);
                Ok(json!({ "layer": l.name, "key": key, "at": bar_beat(beat), "keyframes": n }))
            })(),
            "clear_keyframes" => (|| {
                let id = self.find_layer_id_pub(a.get("layer"))?;
                let beat = self.beat;
                let key = a.get("key").and_then(|k| k.as_str()).ok_or("manca \"key\"")?.to_string();
                let l = self.project.track_mut().find_mut(id).ok_or("layer non trovato")?;
                let keep = l.value(&key, beat - l.start);
                if l.keys.remove(&key).is_none() {
                    return Err(format!("«{key}» non ha keyframe"));
                }
                l.params.insert(key.clone(), keep);
                Ok(json!(format!("keyframe di «{key}» tolti; resta il valore al cursore")))
            })(),

            // ---- tracks and cues
            "add_track" => (|| {
                let mut t = Track::new(a.get("name").and_then(|v| v.as_str()).unwrap_or("Nuova traccia"));
                patch(&mut t, a, &["open", "name"])?;
                self.project.tracks.push(t);
                let i = self.project.tracks.len() - 1;
                if a.get("open").and_then(|v| v.as_bool()).unwrap_or(true) {
                    self.select_track(i);
                }
                Ok(json!({ "index": i, "name": self.project.tracks[i].name }))
            })(),
            "update_track" => (|| {
                let i = self.track_idx(a.get("track"))?;
                let mut t = self.project.tracks[i].clone();
                patch(&mut t, a, &["track", "layers", "cues"])?;
                self.project.tracks[i] = t;
                let t = &self.project.tracks[i];
                Ok(json!({ "index": i, "name": t.name, "bpm": t.bpm, "length_beats": t.length_beats, "opacity": t.opacity, "tc_follow": t.tc_follow, "tc_start": t.tc_start }))
            })(),
            "delete_track" => (|| {
                let i = self.track_idx(a.get("track"))?;
                if self.project.tracks.len() <= 1 {
                    return Err("è l'unica traccia: non si può eliminare".into());
                }
                let t = self.project.tracks.remove(i);
                if self.project.current >= i && self.project.current > 0 {
                    self.project.current -= 1;
                }
                self.bg.clear();
                self.selected.clear();
                self.editors.clear();
                self.jump(0.0);
                self.playing = false;
                Ok(json!(format!("traccia «{}» eliminata", t.name)))
            })(),
            "move_track" => (|| {
                let i = self.track_idx(a.get("track"))?;
                let to = a.get("to").and_then(|v| v.as_u64()).ok_or("manca \"to\" (nuova posizione, 0 = prima)")? as usize;
                self.move_track(i, to.min(self.project.tracks.len() - 1));
                Ok(json!(self.project.tracks.iter().map(|t| t.name.clone()).collect::<Vec<_>>()))
            })(),
            "add_cue" => (|| {
                let ti = self.track_idx(a.get("track"))?;
                let beat = self.beat_from(a).unwrap_or(self.beat).max(0.0);
                let at_end = a.get("at_end").and_then(|v| choice(v, SECTION_END)).unwrap_or(0) as u8;
                let c = Cue { beat, note: a.get("note").and_then(|v| v.as_str()).unwrap_or("").to_string(), section: a.get("section").and_then(|v| v.as_bool()).unwrap_or(false), at_end };
                let t = &mut self.project.tracks[ti];
                t.cues.push(c);
                t.cues.sort_by(|x, y| x.beat.partial_cmp(&y.beat).unwrap_or(std::cmp::Ordering::Equal));
                Ok(json!({ "added_at": bar_beat(beat), "cues": t.cues.len() }))
            })(),
            "update_cue" => (|| {
                let ti = self.track_idx(a.get("track"))?;
                let i = a.get("index").and_then(|v| v.as_u64()).ok_or("manca \"index\" (vedi list_cues)")? as usize;
                let beat = self.beat_from(a);
                let t = &mut self.project.tracks[ti];
                let c = t.cues.get_mut(i).ok_or("cue non trovato")?;
                if let Some(b) = beat {
                    c.beat = b.max(0.0);
                }
                if let Some(n) = a.get("note").and_then(|v| v.as_str()) {
                    c.note = n.to_string();
                }
                if let Some(s) = a.get("section").and_then(|v| v.as_bool()) {
                    c.section = s;
                }
                if let Some(e) = a.get("at_end").and_then(|v| choice(v, SECTION_END)) {
                    c.at_end = e as u8;
                }
                t.cues.sort_by(|x, y| x.beat.partial_cmp(&y.beat).unwrap_or(std::cmp::Ordering::Equal));
                Ok(json!("cue aggiornato"))
            })(),
            "delete_cue" => (|| {
                let ti = self.track_idx(a.get("track"))?;
                let i = a.get("index").and_then(|v| v.as_u64()).ok_or("manca \"index\"")? as usize;
                let t = &mut self.project.tracks[ti];
                if i >= t.cues.len() {
                    return Err("cue non trovato".into());
                }
                let c = t.cues.remove(i);
                Ok(json!(format!("cue a {} eliminato", bar_beat(c.beat))))
            })(),

            // ---- virtual outputs, regions, displays
            "add_virtual_output" => (|| {
                let id = self.project.new_feed_id();
                let mut f = Feed::new(id, a.get("name").and_then(|v| v.as_str()).unwrap_or(&format!("Uscita {id}")), [1920, 1080], vec![]);
                let mut sources = vec![];
                for s in a.get("screens").map(|v| self.screen_ids(v)).transpose()?.unwrap_or_default() {
                    if let Some(sc) = self.project.stage.screens.iter().find(|x| x.id == s) {
                        sources.push((sc.id, sc.resolution));
                    }
                }
                if let Some(v) = a.get("projectors") {
                    let items = if let Value::Array(x) = v { x.clone() } else { vec![v.clone()] };
                    for p in items {
                        let pr = &self.project.stage.projectors[self.projector_idx(Some(&p))?];
                        sources.push((pr.source_key(), pr.resolution));
                    }
                }
                for (key, res) in sources {
                    let x = next_x(&f);
                    f.regions.push(Region::from_source(key, res, x, 0.0));
                }
                if !f.regions.is_empty() {
                    let w = next_x(&f);
                    let h = f.regions.iter().map(|r| r.output[1] + r.output[3]).fold(0.0, f32::max);
                    f.resolution = [w.round().max(1.0) as u32, h.round().max(1.0) as u32];
                }
                patch(&mut f, a, &["name", "screens", "projectors"])?;
                let j = self.feed_json(&f);
                self.project.feeds.push(f);
                Ok(j)
            })(),
            "update_virtual_output" => (|| {
                let i = self.feed_idx(a.get("virtual_output"))?;
                patch(&mut self.project.feeds[i], a, &["virtual_output", "regions"])?;
                Ok(self.feed_json(&self.project.feeds[i]))
            })(),
            "delete_virtual_output" => (|| {
                let i = self.feed_idx(a.get("virtual_output"))?;
                let f = self.project.feeds.remove(i);
                for o in self.project.outputs.iter_mut() {
                    if o.feed == f.id {
                        o.feed = 0;
                    }
                }
                Ok(json!(format!("uscita virtuale «{}» eliminata", f.name)))
            })(),
            "add_region" => (|| {
                let i = self.feed_idx(a.get("virtual_output"))?;
                let (key, res) = self.source_of(a)?;
                let x = next_x(&self.project.feeds[i]);
                let mut r = Region::from_source(key, res, x, 0.0);
                patch(&mut r, a, &["virtual_output", "screen", "projector"])?;
                self.project.feeds[i].regions.push(r);
                let n = self.project.feeds[i].regions.len() - 1;
                Ok(json!({ "region": n, "virtual_output": self.feed_json(&self.project.feeds[i]) }))
            })(),
            "update_region" => (|| {
                let i = self.feed_idx(a.get("virtual_output"))?;
                let ri = a.get("region").and_then(|v| v.as_u64()).ok_or("manca \"region\" (indice, vedi get_virtual_output)")? as usize;
                let src = if a.get("screen").is_some() || a.get("projector").is_some() { Some(self.source_of(a)?.0) } else { None };
                let r = self.project.feeds[i].regions.get_mut(ri).ok_or("regione non trovata")?;
                let mut nr = r.clone();
                patch(&mut nr, a, &["virtual_output", "region", "screen", "projector"])?;
                if let Some(s) = src {
                    nr.source = s;
                }
                *r = nr;
                Ok(self.feed_json(&self.project.feeds[i]))
            })(),
            "delete_region" => (|| {
                let i = self.feed_idx(a.get("virtual_output"))?;
                let ri = a.get("region").and_then(|v| v.as_u64()).ok_or("manca \"region\"")? as usize;
                if ri >= self.project.feeds[i].regions.len() {
                    return Err("regione non trovata".into());
                }
                self.project.feeds[i].regions.remove(ri);
                self.map.region = None;
                Ok(self.feed_json(&self.project.feeds[i]))
            })(),
            "assign_display" => (|| {
                let dev = a.get("device").and_then(|d| d.as_str()).ok_or("manca \"device\" (vedi list_outputs)")?.to_string();
                if !self.displays.iter().any(|d| d.device == dev) {
                    return Err(format!("display {dev} non collegato"));
                }
                let feed = match a.get("virtual_output") {
                    None => None,
                    Some(Value::Null) => Some(0),
                    Some(Value::Number(n)) if n.as_u64() == Some(0) => Some(0),
                    Some(v) => Some(self.project.feeds[self.feed_idx(Some(v))?].id),
                };
                self.mapping_mut_pub(&dev);
                let o = self.project.outputs.iter_mut().find(|o| o.device == dev).ok_or("display non trovato")?;
                if let Some(f) = feed {
                    o.feed = f;
                }
                if let Some(v) = a.get("fit").and_then(|v| choice(v, OUTPUT_FIT)) {
                    o.fit = v as u8;
                }
                if let Some(v) = a.get("quality") {
                    let names: Vec<&str> = OUTPUT_QUALITY.iter().map(|q| q.0).collect();
                    o.quality = choice(v, &names).ok_or_else(|| format!("qualità: {}", names.join(", ")))?;
                }
                let o = o.clone();
                if let Some(on) = a.get("on").and_then(|v| v.as_bool()) {
                    if on && !self.active_outputs.contains(&dev) {
                        self.active_outputs.push(dev.clone());
                    } else if !on {
                        self.active_outputs.retain(|d| d != &dev);
                    }
                }
                let shows = self.project.feeds.iter().find(|f| f.id == o.feed).map(|f| f.name.clone());
                Ok(json!({ "device": dev, "shows": shows, "fit": OUTPUT_FIT.get(o.fit as usize), "quality": OUTPUT_QUALITY.get(o.quality).map(|q| q.0), "on": self.active_outputs.contains(&dev) }))
            })(),

            // ---- the show as a whole
            "update_show" => (|| {
                const OTHER: &[&str] = &["stage", "tracks", "feeds", "outputs", "current", "next_id", "preview_layout"];
                if let Some(k) = a.as_object().and_then(|m| m.keys().find(|k| OTHER.contains(&k.as_str()))) {
                    return Err(format!("«{k}» si cambia con gli strumenti dedicati o con set_show_data"));
                }
                let mut p = self.project.clone();
                patch(&mut p, a, &[])?;
                self.project = p;
                Ok(json!({ "name": self.project.name, "fps": self.project.fps, "output_fps": self.project.output_fps, "master_brightness": self.project.master_brightness }))
            })(),
            "set_show_data" => (|| {
                let path = a.get("path").and_then(|p| p.as_str()).filter(|p| !p.trim().is_empty()).ok_or("manca \"path\" (es. stage.screens.0.offset)")?;
                let value = a.get("value").ok_or("manca \"value\"")?.clone();
                let mut v = serde_json::to_value(&self.project).map_err(|e| e.to_string())?;
                {
                    let mut cur = &mut v;
                    for p in path_parts(path) {
                        cur = step(cur, &p)?;
                    }
                    *cur = value;
                }
                let mut p: Project = serde_json::from_value(v).map_err(|e| format!("valore non valido per «{path}»: {e}"))?;
                if p.tracks.is_empty() {
                    return Err("lo spettacolo deve avere almeno una traccia".into());
                }
                p.current = p.current.min(p.tracks.len() - 1);
                let max_id = p.tracks.iter().flat_map(|t| t.layers.iter().map(|l| l.id)).max().unwrap_or(0);
                p.next_id = p.next_id.max(max_id + 1);
                let track_changed = p.current != self.project.current || p.tracks.len() != self.project.tracks.len();
                self.project = p;
                if track_changed {
                    self.bg.clear();
                    self.selected.clear();
                    self.editors.clear();
                }
                let len = self.project.track().length_beats;
                self.beat = self.beat.min(len);
                Ok(json!(format!("«{path}» cambiato")))
            })(),
            "undo" => {
                self.undo();
                Ok(json!(self.status))
            }
            "redo" => {
                self.redo();
                Ok(json!(self.status))
            }
            "set_view" => (|| {
                let v = a.get("view").and_then(|v| v.as_str()).ok_or("manca \"view\" (Stage o Feed)")?.to_lowercase();
                self.view_mode = if v.starts_with('f') || v.starts_with('o') || v.contains("mapp") { crate::app::ViewMode::Outputs } else { crate::app::ViewMode::Stage };
                Ok(json!(if self.view_mode == crate::app::ViewMode::Stage { "Stage" } else { "Feed" }))
            })(),
            "play_section" => {
                self.cmd_play_section();
                Ok(json!(bar_beat(self.beat)))
            }
            "loop_section" => {
                self.cmd_loop_section();
                Ok(json!(bar_beat(self.beat)))
            }
            "open_show" => (|| {
                let p = std::path::PathBuf::from(a.get("path").and_then(|p| p.as_str()).ok_or("manca \"path\"")?);
                let pr = crate::app::load(&p)?;
                self.set_project(pr);
                self.status = format!("Aperto: {}", p.display());
                self.path = Some(p);
                Ok(json!(self.project.name))
            })(),
            "save_show_as" => (|| {
                let mut p = std::path::PathBuf::from(a.get("path").and_then(|p| p.as_str()).ok_or("manca \"path\"")?);
                if p.extension().is_none() {
                    p.set_extension("videopizza");
                }
                let s = serde_json::to_string_pretty(&self.project).map_err(|e| e.to_string())?;
                std::fs::write(&p, s).map_err(|e| format!("non salvato: {e}"))?;
                self.status = format!("Salvato: {}", p.display());
                self.path = Some(p.clone());
                Ok(json!(p.to_string_lossy()))
            })(),
            _ => return None,
        };
        Some(r)
    }

    fn cmd_keyframes(&self, a: &Value) -> Result<Value, String> {
        let id = self.find_layer_id_pub(a.get("layer"))?;
        let l = self.project.track().find(id).ok_or("layer non trovato")?;
        let only = a.get("key").and_then(|k| k.as_str());
        let mut out = serde_json::Map::new();
        for (k, seq) in &l.keys {
            if only.is_some_and(|o| o != k) || seq.keys.is_empty() {
                continue;
            }
            let v = serde_json::to_value(seq).unwrap_or(json!(null));
            out.insert(k.clone(), json!({ "layer_start_beat": l.start, "times_are_beats_from_layer_start": true, "sequence": v }));
        }
        Ok(Value::Object(out))
    }

    fn cmd_add_screen(&mut self, a: &Value) -> Result<Value, String> {
        let id = self.project.new_screen_id();
        let mut s = Screen {
            id,
            name: format!("Schermo {id}"),
            offset: [0.0, 1.6, 3.0],
            rotation: [0.0, 0.0, 0.0],
            size: [4.0, 2.25],
            resolution: [1280, 720],
            alpha: 1.0,
            content: 0,
            master_fade: 1.0,
            kind: ScreenKind::Led,
        };
        patch(&mut s, &normalize(a), &["add_to_virtual_output"])?;
        // optionally straight into a virtual output (new one with "new")
        let target = a.get("add_to_virtual_output").cloned();
        self.project.stage.screens.push(s.clone());
        if let Some(t) = target {
            if t.as_str().map(|x| x.eq_ignore_ascii_case("new") || x.eq_ignore_ascii_case("nuova")).unwrap_or(false) {
                let fid = self.project.new_feed_id();
                self.project.feeds.push(Feed::new(fid, &format!("Uscita {}", s.name), s.resolution, vec![Region::full(&s, 0.0, 0.0)]));
            } else {
                let i = self.feed_idx(Some(&t))?;
                let x = next_x(&self.project.feeds[i]);
                self.project.feeds[i].regions.push(Region::full(&s, x, 0.0));
            }
        }
        self.stage_sel = StageSel::Screen(id);
        Ok(self.screen_json(&s))
    }
}
