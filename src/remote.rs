//! Remote control for the MCP server (videopizza-mcp.exe): VideoPizza listens on this computer
//! only (127.0.0.1), every request carries a secret code written to
//! %APPDATA%\VideoPizza\remote.json, and requests are carried out on the drawing thread at the
//! next frame. In show mode only reading requests are accepted.
//!
//! Protocol: one JSON object per line, {"token": "...", "cmd": "...", "args": {...}}, answered
//! by one line {"ok": true, "result": ...} or {"ok": false, "error": "..."}.

use crate::app::App;
use crate::fields::{FieldValue, Kind};
use crate::model::*;
use eframe::egui;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

pub const FIRST_PORT: u16 = 47123;

/// Requests that only read (allowed in show mode too).
pub const READ_CMDS: &[&str] = &[
    "status", "tracks", "layers", "layer", "screens", "outputs", "fields", "screenshot", "projectors", "virtual_output", "cues", "show_data", "keyframes", "files",
];

pub fn is_read(cmd: &str) -> bool {
    READ_CMDS.contains(&cmd)
}

pub struct Request {
    pub cmd: String,
    pub args: Value,
    pub reply: Sender<Result<Value, String>>,
}

pub struct Remote {
    rx: Receiver<Request>,
    pub port: u16,
    pub last: String,
    pub count: u64,
    /// A screenshot being taken: where it goes and who waits for it.
    shot: Option<(std::path::PathBuf, Sender<Result<Value, String>>, u32)>,
}

/// %APPDATA%\VideoPizza\remote.json: port and secret code for the MCP server.
pub fn info_file() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))?;
    Some(base.join("VideoPizza").join("remote.json"))
}

fn random_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut s = String::new();
    for i in 0..2u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i ^ std::process::id() as u64);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        s.push_str(&format!("{:016x}", h.finish()));
    }
    s
}

/// Start listening (None when no local port could be opened).
pub fn start() -> Option<Remote> {
    let listener = (0..10).find_map(|i| TcpListener::bind(("127.0.0.1", FIRST_PORT + i)).ok())?;
    let port = listener.local_addr().ok()?.port();
    let token = random_token();
    if let Some(p) = info_file() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, json!({ "port": port, "token": token, "pid": std::process::id() }).to_string());
    }
    let (tx, rx) = channel::<Request>();
    std::thread::Builder::new()
        .name("remote".into())
        .spawn(move || {
            for s in listener.incoming().flatten() {
                let (tx, token) = (tx.clone(), token.clone());
                std::thread::spawn(move || serve(s, tx, token));
            }
        })
        .ok()?;
    Some(Remote { rx, port, last: String::new(), count: 0, shot: None })
}

fn serve(stream: TcpStream, tx: Sender<Request>, token: String) {
    let Ok(mut out) = stream.try_clone() else { return };
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Err(e) => json!({ "ok": false, "error": format!("richiesta non valida: {e}") }),
            Ok(v) if v.get("token").and_then(|t| t.as_str()) != Some(token.as_str()) => json!({ "ok": false, "error": "codice di accesso errato" }),
            Ok(v) => {
                let cmd = v.get("cmd").and_then(|c| c.as_str()).unwrap_or("").to_string();
                let args = v.get("args").cloned().unwrap_or(json!({}));
                let (rtx, rrx) = channel();
                if tx.send(Request { cmd, args, reply: rtx }).is_err() {
                    break;
                }
                match rrx.recv_timeout(Duration::from_secs(15)) {
                    Ok(Ok(r)) => json!({ "ok": true, "result": r }),
                    Ok(Err(e)) => json!({ "ok": false, "error": e }),
                    Err(_) => json!({ "ok": false, "error": "VideoPizza non ha risposto in tempo (finestra ridotta a icona?)" }),
                }
            }
        };
        if writeln!(out, "{answer}").is_err() {
            break;
        }
    }
}

/// A layer value as sent by the MCP client, checked against the kind of value it is.
pub(crate) fn parse_value(kind: Kind, v: &Value) -> Result<FieldValue, String> {
    Ok(match kind {
        Kind::Float { min, max, .. } => FieldValue::F((v.as_f64().ok_or("serve un numero")? as f32).clamp(min, max)),
        Kind::Int { min, max } => FieldValue::F((v.as_f64().ok_or("serve un numero")?.round() as f32).clamp(min as f32, max as f32)),
        Kind::Choice(opts) => {
            let i = match v {
                Value::String(s) => opts.iter().position(|o| o.eq_ignore_ascii_case(s.trim())),
                Value::Number(n) => n.as_u64().map(|i| i as usize).filter(|i| *i < opts.len()),
                _ => None,
            }
            .ok_or_else(|| format!("scegli tra: {}", opts.join(", ")))?;
            FieldValue::I(i)
        }
        Kind::Colour => {
            let c: Vec<f32> = v.as_array().ok_or("serve [r,g,b,a]")?.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect();
            FieldValue::C([c.first().copied().unwrap_or(1.0), c.get(1).copied().unwrap_or(1.0), c.get(2).copied().unwrap_or(1.0), c.get(3).copied().unwrap_or(1.0)])
        }
        Kind::Vec2 { .. } => {
            let c: Vec<f32> = v.as_array().ok_or("serve [x,y]")?.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect();
            FieldValue::V2([c.first().copied().unwrap_or(0.0), c.get(1).copied().unwrap_or(0.0)])
        }
        Kind::Media | Kind::AudioFile | Kind::LiveDevice => FieldValue::S(v.as_str().ok_or("serve un testo")?.to_string()),
    })
}

fn field_json(l: &Layer, key: &str, v: &FieldValue) -> Value {
    match v {
        FieldValue::F(f) => json!((*f as f64 * 1000.0).round() / 1000.0),
        FieldValue::I(i) => match l.kind.def(key).map(|d| d.kind) {
            Some(Kind::Choice(opts)) => json!(opts.get(*i).copied().unwrap_or("?")),
            _ => json!(i),
        },
        FieldValue::V2(a) => json!(a),
        FieldValue::C(c) => json!(c),
        FieldValue::S(s) => json!(s),
    }
}

impl App {
    /// Every frame: carry out what the MCP server asked.
    pub fn remote_frame(&mut self, ctx: &egui::Context) {
        if self.remote.is_none() {
            return;
        }
        let reqs: Vec<Request> = self.remote.as_ref().map(|r| r.rx.try_iter().collect()).unwrap_or_default();
        for req in reqs {
            if let Some(r) = self.remote.as_mut() {
                r.count += 1;
                r.last = req.cmd.clone();
            }
            if self.show.is_some() && !is_read(&req.cmd) {
                let _ = req.reply.send(Err("Show mode attivo: VideoPizza accetta solo comandi di lettura (stato, elenchi, screenshot). Spegni lo Show mode in VideoPizza per cambiare qualcosa.".into()));
                continue;
            }
            if req.cmd == "screenshot" {
                let n = self.remote.as_ref().map(|r| r.count).unwrap_or(0);
                let path = std::env::temp_dir().join(format!("videopizza-screenshot-{n}.png"));
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                if let Some(r) = self.remote.as_mut() {
                    r.shot = Some((path, req.reply, 0));
                }
                continue;
            }
            let res = self.remote_cmd(&req.cmd, &req.args);
            let _ = req.reply.send(res);
        }
        // a screenshot arriving
        let taking = self.remote.as_ref().map(|r| r.shot.is_some()).unwrap_or(false);
        if taking && self.screenshot.is_none() {
            let img = ctx.input(|i| {
                i.raw.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            let r = self.remote.as_mut().unwrap();
            if let Some(img) = img {
                let (path, reply, _) = r.shot.take().unwrap();
                let [w, h] = img.size;
                let mut bytes = Vec::with_capacity(w * h * 4);
                for p in &img.pixels {
                    bytes.extend_from_slice(&[p.r(), p.g(), p.b(), 255]);
                }
                let res = match image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                    Some(buf) => {
                        // keep it light: at most 1280 px wide
                        let buf = if w > 1280 { image::imageops::resize(&buf, 1280, (h as u32 * 1280 / w as u32).max(1), image::imageops::FilterType::Triangle) } else { buf };
                        match buf.save(&path) {
                            Ok(()) => Ok(json!({ "path": path.to_string_lossy(), "width": buf.width(), "height": buf.height() })),
                            Err(e) => Err(format!("screenshot non salvato: {e}")),
                        }
                    }
                    None => Err("screenshot vuoto".into()),
                };
                let _ = reply.send(res);
            } else if let Some(s) = r.shot.as_mut() {
                s.2 += 1;
                if s.2 > 120 {
                    let (_, reply, _) = r.shot.take().unwrap();
                    let _ = reply.send(Err("screenshot non arrivato".into()));
                }
            }
        }
    }

    pub(crate) fn find_layer_id_pub(&self, v: Option<&Value>) -> Result<u64, String> {
        self.find_layer_id(v)
    }

    fn find_layer_id(&self, v: Option<&Value>) -> Result<u64, String> {
        let v = v.ok_or("manca \"layer\" (id o nome)")?;
        let t = self.project.track();
        let found = match v {
            Value::Number(n) => n.as_u64().and_then(|id| t.find(id)).map(|l| l.id),
            Value::String(s) => t.layers.iter().find(|l| l.name.eq_ignore_ascii_case(s.trim())).map(|l| l.id).or_else(|| s.trim().parse::<u64>().ok().and_then(|id| t.find(id)).map(|l| l.id)),
            _ => None,
        };
        found.ok_or_else(|| format!("layer {v} non trovato nella traccia aperta"))
    }

    fn layer_json(&self, l: &Layer, full: bool) -> Value {
        let local = self.beat - l.start;
        let mut j = json!({
            "id": l.id,
            "name": l.name,
            "kind": l.kind.label(),
            "start": bar_beat(l.start),
            "start_beat": l.start,
            "length_beats": l.length,
            "active_now": l.active_at(self.beat),
            "enabled": l.enabled,
            "muted": !l.render,
            "isolated": l.isolated,
            "locked": l.locked,
            "row": self.project.track().layers.iter().position(|x| x.id == l.id),
            "screens": self.layer_screens_json(l),
        });
        if full {
            let mut vals = serde_json::Map::new();
            for d in l.kind.fields() {
                let v = l.value(d.key, local);
                vals.insert(d.key.to_string(), json!({ "label": d.label, "value": field_json(l, d.key, &v), "animated": l.is_sequenced(d.key) }));
            }
            j["values"] = Value::Object(vals);
        }
        j
    }

    fn remote_cmd(&mut self, cmd: &str, a: &Value) -> Result<Value, String> {
        let spb = self.project.track().sec_per_beat();
        let num = |k: &str| a.get(k).and_then(|v| v.as_f64());
        let flag = |k: &str| a.get(k).and_then(|v| v.as_bool());
        match cmd {
            "status" => {
                let t = self.project.track();
                let sec = self.beat * spb;
                let tc = self.control.tc.now().map(|(s, run)| json!({ "timecode": crate::midi::tc_text(s, self.control.tc.fps), "running": run }));
                Ok(json!({
                    "show": self.project.name,
                    "track": { "index": self.project.current, "name": t.name, "bpm": t.bpm, "length_beats": t.length_beats },
                    "position": { "bar_beat": bar_beat(self.beat), "beat": self.beat, "seconds": (sec * 1000.0).round() / 1000.0, "timecode": timecode(sec, self.project.fps), "section": t.section_name(self.beat) },
                    "playing": self.playing,
                    "show_mode": self.show.is_some(),
                    "read_only": self.show.is_some(),
                    "view": if self.view_mode == crate::app::ViewMode::Stage { "Stage" } else { "Feed" },
                    "output_fps": (self.fps_shown * 10.0).round() / 10.0,
                    "target_fps": self.target_hz(),
                    "active_outputs": self.active_outputs,
                    "master_brightness": self.project.master_brightness,
                    "timecode_in": tc,
                    "drawing": if self.gpu.is_some() { "scheda video" } else { "processore" },
                }))
            }
            "tracks" => Ok(json!(self
                .project
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| json!({ "index": i, "name": t.name, "open": i == self.project.current, "bpm": t.bpm, "length_beats": t.length_beats, "layers": t.layers.len(), "follows_timecode": t.tc_follow, "playing_in_background": self.bg.get(&i).map(|p| p.playing).unwrap_or(false) }))
                .collect::<Vec<_>>())),
            "layers" => Ok(json!(self.project.track().layers.iter().map(|l| self.layer_json(l, false)).collect::<Vec<_>>())),
            "layer" => {
                let id = self.find_layer_id(a.get("layer"))?;
                let l = self.project.track().find(id).cloned().ok_or("layer non trovato")?;
                Ok(self.layer_json(&l, true))
            }
            "screens" => Ok(json!(self.project.stage.screens.iter().map(|s| self.screen_json(s)).collect::<Vec<_>>())),
            "outputs" => {
                let displays: Vec<Value> = self
                    .displays
                    .iter()
                    .map(|d| {
                        let feed = self.project.outputs.iter().find(|o| o.device == d.device).and_then(|o| self.project.feeds.iter().find(|f| f.id == o.feed)).map(|f| f.name.clone());
                        json!({ "device": d.device, "graphics_card": d.adapter, "monitor": d.monitor, "size": [d.width(), d.height()], "hz": d.hz, "primary": d.primary, "on": self.active_outputs.contains(&d.device), "shows": feed })
                    })
                    .collect();
                let feeds: Vec<Value> = self.project.feeds.iter().map(|f| json!({ "id": f.id, "name": f.name, "resolution": f.resolution, "ndi": f.ndi, "regions": f.regions.len() })).collect();
                Ok(json!({ "displays": displays, "virtual_outputs": feeds }))
            }
            "fields" => {
                let kinds: Vec<ModuleKind> = match a.get("kind").and_then(|k| k.as_str()) {
                    Some(k) => ModuleKind::ALL.iter().copied().filter(|m| m.label().eq_ignore_ascii_case(k)).collect(),
                    None => ModuleKind::ALL.to_vec(),
                };
                Ok(json!(kinds
                    .iter()
                    .map(|k| json!({ "kind": k.label(), "fields": k.fields().iter().map(|d| {
                        let what = match d.kind {
                            Kind::Float { min, max, .. } => json!({ "type": "number", "min": min, "max": max }),
                            Kind::Int { min, max } => json!({ "type": "integer", "min": min, "max": max }),
                            Kind::Choice(o) => json!({ "type": "choice", "options": o }),
                            Kind::Colour => json!({ "type": "colour [r,g,b,a] 0..1" }),
                            Kind::Vec2 { .. } => json!({ "type": "[x,y]" }),
                            Kind::Media => json!({ "type": "file path or clip:<name>" }),
                            Kind::AudioFile => json!({ "type": "audio file path" }),
                            Kind::LiveDevice => json!({ "type": "live input device name (capture card, camera)" }),
                        };
                        json!({ "key": d.key, "label": d.label, "group": d.group, "value": what })
                    }).collect::<Vec<_>>() }))
                    .collect::<Vec<_>>()))
            }
            // ---- changes (refused in show mode)
            "play" => {
                self.cmd_play();
                Ok(json!("play"))
            }
            "stop" => {
                self.cmd_stop();
                Ok(json!("stop"))
            }
            "next_section" => {
                self.cmd_next_section();
                Ok(json!(bar_beat(self.beat)))
            }
            "prev_section" => {
                self.cmd_prev_section();
                Ok(json!(bar_beat(self.beat)))
            }
            "goto" => {
                let beat = if let Some(b) = num("beat") {
                    b
                } else if let Some(s) = num("seconds") {
                    s / spb
                } else if let Some(t) = a.get("timecode").and_then(|v| v.as_str()) {
                    crate::midi::parse_tc(t, self.project.fps).ok_or("timecode non valido (HH:MM:SS:FF)")? / spb
                } else if let Some(b) = a.get("bar").and_then(|v| v.as_str()) {
                    // "bar.beat" as shown in the timeline, counted from 1
                    let p: Vec<f64> = b.split('.').filter_map(|x| x.parse().ok()).collect();
                    let bar = p.first().copied().unwrap_or(1.0).max(1.0);
                    let bt = p.get(1).copied().unwrap_or(1.0).max(1.0);
                    (bar - 1.0) * BEATS_PER_BAR + (bt - 1.0)
                } else {
                    return Err("indica beat, seconds, timecode o bar".into());
                };
                self.jump(beat.clamp(0.0, self.project.track().length_beats));
                Ok(json!(bar_beat(self.beat)))
            }
            "select_track" => {
                let i = match a.get("track") {
                    Some(Value::Number(n)) => n.as_u64().map(|v| v as usize),
                    Some(Value::String(s)) => self.project.tracks.iter().position(|t| t.name.eq_ignore_ascii_case(s.trim())),
                    _ => None,
                }
                .filter(|i| *i < self.project.tracks.len())
                .ok_or("traccia non trovata")?;
                self.select_track(i);
                Ok(json!(self.project.track().name))
            }
            "set_layer" => {
                let id = self.find_layer_id(a.get("layer"))?;
                let key = a.get("key").and_then(|k| k.as_str()).ok_or("manca \"key\" (vedi lo strumento fields)")?.to_string();
                let v = a.get("value").ok_or("manca \"value\"")?;
                let beat = self.beat;
                let l = self.project.track_mut().find_mut(id).ok_or("layer non trovato")?;
                let d = l.kind.def(&key).ok_or_else(|| format!("il layer {} non ha il valore «{key}»", l.kind.label()))?;
                let fv = parse_value(d.kind, v)?;
                let local = beat - l.start;
                l.set_value(&key, fv, local);
                let l = l.clone();
                Ok(self.layer_json(&l, false))
            }
            "layer_flags" => {
                let id = self.find_layer_id(a.get("layer"))?;
                let (m, i, e) = (flag("muted"), flag("isolated"), flag("enabled"));
                let l = self.project.track_mut().find_mut(id).ok_or("layer non trovato")?;
                if let Some(m) = m {
                    l.render = !m;
                }
                if let Some(i) = i {
                    l.isolated = i;
                }
                if let Some(e) = e {
                    l.enabled = e;
                }
                let l = l.clone();
                Ok(self.layer_json(&l, false))
            }
            "files" => crate::remote_files::list(a),
            "add_files" => {
                let files = crate::remote_files::gather(a)?;
                let beat = num("start_beat").unwrap_or(self.beat).max(0.0);
                let row = num("row").map(|r| r.max(0.0) as usize).unwrap_or(0);
                let n = files.len();
                let before: Vec<u64> = self.project.track().layers.iter().map(|l| l.id).collect();
                self.import_files(files, Some((beat, row)));
                let mut added: Vec<u64> = self.project.track().layers.iter().map(|l| l.id).filter(|id| !before.contains(id)).collect();
                // the order they were loaded in (top to bottom = file order)
                added.sort_by_key(|id| self.project.track().layers.iter().position(|l| l.id == *id));
                // "sequence": one after the other in time instead of all starting together
                if a.get("layout").and_then(|l| l.as_str()).map(|l| l.eq_ignore_ascii_case("sequence")).unwrap_or(false) {
                    let mut t = added.first().and_then(|id| self.project.track().find(*id)).map(|l| l.start).unwrap_or(beat);
                    for id in &added {
                        if let Some(l) = self.project.track_mut().find_mut(*id) {
                            l.start = t;
                            t += l.length;
                        }
                    }
                }
                let layers: Vec<Value> = added.iter().filter_map(|id| self.project.track().find(*id).cloned()).map(|l| json!({ "id": l.id, "name": l.name, "kind": l.kind.label(), "start_beat": l.start, "length_beats": l.length })).collect();
                if layers.is_empty() && n == 1 {
                    // one file let go over a layer of its kind replaces that layer's file
                    return Ok(json!({ "status": self.status }));
                }
                Ok(json!({ "added": layers.len(), "layers": layers, "status": self.status }))
            }
            "add_layer" => {
                let beat = num("start_beat").unwrap_or(self.beat).max(0.0);
                let row = num("row").map(|r| r.max(0.0) as usize).unwrap_or(0);
                if let Some(f) = a.get("file").and_then(|f| f.as_str()) {
                    if !std::path::Path::new(f).is_file() {
                        return Err(format!("file non trovato: {f}"));
                    }
                    self.import_files(vec![std::path::PathBuf::from(f)], Some((beat, row)));
                } else {
                    let k = a.get("kind").and_then(|k| k.as_str()).unwrap_or("Video");
                    let kind = ModuleKind::ALL.iter().copied().find(|m| m.label().eq_ignore_ascii_case(k)).ok_or_else(|| format!("tipo sconosciuto; tipi: {}", ModuleKind::ALL.iter().map(|m| m.label()).collect::<Vec<_>>().join(", ")))?;
                    self.add_layer_at(kind, beat, row);
                }
                let id = self.selected.first().copied().ok_or_else(|| self.status.clone())?;
                let l = self.project.track().find(id).cloned().ok_or("layer non creato")?;
                Ok(self.layer_json(&l, false))
            }
            "delete_layer" => {
                let id = self.find_layer_id(a.get("layer"))?;
                self.project.track_mut().layers.retain(|l| l.id != id);
                self.selected.retain(|s| *s != id);
                self.editors.retain(|s| *s != id);
                Ok(json!("eliminato"))
            }
            "master" => {
                self.project.master_brightness = num("value").ok_or("manca \"value\" 0..1")?.clamp(0.0, 1.0) as f32;
                Ok(json!(self.project.master_brightness))
            }
            "screen_fade" => {
                let v = num("value").ok_or("manca \"value\" 0..1")?.clamp(0.0, 1.0) as f32;
                let key = a.get("screen").ok_or("manca \"screen\" (id o nome)")?;
                let s = self
                    .project
                    .stage
                    .screens
                    .iter_mut()
                    .find(|s| match key {
                        Value::Number(n) => n.as_u64() == Some(s.id as u64),
                        Value::String(t) => s.name.eq_ignore_ascii_case(t.trim()),
                        _ => false,
                    })
                    .ok_or("schermo non trovato")?;
                s.master_fade = v;
                Ok(json!({ "screen": s.name, "master_fade": v }))
            }
            "output" => {
                let dev = a.get("device").and_then(|d| d.as_str()).ok_or("manca \"device\" (vedi outputs)")?.to_string();
                let on = flag("on").ok_or("manca \"on\" true/false")?;
                if !self.displays.iter().any(|d| d.device == dev) {
                    return Err(format!("display {dev} non collegato"));
                }
                if on {
                    self.mapping_mut_pub(&dev);
                    if !self.active_outputs.contains(&dev) {
                        self.active_outputs.push(dev.clone());
                    }
                } else {
                    self.active_outputs.retain(|d| d != &dev);
                }
                Ok(json!({ "device": dev, "on": on }))
            }
            "ndi" => {
                let on = flag("on").ok_or("manca \"on\" true/false")?;
                let key = a.get("output").ok_or("manca \"output\" (id o nome dell'uscita)")?;
                let f = self
                    .project
                    .feeds
                    .iter_mut()
                    .find(|f| match key {
                        Value::Number(n) => n.as_u64() == Some(f.id as u64),
                        Value::String(t) => f.name.eq_ignore_ascii_case(t.trim()),
                        _ => false,
                    })
                    .ok_or("uscita non trovata")?;
                f.ndi = on;
                Ok(json!({ "output": f.name, "ndi": on }))
            }
            "save" => {
                self.save(false);
                Ok(json!(self.status))
            }
            _ => self.remote_edit(cmd, a).unwrap_or_else(|| Err(format!("comando sconosciuto: {cmd}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn show_mode_lets_only_reading_through() {
        for c in ["status", "layers", "screens", "screenshot", "files"] {
            assert!(super::is_read(c), "{c} dovrebbe essere di lettura");
        }
        for c in ["play", "add_layer", "add_files", "delete_layer", "set_layer", "open_show"] {
            assert!(!super::is_read(c), "{c} cambia qualcosa: non va permesso in Show mode");
        }
    }
}
