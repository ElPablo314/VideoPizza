//! External control: tracks that follow SMPTE timecode (MTC from MIDI, LTC from a sound input)
//! and MIDI controls (CC and notes) linked to values, with MIDI learn. The settings live in
//! the side bar.

use crate::app::App;
use crate::fields::{FieldValue, Kind};
use crate::midi::{self, TcSource};
use crate::model::*;
use eframe::egui;
use egui::{Color32, RichText};

/// State of the external control (not saved with the show).
#[derive(Default)]
pub struct Control {
    pub midi: Option<midi::MidiIn>,
    midi_tried: String,
    pub ltc: Option<midi::LtcIn>,
    ltc_tried: String,
    pub tc: midi::Timecode,
    pub error: Option<String>,
    pub ports: Vec<String>,
    pub audio_ins: Vec<String>,
    listed: bool,
    /// Waiting for a control to link to this target.
    pub learn: Option<MidiTarget>,
    pub last_msg: String,
    /// Last value of each CC (to see a button press).
    cc_prev: std::collections::HashMap<(u8, u8), u8>,
    /// Target being chosen for a new link: 0 master, 1 play/stop, 2 stop, 3 start, 4 next, 5 previous, 6 layer setting, 7 screen fade.
    pick: usize,
    pick_layer: u64,
    pick_key: String,
    pick_screen: u32,
    tc_edit: String,
    tc_was_running: bool,
}

const TARGET_KINDS: &[&str] = &["Luminosità generale", "Play / Stop", "Stop", "Torna all'inizio", "Sezione successiva", "Sezione precedente", "Valore di un layer", "Master fade di uno schermo"];

impl App {
    /// Every frame: keep the inputs connected, read MIDI and timecode, move the tracks.
    pub fn control_frame(&mut self) {
        if self.screenshot.is_some() {
            return;
        }
        if !self.control.listed {
            self.control.listed = true;
            self.control.ports = midi::ports();
            self.control.audio_ins = midi::audio_inputs();
        }
        // connect the chosen MIDI port (once per choice, so a missing one isn't retried forever)
        let want = self.project.midi_port.clone();
        if want != self.control.midi_tried {
            self.control.midi_tried = want.clone();
            self.control.midi = None;
            if !want.is_empty() {
                match midi::MidiIn::open(&want) {
                    Ok(m) => self.control.midi = Some(m),
                    Err(e) => self.control.error = Some(format!("MIDI: {e}")),
                }
            }
        }
        let want = if self.project.tc_source == TcSource::Ltc { self.project.ltc_device.clone() } else { String::new() };
        if want != self.control.ltc_tried {
            self.control.ltc_tried = want.clone();
            self.control.ltc = None;
            if !want.is_empty() {
                match midi::LtcIn::open(&want) {
                    Ok(l) => self.control.ltc = Some(l),
                    Err(e) => self.control.error = Some(format!("LTC: {e}")),
                }
            }
        }
        let msgs = self.control.midi.as_ref().map(|m| m.poll()).unwrap_or_default();
        for msg in msgs {
            if self.project.tc_source == TcSource::Mtc && self.control.tc.feed_mtc(&msg) {
                continue;
            }
            if let Some((note, ch, num, val)) = midi::control(&msg) {
                self.control.last_msg = format!("{} {num} · canale {ch} · valore {val}", if note { "Nota" } else { "CC" });
                self.midi_control(note, ch, num, val);
            }
        }
        if let Some(l) = &self.control.ltc {
            l.poll(&mut self.control.tc);
        }
        self.follow_timecode();
    }

    /// Tracks set to follow the timecode play where it says, and stop when it stops.
    fn follow_timecode(&mut self) {
        if self.project.tc_source == TcSource::None {
            return;
        }
        let Some((sec, running)) = self.control.tc.now() else { return };
        let signal = self.control.tc.signal();
        let fps = self.control.tc.fps.max(1.0);
        let cur = self.project.current.min(self.project.tracks.len() - 1);
        for ti in 0..self.project.tracks.len() {
            let t = &self.project.tracks[ti];
            if !t.tc_follow {
                continue;
            }
            let spb = t.sec_per_beat();
            let rel = sec - t.tc_start;
            let inside = rel >= 0.0 && rel / spb <= t.length_beats;
            let target = (rel / spb).clamp(0.0, t.length_beats);
            let play = running && signal && inside;
            // one frame of slack, so the track plays smoothly between timecode messages
            let slack = 1.0 / fps / spb;
            if ti == cur {
                if (self.beat - target).abs() > slack * 1.5 || !play {
                    if (self.beat - target).abs() > 1e-6 {
                        self.jump(target);
                    }
                }
                if self.playing != play {
                    if play {
                        self.playing = true;
                    } else {
                        self.cmd_stop();
                        self.beat = target;
                    }
                }
            } else {
                let p = self.bg.entry(ti).or_insert(crate::tracks::Player { beat: target, playing: play, jumped: true });
                if (p.beat - target).abs() > slack * 1.5 || !play {
                    p.beat = target;
                    p.jumped = true;
                }
                p.playing = play;
            }
        }
        self.control.tc_was_running = running;
    }

    /// A MIDI control moved: learn it, or drive what it is linked to.
    pub(crate) fn midi_control(&mut self, note: bool, ch: u8, num: u8, val: u8) {
        if let Some(target) = self.control.learn.take() {
            self.project.midi_maps.retain(|m| !(m.note == note && m.channel == ch && m.number == num));
            self.project.midi_maps.push(MidiMap { note, channel: ch, number: num, target });
            self.status = format!("MIDI collegato: {} {num} canale {ch}", if note { "nota" } else { "CC" });
            return;
        }
        let prev = self.control.cc_prev.insert((ch, num), val).unwrap_or(0);
        // a press: note on, or a CC going from below half to above
        let pressed = if note { val > 0 } else { val >= 64 && prev < 64 };
        let v = val as f32 / 127.0;
        let maps: Vec<MidiTarget> = self.project.midi_maps.iter().filter(|m| m.note == note && m.channel == ch && m.number == num).map(|m| m.target.clone()).collect();
        for t in maps {
            match t {
                MidiTarget::Master => self.project.master_brightness = v,
                MidiTarget::PlayStop if pressed => {
                    if self.playing {
                        self.cmd_stop()
                    } else {
                        self.cmd_play()
                    }
                }
                MidiTarget::Stop if pressed => self.cmd_stop(),
                MidiTarget::Home if pressed => self.jump(0.0),
                MidiTarget::NextSection if pressed => self.cmd_next_section(),
                MidiTarget::PrevSection if pressed => self.cmd_prev_section(),
                MidiTarget::LayerField(id, key) => {
                    for tr in self.project.tracks.iter_mut() {
                        if let Some(l) = tr.find_mut(id) {
                            if let Some(d) = l.kind.def(&key) {
                                let nv = match d.kind {
                                    Kind::Float { min, max, .. } => Some(FieldValue::F(min + (max - min) * v)),
                                    Kind::Int { min, max } => Some(FieldValue::F((min as f32 + (max - min) as f32 * v).round())),
                                    Kind::Choice(opts) => Some(FieldValue::I(((opts.len().max(1) - 1) as f32 * v).round() as usize)),
                                    _ => None,
                                };
                                if let Some(nv) = nv {
                                    l.params.insert(key.clone(), nv);
                                }
                            }
                        }
                    }
                }
                MidiTarget::ScreenFade(id) => {
                    if let Some(s) = self.project.stage.screens.iter_mut().find(|s| s.id == id) {
                        s.master_fade = v;
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn target_name_pub(&self, t: &MidiTarget) -> String {
        self.target_name(t)
    }

    fn target_name(&self, t: &MidiTarget) -> String {
        match t {
            MidiTarget::Master => "Luminosità generale".into(),
            MidiTarget::PlayStop => "Play / Stop".into(),
            MidiTarget::Stop => "Stop".into(),
            MidiTarget::Home => "Torna all'inizio".into(),
            MidiTarget::NextSection => "Sezione successiva".into(),
            MidiTarget::PrevSection => "Sezione precedente".into(),
            MidiTarget::LayerField(id, key) => {
                let l = self.project.tracks.iter().find_map(|t| t.find(*id));
                match l {
                    Some(l) => format!("{} › {}", l.name, l.kind.def(key).map(|d| d.label).unwrap_or(key)),
                    None => format!("(layer eliminato) › {key}"),
                }
            }
            MidiTarget::ScreenFade(id) => {
                let n = self.project.stage.screens.iter().find(|s| s.id == *id).map(|s| s.name.clone()).unwrap_or_else(|| "?".into());
                format!("Master fade › {n}")
            }
        }
    }

    /// Side bar: SMPTE timecode.
    pub fn timecode_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Timecode SMPTE").strong());
        egui::Grid::new("tc_grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label("Sorgente");
            let names = ["Nessuna", "MTC (MIDI)", "LTC (ingresso audio)"];
            let cur = match self.project.tc_source {
                TcSource::None => 0,
                TcSource::Mtc => 1,
                TcSource::Ltc => 2,
            };
            egui::ComboBox::from_id_salt("tc_src").selected_text(names[cur]).width(170.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.project.tc_source, TcSource::None, names[0]);
                ui.selectable_value(&mut self.project.tc_source, TcSource::Mtc, names[1]);
                ui.selectable_value(&mut self.project.tc_source, TcSource::Ltc, names[2]);
            });
            ui.end_row();
            match self.project.tc_source {
                TcSource::Mtc => {
                    ui.label("Porta MIDI");
                    self.midi_port_combo(ui, "tc_port");
                    ui.end_row();
                }
                TcSource::Ltc => {
                    ui.label("Ingresso audio");
                    let cur = if self.project.ltc_device.is_empty() { "(scegli)".to_string() } else { self.project.ltc_device.clone() };
                    egui::ComboBox::from_id_salt("ltc_dev").selected_text(cur).width(170.0).show_ui(ui, |ui| {
                        for d in self.control.audio_ins.clone() {
                            ui.selectable_value(&mut self.project.ltc_device, d.clone(), d);
                        }
                        if self.control.audio_ins.is_empty() {
                            ui.label("Nessun ingresso audio");
                        }
                    });
                    ui.end_row();
                }
                TcSource::None => {}
            }
            if self.project.tc_source != TcSource::None {
                ui.label("Ricevuto");
                let txt = match self.control.tc.now() {
                    Some((sec, running)) if self.control.tc.signal() => {
                        let fps = self.control.tc.fps;
                        RichText::new(format!("{}  {} fps  {}", midi::tc_text(sec, fps), fps, if running { "▶ in corsa" } else { "⏸ fermo" }))
                            .monospace()
                            .color(if running { Color32::from_rgb(120, 220, 120) } else { Color32::from_rgb(230, 200, 90) })
                    }
                    _ => RichText::new("nessun segnale").weak(),
                };
                ui.label(txt);
                ui.end_row();
            }
        });
        // the open track
        let fps = if self.control.tc.fps > 0.0 { self.control.tc.fps } else { self.project.fps };
        let now_tc = self.control.tc.now().map(|(s, _)| s);
        let t = self.project.track_mut();
        ui.checkbox(&mut t.tc_follow, "La traccia aperta segue il timecode").on_hover_text("Con il timecode in corsa la traccia va in play nel punto indicato; quando si ferma, si ferma");
        ui.horizontal(|ui| {
            ui.label("Inizio traccia al timecode");
            let shown = midi::tc_text(t.tc_start, fps);
            if self.control.tc_edit.is_empty() || !ui.memory(|m| m.has_focus(egui::Id::new("tc_start_edit"))) {
                self.control.tc_edit = shown;
            }
            let r = ui.add(egui::TextEdit::singleline(&mut self.control.tc_edit).id(egui::Id::new("tc_start_edit")).desired_width(96.0).font(egui::TextStyle::Monospace));
            if r.lost_focus() {
                if let Some(v) = midi::parse_tc(&self.control.tc_edit, fps) {
                    t.tc_start = v;
                }
            }
            if let Some(s) = now_tc {
                if ui.small_button("ora").on_hover_text("Usa il timecode ricevuto adesso").clicked() {
                    t.tc_start = s;
                }
            }
        });
    }

    fn midi_port_combo(&mut self, ui: &mut egui::Ui, salt: &str) {
        let cur = if self.project.midi_port.is_empty() { "(nessuna)".to_string() } else { self.project.midi_port.clone() };
        egui::ComboBox::from_id_salt(salt).selected_text(cur).width(170.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut self.project.midi_port, String::new(), "(nessuna)");
            for p in self.control.ports.clone() {
                ui.selectable_value(&mut self.project.midi_port, p.clone(), p);
            }
            if self.control.ports.is_empty() {
                ui.label(RichText::new("Nessun ingresso MIDI collegato").weak());
            }
            if ui.button("Aggiorna elenco").clicked() {
                self.control.ports = midi::ports();
                self.control.audio_ins = midi::audio_inputs();
                // try the chosen port again
                self.control.midi_tried = "\u{0}".into();
            }
        });
    }

    /// Side bar: MIDI controls linked to values.
    pub fn midi_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Controllo MIDI").strong());
        ui.horizontal(|ui| {
            ui.label("Ingresso");
            self.midi_port_combo(ui, "midi_port");
        });
        let ok = self.control.midi.is_some();
        let state = if self.project.midi_port.is_empty() {
            RichText::new("scegli una porta MIDI").weak()
        } else if ok {
            RichText::new(if self.control.last_msg.is_empty() { "collegato".to_string() } else { format!("ultimo: {}", self.control.last_msg) }).small().color(Color32::from_rgb(120, 220, 120))
        } else {
            RichText::new(self.control.error.clone().unwrap_or_else(|| "non collegato".into())).small().color(Color32::from_rgb(240, 110, 100))
        };
        ui.label(state);
        // the links
        let mut remove = None;
        for (i, m) in self.project.midi_maps.iter().enumerate() {
            let name = self.target_name(&m.target);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} {} ch{}", if m.note { "Nota" } else { "CC" }, m.number, m.channel)).monospace().small());
                ui.label("→");
                ui.label(name);
                if ui.small_button("×").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.project.midi_maps.remove(i);
        }
        // a new link: choose what, then move a control
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("midi_pick").selected_text(TARGET_KINDS[self.control.pick]).width(170.0).show_ui(ui, |ui| {
                for (i, n) in TARGET_KINDS.iter().enumerate() {
                    ui.selectable_value(&mut self.control.pick, i, *n);
                }
            });
        });
        if self.control.pick == 6 {
            let layers: Vec<(u64, String, ModuleKind)> = self.project.track().layers.iter().map(|l| (l.id, l.name.clone(), l.kind)).collect();
            if !layers.iter().any(|l| l.0 == self.control.pick_layer) {
                self.control.pick_layer = self.selected.first().copied().or(layers.first().map(|l| l.0)).unwrap_or(0);
            }
            let cur = layers.iter().find(|l| l.0 == self.control.pick_layer).cloned();
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("midi_layer").selected_text(cur.as_ref().map(|l| l.1.clone()).unwrap_or_default()).width(120.0).show_ui(ui, |ui| {
                    for (id, n, _) in &layers {
                        ui.selectable_value(&mut self.control.pick_layer, *id, n);
                    }
                });
                if let Some((_, _, kind)) = cur {
                    let fields: Vec<(&str, &str)> = kind.fields().iter().filter(|d| matches!(d.kind, Kind::Float { .. } | Kind::Int { .. } | Kind::Choice(_))).map(|d| (d.key, d.label)).collect();
                    if !fields.iter().any(|f| f.0 == self.control.pick_key) {
                        self.control.pick_key = fields.iter().find(|f| f.0 == "opacity").or(fields.first()).map(|f| f.0.to_string()).unwrap_or_default();
                    }
                    let lab = fields.iter().find(|f| f.0 == self.control.pick_key).map(|f| f.1).unwrap_or("");
                    egui::ComboBox::from_id_salt("midi_key").selected_text(lab).width(120.0).show_ui(ui, |ui| {
                        for (k, l) in &fields {
                            ui.selectable_value(&mut self.control.pick_key, k.to_string(), *l);
                        }
                    });
                }
            });
        }
        if self.control.pick == 7 {
            let screens: Vec<(u32, String)> = self.project.stage.screens.iter().map(|s| (s.id, s.name.clone())).collect();
            if !screens.iter().any(|s| s.0 == self.control.pick_screen) {
                self.control.pick_screen = screens.first().map(|s| s.0).unwrap_or(0);
            }
            let cur = screens.iter().find(|s| s.0 == self.control.pick_screen).map(|s| s.1.clone()).unwrap_or_default();
            egui::ComboBox::from_id_salt("midi_screen").selected_text(cur).width(170.0).show_ui(ui, |ui| {
                for (id, n) in &screens {
                    ui.selectable_value(&mut self.control.pick_screen, *id, n);
                }
            });
        }
        ui.horizontal(|ui| {
            if self.control.learn.is_some() {
                ui.label(RichText::new("Muovi un controllo MIDI…").color(Color32::from_rgb(255, 170, 70)));
                if ui.small_button("Annulla").clicked() {
                    self.control.learn = None;
                }
            } else if ui.add_enabled(ok, egui::Button::new("Impara (muovi un controllo)")).on_hover_text("Premi, poi muovi la manopola o il tasto MIDI da collegare").clicked() {
                let t = match self.control.pick {
                    0 => Some(MidiTarget::Master),
                    1 => Some(MidiTarget::PlayStop),
                    2 => Some(MidiTarget::Stop),
                    3 => Some(MidiTarget::Home),
                    4 => Some(MidiTarget::NextSection),
                    5 => Some(MidiTarget::PrevSection),
                    6 if self.control.pick_layer != 0 && !self.control.pick_key.is_empty() => Some(MidiTarget::LayerField(self.control.pick_layer, self.control.pick_key.clone())),
                    7 if self.control.pick_screen != 0 => Some(MidiTarget::ScreenFade(self.control.pick_screen)),
                    _ => None,
                };
                self.control.learn = t;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn control_messages() {
        assert_eq!(crate::midi::control(&[0xB0, 7, 100]), Some((false, 1, 7, 100)));
        assert_eq!(crate::midi::control(&[0x93, 60, 90]), Some((true, 4, 60, 90)));
        assert_eq!(crate::midi::control(&[0x83, 60, 40]), Some((true, 4, 60, 0)));
        assert_eq!(crate::midi::control(&[0xF8]), None);
    }
}
