//! Several tracks at once: besides the track being edited in the timeline, any other track
//! can play, pause, stop and skip on its own; every playing or paused track is shown on the
//! screens, the edited one on top.

use crate::app::{App, PlayMode};
use crate::model::*;
use eframe::egui;
use egui::{Color32, RichText};

/// The playhead of a track that runs in the background (not the one in the timeline).
#[derive(Clone, Copy)]
pub struct Player {
    pub beat: f64,
    pub playing: bool,
    pub jumped: bool,
}

impl App {
    /// Move every background track forward, following its sections' end behaviour.
    pub fn advance_bg(&mut self, dt: f64) {
        let n = self.project.tracks.len();
        let cur = self.project.current;
        self.bg.retain(|k, _| *k < n && *k != cur);
        for (k, p) in self.bg.iter_mut() {
            if !p.playing {
                continue;
            }
            let t = &self.project.tracks[*k];
            let (nb, playing, jumped) = t.advance_play(p.beat, dt * t.bpm / 60.0);
            p.beat = nb;
            p.playing = playing;
            p.jumped |= jumped;
        }
    }

    /// Make track `i` the one in the timeline. The previous one keeps playing in the
    /// background if it was playing; the new one continues from where it was.
    pub fn select_track(&mut self, i: usize) {
        if i >= self.project.tracks.len() || i == self.project.current {
            return;
        }
        let old = self.project.current;
        if self.playing {
            self.bg.insert(old, Player { beat: self.beat, playing: true, jumped: false });
        }
        self.project.current = i;
        match self.bg.remove(&i) {
            Some(p) => {
                self.beat = p.beat;
                self.playing = p.playing;
            }
            None => {
                self.beat = 0.0;
                self.playing = false;
            }
        }
        self.play_mode = PlayMode::Play;
        self.jumped = true;
        self.selected.clear();
        self.editors.clear();
    }

    /// Move a track to another place in the list (the list's order is the order on the
    /// screens), keeping the open track and the background playheads with their tracks.
    pub fn move_track(&mut self, from: usize, to: usize) {
        let n = self.project.tracks.len();
        if from >= n || to >= n || from == to {
            return;
        }
        let t = self.project.tracks.remove(from);
        self.project.tracks.insert(to, t);
        let map = |i: usize| -> usize {
            if i == from {
                to
            } else if from < to && i > from && i <= to {
                i - 1
            } else if from > to && i >= to && i < from {
                i + 1
            } else {
                i
            }
        };
        self.project.current = map(self.project.current);
        self.bg = std::mem::take(&mut self.bg).into_iter().map(|(k, v)| (map(k), v)).collect();
    }

    /// Track list: play / pause / stop / skip for each track, several at once.
    pub fn track_window(&mut self, ctx: &egui::Context) {
        if !self.show_tracks {
            return;
        }
        let mut open = true;
        let mut edit: Option<usize> = None;
        let fps = self.project.fps;
        let wid = egui::Id::new("tracks_window");
        let w = egui::Window::new("Lista tracce").id(wid).open(&mut open).default_width(640.0).default_pos(egui::pos2(260.0, 140.0));
        let w = self.panels.place(wid, w);
        let shown = w.show(ctx, |ui| {
            ui.label(
                RichText::new("Più tracce possono suonare insieme: quelle in riproduzione o in pausa si vedono sugli schermi, nell'ordine della lista (la prima sta sopra le altre). Trascina ☰ per cambiare l'ordine.")
                    .small()
                    .weak(),
            );
            ui.separator();
            let mut rows: Vec<(usize, f32, f32)> = vec![];
            egui::Grid::new("tracklist").num_columns(8).striped(true).spacing([10.0, 6.0]).show(ui, |ui| {
                for h in ["", "Traccia", "Opacità", "Stato", "Posizione", "", "", ""] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for i in 0..self.project.tracks.len() {
                    // drag handle
                    let grab = ui.add(egui::Label::new(RichText::new("☰").size(16.0).color(if self.track_drag == Some(i) { Color32::from_rgb(255, 170, 70) } else { Color32::from_gray(150) })).sense(egui::Sense::drag()));
                    let grab = grab.on_hover_text("Trascina per spostare la traccia");
                    if grab.hovered() || grab.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                    }
                    if grab.drag_started() {
                        self.track_drag = Some(i);
                    }
                    rows.push((i, grab.rect.top() - 3.0, grab.rect.bottom() + 3.0));
                    let is_cur = i == self.project.current;
                    let (beat, playing, active) = if is_cur {
                        (self.beat, self.playing, true)
                    } else {
                        match self.bg.get(&i) {
                            Some(p) => (p.beat, p.playing, true),
                            None => (0.0, false, false),
                        }
                    };
                    let t = &self.project.tracks[i];
                    let name = if is_cur { RichText::new(format!("{}  (timeline)", t.name)).strong().color(Color32::from_rgb(255, 180, 90)) } else { RichText::new(&t.name) };
                    ui.label(name);
                    let mut op = t.opacity;
                    if ui.add(crate::fields::slider(&mut op, 0.0..=1.0).max_decimals(2)).on_hover_text("Quanto si vede tutta la traccia sopra quelle sotto").changed() {
                        self.project.tracks[i].opacity = op;
                    }
                    let t = &self.project.tracks[i];
                    let (st, col) = if playing {
                        ("in riproduzione", Color32::from_rgb(120, 220, 120))
                    } else if active && (is_cur || beat > 0.0) {
                        ("in pausa", Color32::from_rgb(230, 200, 90))
                    } else {
                        ("ferma", Color32::from_gray(140))
                    };
                    ui.label(RichText::new(st).color(col));
                    let spb = t.sec_per_beat();
                    let sec_name = t.section_name(beat);
                    ui.label(
                        RichText::new(format!("{}  {} / {}  {}", bar_beat(beat), timecode(beat * spb, fps), timecode(t.length_beats * spb, fps), sec_name))
                            .monospace()
                            .small(),
                    );
                    // progress
                    let frac = (beat / t.length_beats.max(1e-6)).clamp(0.0, 1.0) as f32;
                    ui.add(egui::ProgressBar::new(frac).desired_width(110.0));
                    let next = t.next_section_start(beat);
                    let len = t.length_beats;
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new("▶").selected(playing)).on_hover_text("Play").clicked() {
                            if is_cur {
                                self.cmd_play();
                            } else {
                                let b = if beat >= len - 1e-6 { 0.0 } else { beat };
                                self.bg.insert(i, crate::tracks::Player { beat: b, playing: true, jumped: true });
                            }
                        }
                        if ui.button("Pausa").on_hover_text("Ferma tenendo la posizione: resta sugli schermi").clicked() {
                            if is_cur {
                                self.cmd_stop();
                            } else if let Some(p) = self.bg.get_mut(&i) {
                                p.playing = false;
                            }
                        }
                        if ui.button("⏹").on_hover_text("Stop: torna all'inizio e (se non è nella timeline) sparisce dagli schermi").clicked() {
                            if is_cur {
                                self.cmd_stop();
                                self.jump(0.0);
                            } else {
                                self.bg.remove(&i);
                            }
                        }
                        if ui.button("⏩").on_hover_text("Salta alla sezione successiva").clicked() {
                            if is_cur {
                                self.cmd_next_section();
                            } else {
                                let e = self.bg.entry(i).or_insert(crate::tracks::Player { beat: 0.0, playing: false, jumped: true });
                                e.beat = next.min(len);
                                e.jumped = true;
                            }
                        }
                    });
                    if !is_cur && ui.button("Apri nella timeline").clicked() {
                        edit = Some(i);
                    }
                    if is_cur {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
            // dragging a track: a line where it will go; let go to move it there
            if let Some(from) = self.track_drag {
                let y = ui.input(|i| i.pointer.interact_pos().map(|p| p.y));
                let target = y.map(|y| rows.iter().filter(|r| y > (r.1 + r.2) * 0.5).count()).unwrap_or(from);
                if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
                    let line_y = if target < rows.len() { rows[target].1 } else { last.2 };
                    let x0 = ui.min_rect().left();
                    let x1 = ui.min_rect().right();
                    ui.painter().line_segment([egui::pos2(x0, line_y), egui::pos2(x1, line_y)], egui::Stroke::new(2.0_f32, Color32::from_rgb(255, 170, 70)));
                    let _ = first;
                }
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.track_drag = None;
                    // `target` counts rows above the pointer: the new index, adjusted for the gap
                    let to = if target > from { target - 1 } else { target };
                    self.move_track(from, to.min(self.project.tracks.len().saturating_sub(1)));
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Ferma tutte").clicked() {
                    self.bg.clear();
                    self.cmd_stop();
                }
                let n_active = self.bg.len() + 1;
                ui.label(RichText::new(format!("{n_active} tracce sugli schermi")).weak());
            });
        });
        if let Some(r) = shown {
            self.panels.track(ctx, wid, r.response.rect);
            self.panels.lock_button(ctx, wid, r.response.rect, true);
        }
        if let Some(i) = edit {
            self.select_track(i);
        }
        self.show_tracks = open;
    }
}
