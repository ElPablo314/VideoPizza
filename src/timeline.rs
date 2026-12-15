//! The track widget: transport buttons, time readout, ruler with cues and the layer rows.

use crate::app::{App, MoveTo, PlayMode};
use crate::model::*;
use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

pub const RULER_H: f32 = 30.0;
pub const ROW_H: f32 = 22.0;
pub const NAME_W: f32 = 190.0;
const EDGE: f32 = 6.0;
const MIN_LEN: f64 = 0.25;

#[derive(Clone, Copy, PartialEq)]
pub enum DragKind {
    Move,
    Left,
    Right,
    Scrub,
    Marquee,
    /// Moving a cue / section label on the ruler (orig holds its index and beat).
    Cue,
}

pub struct Drag {
    pub kind: DragKind,
    pub origin: Pos2,
    pub cur: Pos2,
    pub orig: Vec<(u64, f64, f64)>,
}

pub struct TimelineState {
    /// Right-click on the ruler: the beat there and the cue under the mouse, if any.
    pub ctx_ruler: Option<(f64, Option<usize>)>,
    /// Snap layer edges to other layers, the playhead and cues while dragging.
    pub snap_layers: bool,
    /// Where the dragged edge snapped (drawn as a guide line).
    pub guide: Option<f64>,
    pub ppb: f32,
    pub scroll: f64,
    pub vscroll: f32,
    pub drag: Option<Drag>,
    pub ctx_layer: Option<u64>,
    pub rename: String,
    /// Where the timeline was last drawn: the whole area, the rows' top and the bars' left edge
    /// (to place dropped or pasted files).
    pub geom: Option<(Rect, f32, f32)>,
    /// Right-click on an empty part: the beat and row a new layer goes to.
    pub ctx_place: Option<(f64, usize)>,
}

impl Default for TimelineState {
    fn default() -> Self {
        TimelineState { ctx_ruler: None, snap_layers: true, guide: None, ppb: 20.0, scroll: 0.0, vscroll: 0.0, drag: None, ctx_layer: None, rename: String::new(), geom: None, ctx_place: None }
    }
}

impl TimelineState {
    /// The beat and layer row under a point of the timeline, if it is over the bars.
    pub fn place_at(&self, p: Pos2) -> Option<(f64, usize)> {
        let (area, rows_top, bars_left) = self.geom?;
        if !area.contains(p) || p.x < bars_left || p.y < rows_top {
            return None;
        }
        let beat = self.scroll + ((p.x - bars_left) / self.ppb) as f64;
        let row = ((p.y - rows_top + self.vscroll) / ROW_H).floor().max(0.0) as usize;
        Some((beat.max(0.0), row))
    }
    pub fn zoom(&mut self, f: f32) {
        self.ppb = (self.ppb * f).clamp(1.5, 240.0);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Body,
    Left,
    Right,
}

#[derive(Clone, Copy)]
enum Hit {
    Ruler(f64),
    Layer(u64, Part),
    Name(u64, Option<u8>),
    Empty,
    Nothing,
}

fn snap(beat: f64, q: u8) -> f64 {
    if q == 0 {
        beat
    } else {
        let q = q as f64;
        (beat / q).round() * q
    }
}

fn layer_colour(l: &Layer, selected: bool) -> Color32 {
    let c = l.kind.colour();
    let k = if selected { 1.0 } else { 0.72 };
    let mut col = Color32::from_rgb((c[0] as f32 * k) as u8, (c[1] as f32 * k) as u8, (c[2] as f32 * k) as u8);
    if !l.enabled {
        col = Color32::from_gray(if selected { 110 } else { 78 });
    }
    if !l.render {
        col = col.gamma_multiply(0.4);
    }
    col
}

/// Whether a file of this kind can go into an existing layer of that kind.
pub fn compatible(layer: ModuleKind, file: Option<crate::media::MediaKind>) -> bool {
    use crate::media::MediaKind;
    matches!((layer, file), (ModuleKind::Video, Some(MediaKind::Video | MediaKind::Image)) | (ModuleKind::Audio, Some(MediaKind::Audio)))
}

impl App {
    pub fn timeline_ui(&mut self, ui: &mut egui::Ui) {
        self.transport_bar(ui);
        ui.add_space(4.0);
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let names = Rect::from_min_size(rect.min, Vec2::new(NAME_W, rect.height()));
        let bars = Rect::from_min_max(Pos2::new(rect.left() + NAME_W, rect.top()), rect.max);
        let ruler = Rect::from_min_size(bars.min, Vec2::new(bars.width(), RULER_H));
        let rows = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + RULER_H), rect.max);

        let n_layers = self.project.track().layers.len();
        let content_h = n_layers as f32 * ROW_H + ROW_H;
        let max_v = (content_h - rows.height()).max(0.0);

        // ---- wheel: scroll and zoom
        if resp.hovered() {
            let (delta, ctrl, shift) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.ctrl, i.modifiers.shift));
            let mouse = ui.input(|i| i.pointer.hover_pos()).unwrap_or(bars.center());
            if ctrl && delta.y != 0.0 {
                let beat_at = self.tl.scroll + ((mouse.x - bars.left()) / self.tl.ppb) as f64;
                self.tl.zoom((delta.y * 0.004).exp());
                self.tl.scroll = beat_at - ((mouse.x - bars.left()) / self.tl.ppb) as f64;
            } else if shift || delta.x != 0.0 {
                let d = if shift { delta.y } else { delta.x };
                self.tl.scroll -= (d / self.tl.ppb) as f64;
            } else if delta.y != 0.0 {
                self.tl.vscroll -= delta.y;
            }
        }
        self.tl.vscroll = self.tl.vscroll.clamp(0.0, max_v);

        // ---- follow the playhead while playing
        let len = self.project.track().length_beats;
        let view_beats = (bars.width() / self.tl.ppb) as f64;
        if self.playing && self.tl.drag.is_none() {
            if self.beat < self.tl.scroll || self.beat > self.tl.scroll + view_beats * 0.95 {
                self.tl.scroll = self.beat - view_beats * 0.1;
            }
        }
        self.tl.scroll = self.tl.scroll.clamp(-2.0, (len - view_beats * 0.5).max(0.0));

        let ppb = self.tl.ppb;
        let scroll = self.tl.scroll;
        let vscroll = self.tl.vscroll;
        self.tl.geom = Some((rect, rows.top(), bars.left()));
        let t2x = |b: f64| bars.left() + ((b - scroll) as f32) * ppb;
        let x2t = |x: f32| scroll + ((x - bars.left()) / ppb) as f64;
        let row_y = |i: usize| rows.top() + i as f32 * ROW_H - vscroll;

        // ---- hit testing
        let hit = |app: &App, p: Pos2| -> Hit {
            if !rect.contains(p) {
                return Hit::Nothing;
            }
            if ruler.contains(p) {
                return Hit::Ruler(x2t(p.x).clamp(0.0, len));
            }
            if p.y < rows.top() {
                return Hit::Nothing;
            }
            let i = ((p.y - rows.top() + vscroll) / ROW_H).floor() as isize;
            let t = app.project.track();
            if i < 0 || i as usize >= t.layers.len() {
                return Hit::Empty;
            }
            let l = &t.layers[i as usize];
            if p.x < bars.left() {
                let bx = names.left() + NAME_W - 66.0;
                let badge = if p.x >= bx && p.x < bx + 60.0 { Some(((p.x - bx) / 20.0) as u8) } else { None };
                return Hit::Name(l.id, badge);
            }
            let (x0, x1) = (t2x(l.start), t2x(l.end()));
            if p.x >= x0 - 2.0 && p.x <= x1 + 2.0 {
                let part = if (p.x - x0).abs() <= EDGE && x1 - x0 > EDGE * 2.5 {
                    Part::Left
                } else if (x1 - p.x).abs() <= EDGE {
                    Part::Right
                } else {
                    Part::Body
                };
                return Hit::Layer(l.id, part);
            }
            Hit::Empty
        };

        // cursor feedback
        if let Some(hp) = resp.hover_pos() {
            match hit(self, hp) {
                Hit::Layer(_, Part::Left) | Hit::Layer(_, Part::Right) => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
                Hit::Ruler(_) => ui.ctx().set_cursor_icon(egui::CursorIcon::Text),
                _ => {}
            }
        }

        let (keys_m, keys_i, keys_d, shift) =
            ui.input(|i| (i.key_down(egui::Key::M), i.key_down(egui::Key::I), i.key_down(egui::Key::D), i.modifiers.shift));
        let quant = self.project.track().quant;

        // the cue / section label under the mouse, on the ruler's top band
        let cue_at = |app: &App, p: Pos2| -> Option<usize> {
            if !ruler.contains(p) || p.y > ruler.top() + 15.0 {
                return None;
            }
            app.project
                .track()
                .cues
                .iter()
                .enumerate()
                .filter(|(_, c)| {
                    let x = t2x(c.beat);
                    p.x >= x - 3.0 && p.x <= x + 8.0 + c.note.chars().count() as f32 * 6.0
                })
                .max_by(|a, b| a.1.beat.partial_cmp(&b.1.beat).unwrap())
                .map(|(i, _)| i)
        };

        // ---- drag start
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
            match hit(self, origin) {
                Hit::Ruler(b) => {
                    if let Some(ci) = cue_at(self, origin) {
                        // move a section / note along the ruler
                        let cb = self.project.track().cues[ci].beat;
                        self.tl.drag = Some(Drag { kind: DragKind::Cue, origin, cur: origin, orig: vec![(ci as u64, cb, 0.0)] });
                    } else {
                        self.jump(b);
                        self.tl.drag = Some(Drag { kind: DragKind::Scrub, origin, cur: origin, orig: vec![] });
                    }
                }
                Hit::Layer(id, part) => {
                    let (locked, anchored) = self.project.track().find(id).map(|l| (l.locked, l.anchored)).unwrap_or((true, true));
                    if !self.selected.contains(&id) {
                        if !shift {
                            self.selected.clear();
                        }
                        self.selected.push(id);
                    }
                    if !locked && !anchored {
                        let kind = match part {
                            Part::Body => DragKind::Move,
                            Part::Left => DragKind::Left,
                            Part::Right => DragKind::Right,
                        };
                        let t = self.project.track();
                        let orig: Vec<(u64, f64, f64)> = if kind == DragKind::Move {
                            t.layers
                                .iter()
                                .filter(|l| self.selected.contains(&l.id) && !l.locked && !l.anchored)
                                .map(|l| (l.id, l.start, l.length))
                                .collect()
                        } else {
                            t.find(id).map(|l| vec![(l.id, l.start, l.length)]).unwrap_or_default()
                        };
                        self.tl.drag = Some(Drag { kind, origin, cur: origin, orig });
                    }
                }
                Hit::Empty => {
                    self.tl.drag = Some(Drag { kind: DragKind::Marquee, origin, cur: origin, orig: vec![] });
                }
                _ => {}
            }
        }

        // ---- dragging
        if let (Some(p), true) = (resp.interact_pointer_pos(), resp.dragged()) {
            if let Some(d) = &mut self.tl.drag {
                d.cur = p;
            }
            if let Some(d) = &self.tl.drag {
                let delta = ((d.cur.x - d.origin.x) / ppb) as f64;
                // snap targets: other layers' edges, the playhead, cues and the track ends
                let moving: Vec<u64> = if d.kind == DragKind::Cue { vec![] } else { d.orig.iter().map(|o| o.0).collect() };
                let mut targets: Vec<f64> = vec![0.0, len, self.beat];
                {
                    let t = self.project.track();
                    for l in t.layers.iter().filter(|l| !moving.contains(&l.id)) {
                        targets.push(l.start);
                        targets.push(l.end());
                    }
                    targets.extend(t.cues.iter().map(|c| c.beat));
                }
                let thr = (8.0 / ppb) as f64;
                let snap_layers = self.tl.snap_layers;
                let near = |v: f64| -> Option<f64> {
                    if !snap_layers {
                        return None;
                    }
                    targets.iter().copied().filter(|t| (t - v).abs() <= thr).min_by(|a, b| (a - v).abs().partial_cmp(&(b - v).abs()).unwrap())
                };
                let mut guide: Option<f64> = None;
                match d.kind {
                    DragKind::Scrub => {
                        let b = x2t(p.x).clamp(0.0, len);
                        self.beat = b;
                        self.jumped = true;
                    }
                    DragKind::Move => {
                        let orig = d.orig.clone();
                        // keep the group together: snap the first layer (its start or its end
                        // to another layer's edge, else to the beat grid), move all by the same amount
                        let base = orig.first().map(|o| o.1).unwrap_or(0.0);
                        let first_len = orig.first().map(|o| o.2).unwrap_or(0.0);
                        let raw = base + delta;
                        let by_start = near(raw).map(|s| (s, (s - raw).abs(), s));
                        let by_end = near(raw + first_len).map(|e| (e - first_len, (e - raw - first_len).abs(), e));
                        let pick = match (by_start, by_end) {
                            (Some(a), Some(b)) => Some(if a.1 <= b.1 { a } else { b }),
                            (a, b) => a.or(b),
                        };
                        let new_start = match pick {
                            Some((s, _, g)) => {
                                guide = Some(g);
                                s
                            }
                            None => snap(raw, quant),
                        };
                        let snapped = new_start.max(0.0) - base;
                        let min_start = orig.iter().map(|o| o.1).fold(f64::MAX, f64::min);
                        let snapped = snapped.max(-min_start);
                        let t = self.project.track_mut();
                        for (id, s, _) in &orig {
                            if let Some(l) = t.find_mut(*id) {
                                l.start = s + snapped;
                            }
                        }
                        // dragging up or down moves a single layer above / below the others
                        if orig.len() == 1 {
                            let id = orig[0].0;
                            let n = t.layers.len();
                            let target = (((p.y - rows.top() + vscroll) / ROW_H).floor().max(0.0) as usize).min(n.saturating_sub(1));
                            if let Some(cur) = t.index_of(id) {
                                if cur != target && !t.layers[cur].locked {
                                    let l = t.layers.remove(cur);
                                    t.layers.insert(target, l);
                                }
                            }
                        }
                    }
                    DragKind::Left => {
                        if let Some(&(id, s, ln)) = d.orig.first() {
                            let end = s + ln;
                            let raw = s + delta;
                            let ns = match near(raw) {
                                Some(v) => {
                                    guide = Some(v);
                                    v
                                }
                                None => snap(raw, quant),
                            }
                            .clamp(0.0, end - MIN_LEN);
                            if let Some(l) = self.project.track_mut().find_mut(id) {
                                let shift_keys = ns - l.start;
                                l.start = ns;
                                l.length = end - ns;
                                // keys stay at the same absolute time
                                for seq in l.keys.values_mut() {
                                    for k in seq.keys.iter_mut() {
                                        k.t -= shift_keys;
                                    }
                                }
                            }
                        }
                    }
                    DragKind::Right => {
                        if let Some(&(id, s, ln)) = d.orig.first() {
                            let raw = s + ln + delta;
                            let ne = match near(raw) {
                                Some(v) => {
                                    guide = Some(v);
                                    v
                                }
                                None => snap(raw, quant),
                            }
                            .max(s + MIN_LEN);
                            if let Some(l) = self.project.track_mut().find_mut(id) {
                                l.length = ne - s;
                            }
                        }
                    }
                    DragKind::Marquee => {}
                    DragKind::Cue => {
                        if let Some(&(ci, cb, _)) = d.orig.first() {
                            let raw = cb + delta;
                            let nb = match near(raw) {
                                Some(v) if (v - cb).abs() > 1e-9 => {
                                    guide = Some(v);
                                    v
                                }
                                _ => snap(raw, quant),
                            }
                            .clamp(0.0, len);
                            if let Some(c) = self.project.track_mut().cues.get_mut(ci as usize) {
                                c.beat = nb;
                            }
                        }
                    }
                }
                self.tl.guide = guide;
            }
        }

        // ---- drag end
        if resp.drag_stopped() {
            self.tl.guide = None;
            if let Some(d) = self.tl.drag.as_ref() {
                if d.kind == DragKind::Cue {
                    self.project.track_mut().sort_cues();
                }
            }
            if let Some(d) = self.tl.drag.take() {
                if d.kind == DragKind::Marquee {
                    let r = Rect::from_two_pos(d.origin, d.cur);
                    let (b0, b1) = (x2t(r.left()), x2t(r.right()));
                    if !shift {
                        self.selected.clear();
                    }
                    for (i, l) in self.project.track().layers.iter().enumerate() {
                        let y0 = row_y(i);
                        let y1 = y0 + ROW_H;
                        if y1 > r.top() && y0 < r.bottom() && l.end() > b0 && l.start < b1 && !self.selected.contains(&l.id) {
                            self.selected.push(l.id);
                        }
                    }
                }
            }
        }

        // ---- clicks
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                match hit(self, p) {
                    Hit::Ruler(b) => self.jump(b),
                    Hit::Layer(id, _) | Hit::Name(id, None) => {
                        if keys_m || keys_i || keys_d {
                            if let Some(l) = self.project.track_mut().find_mut(id) {
                                if keys_m {
                                    l.render = !l.render;
                                }
                                if keys_i {
                                    l.isolated = !l.isolated;
                                }
                                if keys_d {
                                    l.enabled = !l.enabled;
                                }
                            }
                        } else if shift {
                            if let Some(i) = self.selected.iter().position(|x| *x == id) {
                                self.selected.remove(i);
                            } else {
                                self.selected.push(id);
                            }
                        } else {
                            self.selected = vec![id];
                            // one layer window at a time: clicking another layer swaps it,
                            // clicking the same layer again closes it
                            if self.editors == vec![id] {
                                self.editors.clear();
                            } else {
                                self.editors = vec![id];
                            }
                        }
                    }
                    Hit::Name(id, Some(b)) => {
                        if let Some(l) = self.project.track_mut().find_mut(id) {
                            match b {
                                0 => l.render = !l.render,
                                1 => l.isolated = !l.isolated,
                                _ => l.enabled = !l.enabled,
                            }
                        }
                    }
                    Hit::Empty => self.selected.clear(),
                    Hit::Nothing => {}
                }
            }
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                if let Hit::Ruler(b) = hit(self, p) {
                    let b = snap(b, quant);
                    let t = self.project.track_mut();
                    t.cues.push(Cue { beat: b, note: "Nota".into(), section: false, at_end: 0 });
                    t.sort_cues();
                    self.show_cues = true;
                }
            }
        }
        if resp.secondary_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.tl.ctx_ruler = None;
                match hit(self, p) {
                    Hit::Layer(id, _) | Hit::Name(id, _) => {
                        if !self.selected.contains(&id) {
                            self.selected = vec![id];
                        }
                        self.tl.ctx_layer = Some(id);
                        self.tl.rename = self.project.track().find(id).map(|l| l.name.clone()).unwrap_or_default();
                    }
                    Hit::Ruler(b) => {
                        // the ruler: sections and notes
                        self.tl.ctx_layer = None;
                        let ci = cue_at(self, p);
                        self.tl.rename = ci.map(|i| self.project.track().cues[i].note.clone()).unwrap_or_default();
                        self.tl.ctx_ruler = Some((snap(b, quant), ci));
                    }
                    _ => {
                        self.tl.ctx_layer = None;
                        let b = snap(x2t(p.x.max(bars.left())).max(0.0), quant);
                        let row = (((p.y - rows.top() + vscroll) / ROW_H).floor().max(0.0) as usize).min(self.project.track().layers.len());
                        self.tl.ctx_place = Some((b, row));
                    }
                }
            }
        }
        resp.context_menu(|ui| {
            if let Some((b, ci)) = self.tl.ctx_ruler {
                self.ruler_menu(ui, b, ci);
            } else {
                self.layer_menu(ui);
            }
        });

        // ---------------- painting ----------------
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(24, 25, 29));
        let track = self.project.track();
        let (b_first, b_last) = (x2t(bars.left()).floor().max(0.0), x2t(bars.right()).ceil().min(len));

        // sections background
        let mut sec_starts: Vec<(f64, &str)> = track.cues.iter().filter(|c| c.section).map(|c| (c.beat, c.note.as_str())).collect();
        if sec_starts.first().map(|s| s.0 > 0.0).unwrap_or(true) {
            sec_starts.insert(0, (0.0, ""));
        }
        for (i, (s, _)) in sec_starts.iter().enumerate() {
            let e = sec_starts.get(i + 1).map(|x| x.0).unwrap_or(len);
            let r = Rect::from_x_y_ranges(t2x(*s).max(bars.left())..=t2x(e).min(bars.right()), rows.top()..=rows.bottom());
            if r.width() > 0.0 {
                let c = if i % 2 == 0 { Color32::from_rgb(29, 30, 35) } else { Color32::from_rgb(33, 34, 40) };
                painter.rect_filled(r, 0.0, c);
            }
        }
        // after the end of the track
        let end_x = t2x(len);
        if end_x < bars.right() {
            painter.rect_filled(Rect::from_x_y_ranges(end_x.max(bars.left())..=bars.right(), bars.top()..=bars.bottom()), 0.0, Color32::from_rgb(16, 16, 19));
        }
        // beat / bar lines
        let bar_step = if ppb * 4.0 < 18.0 { ((18.0 / (ppb * 4.0)).ceil() as i64).max(1) * 4 } else { 4 };
        let mut b = b_first as i64;
        while (b as f64) <= b_last {
            let x = t2x(b as f64);
            if x >= bars.left() {
                let is_bar = b % 4 == 0;
                if is_bar || ppb >= 8.0 {
                    let c = if is_bar { Color32::from_rgb(52, 54, 62) } else { Color32::from_rgb(38, 40, 46) };
                    painter.line_segment([Pos2::new(x, rows.top()), Pos2::new(x, rows.bottom())], Stroke::new(1.0_f32, c));
                }
                if b % bar_step == 0 {
                    painter.line_segment([Pos2::new(x, ruler.top() + 16.0), Pos2::new(x, ruler.bottom())], Stroke::new(1.0_f32, Color32::from_gray(120)));
                    painter.text(Pos2::new(x + 3.0, ruler.bottom() - 2.0), Align2::LEFT_BOTTOM, format!("{}", b / 4 + 1), FontId::monospace(10.0), Color32::from_gray(150));
                } else if is_bar || ppb > 10.0 {
                    let h = if is_bar { 8.0 } else { 4.0 };
                    painter.line_segment([Pos2::new(x, ruler.bottom() - h), Pos2::new(x, ruler.bottom())], Stroke::new(1.0_f32, Color32::from_gray(80)));
                }
            }
            b += 1;
        }

        // layer rows
        let row_clip = Rect::from_min_max(rows.min, rows.max);
        let rp = painter.with_clip_rect(row_clip);
        let iso = track.any_isolated();
        for (i, l) in track.layers.iter().enumerate() {
            let y = row_y(i);
            if y + ROW_H < rows.top() || y > rows.bottom() {
                continue;
            }
            let sel = self.selected.contains(&l.id);
            let editor = self.editors.contains(&l.id);
            // name column
            let nr = Rect::from_min_size(Pos2::new(names.left(), y), Vec2::new(NAME_W, ROW_H));
            rp.rect_filled(nr.shrink2(Vec2::new(0.0, 1.0)), 0.0, if sel { Color32::from_rgb(58, 52, 44) } else { Color32::from_rgb(34, 35, 40) });
            let kc = l.kind.colour();
            rp.rect_filled(Rect::from_min_size(nr.min + Vec2::new(0.0, 1.0), Vec2::new(4.0, ROW_H - 2.0)), 0.0, Color32::from_rgb(kc[0], kc[1], kc[2]));
            let name_col = if (iso && !l.isolated) || !l.render || !l.enabled { Color32::from_gray(110) } else { Color32::from_gray(225) };
            let lock = if l.locked { "🔒 " } else { "" };
            let name_rect = Rect::from_min_max(nr.min + Vec2::new(8.0, 0.0), Pos2::new(nr.right() - 68.0, nr.bottom()));
            painter.with_clip_rect(name_rect.intersect(row_clip)).text(
                Pos2::new(name_rect.left(), y + ROW_H * 0.5),
                Align2::LEFT_CENTER,
                format!("{lock}{}", l.name),
                FontId::proportional(12.0),
                name_col,
            );
            let bx = names.left() + NAME_W - 66.0;
            for (k, (txt, on, oncol)) in [
                ("M", !l.render, Color32::from_rgb(220, 70, 60)),
                ("I", l.isolated, Color32::from_rgb(230, 200, 60)),
                ("D", !l.enabled, Color32::from_rgb(140, 140, 150)),
            ]
            .into_iter()
            .enumerate()
            {
                let r = Rect::from_min_size(Pos2::new(bx + k as f32 * 20.0, y + 3.0), Vec2::new(17.0, ROW_H - 6.0));
                rp.rect_filled(r, egui::CornerRadius::same(2), if on { oncol } else { Color32::from_rgb(48, 50, 56) });
                rp.text(r.center(), Align2::CENTER_CENTER, txt, FontId::monospace(10.0), if on { Color32::BLACK } else { Color32::from_gray(140) });
            }
            // the layer bar
            let bar_clip = Rect::from_min_max(Pos2::new(bars.left(), rows.top()), rows.max);
            let bp = painter.with_clip_rect(bar_clip);
            let (x0, x1) = (t2x(l.start), t2x(l.end()));
            if x1 < bars.left() || x0 > bars.right() {
                continue;
            }
            let lr = Rect::from_min_max(Pos2::new(x0, y + 2.0), Pos2::new(x1.max(x0 + 2.0), y + ROW_H - 2.0));
            let mut fill = layer_colour(l, sel);
            if iso && !l.isolated {
                fill = fill.gamma_multiply(0.45);
            }
            bp.rect_filled(lr, egui::CornerRadius::same(3), fill);
            if !l.enabled {
                // hatching for disabled layers
                let mut hx = lr.left() - lr.height();
                while hx < lr.right() {
                    let a = Pos2::new(hx.max(lr.left()), lr.bottom() - (hx.max(lr.left()) - hx));
                    let bpt = Pos2::new((hx + lr.height()).min(lr.right()), lr.bottom() - ((hx + lr.height()).min(lr.right()) - hx));
                    bp.line_segment([a, bpt], Stroke::new(1.0_f32, Color32::from_gray(60)));
                    hx += 7.0;
                }
            }
            if sel || editor {
                bp.rect_stroke(lr, egui::CornerRadius::same(3), Stroke::new(if sel { 1.6_f32 } else { 1.0_f32 }, if sel { Color32::WHITE } else { Color32::from_rgb(255, 170, 70) }), egui::StrokeKind::Inside);
            }
            let txt_rect = Rect::from_min_max(Pos2::new(lr.left().max(bars.left()) + 5.0, lr.top()), Pos2::new(lr.right() - 3.0, lr.bottom()));
            if txt_rect.width() > 12.0 {
                let txtc = if l.enabled && l.render { Color32::from_rgb(16, 16, 20) } else { Color32::from_gray(185) };
                bp.with_clip_rect(txt_rect.intersect(bar_clip)).text(
                    Pos2::new(txt_rect.left(), lr.center().y - 1.0),
                    Align2::LEFT_CENTER,
                    format!("{}{}", l.name, l.suffix()),
                    FontId::proportional(11.0),
                    txtc,
                );
            }
            // keyframes
            for kt in l.key_times() {
                let kx = t2x(l.start + kt);
                if kx >= lr.left() - 1.0 && kx <= lr.right() + 1.0 {
                    let c = Pos2::new(kx, lr.bottom() - 3.5);
                    let s = 3.2;
                    bp.add(egui::Shape::convex_polygon(
                        vec![c + Vec2::new(0.0, -s), c + Vec2::new(s, 0.0), c + Vec2::new(0.0, s), c + Vec2::new(-s, 0.0)],
                        Color32::from_rgb(255, 235, 150),
                        Stroke::new(0.8_f32, Color32::from_gray(30)),
                    ));
                }
            }
        }
        if track.layers.is_empty() {
            painter.text(
                Pos2::new(bars.left() + 20.0, rows.top() + 20.0),
                Align2::LEFT_TOP,
                "Nessun layer — usa «+ Layer» per aggiungere un contenuto",
                FontId::proportional(13.0),
                Color32::from_gray(120),
            );
        }

        // ruler background + cues
        painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(NAME_W, RULER_H)), 0.0, Color32::from_rgb(30, 31, 36));
        painter.text(rect.min + Vec2::new(8.0, RULER_H * 0.5), Align2::LEFT_CENTER, format!("Layer ({n_layers})"), FontId::proportional(12.0), Color32::from_gray(160));
        let rpaint = painter.with_clip_rect(ruler);
        rpaint.rect_filled(Rect::from_min_size(ruler.min, Vec2::new(ruler.width(), 15.0)), 0.0, Color32::from_rgb(36, 37, 43));
        for c in &track.cues {
            let x = t2x(c.beat);
            if x < bars.left() - 200.0 || x > bars.right() {
                continue;
            }
            let col = if c.section { Color32::from_rgb(230, 140, 40) } else { Color32::from_rgb(70, 190, 190) };
            let label = match (c.section, c.at_end) {
                (true, 1) => format!("{} · ferma", c.note),
                (true, 2) => format!("{} · ripeti", c.note),
                _ => c.note.clone(),
            };
            let galley = ui.fonts(|f| f.layout_no_wrap(label, FontId::proportional(10.5), Color32::BLACK));
            let tag = Rect::from_min_size(Pos2::new(x, ruler.top() + 1.0), Vec2::new(galley.size().x + 8.0, 13.0));
            rpaint.rect_filled(tag, egui::CornerRadius::same(2), col);
            rpaint.galley(tag.min + Vec2::new(4.0, 0.5), galley, Color32::BLACK);
            if c.section {
                painter.with_clip_rect(Rect::from_min_max(Pos2::new(bars.left(), rows.top()), rows.max)).line_segment(
                    [Pos2::new(x, rows.top()), Pos2::new(x, rows.bottom())],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(230, 140, 40, 90)),
                );
            }
        }
        // loop range
        if self.playing && self.play_mode != PlayMode::Play {
            let (a, b) = self.loop_range;
            let r = Rect::from_x_y_ranges(t2x(a).max(bars.left())..=t2x(b).min(bars.right()), (ruler.bottom() - 4.0)..=ruler.bottom());
            if r.width() > 0.0 {
                rpaint.rect_filled(r, 0.0, if self.play_mode == PlayMode::Loop { Color32::from_rgb(90, 200, 120) } else { Color32::from_rgb(200, 200, 90) });
            }
        }

        // marquee
        if let Some(d) = &self.tl.drag {
            if d.kind == DragKind::Marquee {
                let r = Rect::from_two_pos(d.origin, d.cur);
                painter.rect(r, 0.0, Color32::from_rgba_unmultiplied(255, 170, 70, 25), Stroke::new(1.0_f32, Color32::from_rgb(255, 170, 70)), egui::StrokeKind::Inside);
            }
        }

        // snap guide
        if let Some(g) = self.tl.guide {
            let gx = t2x(g);
            if gx >= bars.left() && gx <= bars.right() {
                painter.line_segment([Pos2::new(gx, ruler.top()), Pos2::new(gx, rect.bottom())], Stroke::new(1.0_f32, Color32::from_rgb(80, 200, 255)));
            }
        }

        // playhead
        let px = t2x(self.beat);
        if px >= bars.left() && px <= bars.right() {
            let c = Color32::from_rgb(255, 80, 60);
            painter.line_segment([Pos2::new(px, ruler.top() + 15.0), Pos2::new(px, rect.bottom())], Stroke::new(1.5_f32, c));
            painter.add(egui::Shape::convex_polygon(
                vec![Pos2::new(px - 6.0, ruler.top() + 15.0), Pos2::new(px + 6.0, ruler.top() + 15.0), Pos2::new(px, ruler.top() + 23.0)],
                c,
                Stroke::NONE,
            ));
        }
        painter.line_segment([Pos2::new(bars.left(), rect.top()), Pos2::new(bars.left(), rect.bottom())], Stroke::new(1.0_f32, Color32::from_gray(60)));

        // files being dragged in from outside: show where they will land
        let hovered: Vec<String> = ui.input(|i| i.raw.hovered_files.iter().filter_map(|f| f.path.as_ref().map(|p| p.to_string_lossy().to_string())).collect());
        if !hovered.is_empty() {
            let accent = Color32::from_rgb(255, 170, 70);
            painter.rect_stroke(rect.shrink(1.0), 4.0, Stroke::new(2.0_f32, accent), egui::StrokeKind::Inside);
            let kinds: Vec<&str> = hovered.iter().map(|p| crate::media::kind_of(p).map(|k| k.label()).unwrap_or("non supportato")).collect();
            let mut text = format!("Rilascia per aggiungere: {}", kinds.join(", "));
            if let Some(p) = crate::app::os_cursor_pos(ui.ctx()) {
                if let Some((beat, row)) = self.tl.place_at(p) {
                    let n = self.project.track().layers.len();
                    let x = t2x(beat);
                    painter.line_segment([Pos2::new(x, ruler.top()), Pos2::new(x, rect.bottom())], Stroke::new(2.0_f32, accent));
                    let on_layer = row < n && {
                        let l = &self.project.track().layers[row];
                        hovered.len() == 1 && beat >= l.start && beat <= l.end() && compatible(l.kind, crate::media::kind_of(&hovered[0]))
                    };
                    if on_layer {
                        let y = row_y(row);
                        painter.rect_stroke(Rect::from_min_max(Pos2::new(bars.left(), y), Pos2::new(bars.right(), y + ROW_H)), 2.0, Stroke::new(2.0_f32, accent), egui::StrokeKind::Inside);
                        text = format!("Rilascia per sostituire il file di «{}»", self.project.track().layers[row].name);
                    } else {
                        let y = row_y(row.min(n));
                        painter.line_segment([Pos2::new(bars.left(), y), Pos2::new(bars.right(), y)], Stroke::new(2.0_f32, accent));
                    }
                }
            }
            painter.text(Pos2::new(bars.left() + 10.0, rect.bottom() - 10.0), egui::Align2::LEFT_BOTTOM, text, egui::FontId::proportional(15.0), accent);
        }
    }

    fn transport_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let big = |s: &str| egui::RichText::new(s).size(15.0);
            if ui.add(egui::Button::new(big("⏮")).min_size(Vec2::new(30.0, 24.0))).on_hover_text("Torna all'inizio (Home)").clicked() {
                self.jump(0.0);
            }
            if ui.add(egui::Button::new(big("⏪")).min_size(Vec2::new(30.0, 24.0))).on_hover_text("Sezione precedente (PagSu)").clicked() {
                self.cmd_prev_section();
            }
            let playing_all = self.playing && self.play_mode == PlayMode::Play;
            if ui.add(egui::Button::new(big("▶")).selected(playing_all).min_size(Vec2::new(34.0, 24.0))).on_hover_text("Play (Spazio)").clicked() {
                self.cmd_play();
            }
            let ps = self.playing && self.play_mode == PlayMode::Section;
            if ui.add(egui::Button::new(big("▶|")).selected(ps).min_size(Vec2::new(34.0, 24.0))).on_hover_text("Suona fino a fine sezione").clicked() {
                self.cmd_play_section();
            }
            let lp = self.playing && self.play_mode == PlayMode::Loop;
            if ui.add(egui::Button::new(big("🔁")).selected(lp).min_size(Vec2::new(34.0, 24.0))).on_hover_text("Ripeti la sezione").clicked() {
                self.cmd_loop_section();
            }
            if ui.add(egui::Button::new(big("⏹")).selected(!self.playing).min_size(Vec2::new(34.0, 24.0))).on_hover_text("Stop (Spazio)").clicked() {
                self.cmd_stop();
            }
            if ui.add(egui::Button::new(big("⏩")).min_size(Vec2::new(30.0, 24.0))).on_hover_text("Sezione successiva (PagGiù)").clicked() {
                self.cmd_next_section();
            }
            ui.separator();

            let t = self.project.track();
            let sec = self.beat * t.sec_per_beat();
            let (last, next) = (t.last_note(self.beat), t.next_note(self.beat));
            let last_txt = match last {
                Some(c) => format!("{} +{:.1}s", c.note, (self.beat - c.beat) * t.sec_per_beat()),
                None => format!("Start +{:.1}s", sec),
            };
            let next_txt = match next {
                Some(c) => format!("{} -{:.1}s", c.note, (c.beat - self.beat) * t.sec_per_beat()),
                None => format!("End -{:.1}s", (t.length_beats - self.beat).max(0.0) * t.sec_per_beat()),
            };
            ui.label(egui::RichText::new(bar_beat(self.beat)).monospace().size(15.0).color(Color32::from_rgb(255, 190, 110)));
            ui.label(egui::RichText::new(timecode(sec, self.project.fps)).monospace().size(13.0).color(Color32::from_gray(200)));
            ui.separator();
            ui.label(egui::RichText::new(last_txt).color(Color32::from_gray(180)));
            ui.label(egui::RichText::new("   ").small());
            ui.label(egui::RichText::new(next_txt).color(Color32::from_gray(140)));
            ui.separator();
            ui.label(egui::RichText::new(format!("{} · {:.1} BPM", t.name, t.bpm)).color(Color32::from_gray(160)));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("+ Layer", |ui| {
                    for k in ModuleKind::ALL {
                        let c = k.colour();
                        let txt = egui::RichText::new(format!("■  {}", k.label())).color(Color32::from_rgb(c[0], c[1], c[2]));
                        if ui.button(txt).clicked() {
                            self.add_layer(k);
                            ui.close_menu();
                        }
                    }
                });
                if ui.button("Lista tracce").on_hover_text("Play / pausa / stop / salta per ogni traccia: più tracce insieme").clicked() {
                    self.show_tracks = !self.show_tracks;
                }
                if ui.button("Lista cue").on_hover_text("Note e sezioni della traccia (/)").clicked() {
                    self.show_cues = !self.show_cues;
                }
                if ui.button("+ Nota").on_hover_text("Aggiunge una nota al cursore").clicked() {
                    let b = self.beat;
                    let t = self.project.track_mut();
                    t.cues.push(Cue { beat: b, note: "Nota".into(), section: false, at_end: 0 });
                    t.sort_cues();
                    self.show_cues = true;
                }
                ui.separator();
                ui.toggle_value(&mut self.tl.snap_layers, "Aggancio layer").on_hover_text("Mentre trascini, i bordi si agganciano agli altri layer, al cursore e alle cue");
                if ui.button("🔍+").on_hover_text("Zoom avanti (Ctrl+rotella)").clicked() {
                    self.tl.zoom(1.4);
                }
                if ui.button("🔍−").on_hover_text("Zoom indietro").clicked() {
                    self.tl.zoom(1.0 / 1.4);
                }
            });
        });
    }

    /// Right-click on the ruler: create sections and notes, or edit the one under the mouse.
    fn ruler_menu(&mut self, ui: &mut egui::Ui, beat: f64, ci: Option<usize>) {
        ui.set_min_width(260.0);
        match ci.filter(|i| *i < self.project.track().cues.len()) {
            None => {
                ui.label(egui::RichText::new(format!("Battuta {}", bar_beat(beat))).strong());
                ui.separator();
                if ui.button("+ Nuova sezione qui").on_hover_text("Divide la traccia: la sezione va da qui alla prossima").clicked() {
                    let n = self.project.track().cues.iter().filter(|c| c.section).count() + 1;
                    let t = self.project.track_mut();
                    t.cues.push(Cue { beat, note: format!("Sezione {n}"), section: true, at_end: 0 });
                    t.sort_cues();
                    ui.close_menu();
                }
                if ui.button("+ Nuova nota qui").clicked() {
                    let t = self.project.track_mut();
                    t.cues.push(Cue { beat, note: "Nota".into(), section: false, at_end: 0 });
                    t.sort_cues();
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("Suona questa sezione").clicked() {
                    self.jump(self.project.track().section_at(beat).0);
                    self.cmd_play_section();
                    ui.close_menu();
                }
                if ui.button("Ripeti questa sezione").clicked() {
                    self.jump(self.project.track().section_at(beat).0);
                    self.cmd_loop_section();
                    ui.close_menu();
                }
            }
            Some(i) => {
                let is_section = self.project.track().cues[i].section;
                ui.label(egui::RichText::new(if is_section { "Sezione" } else { "Nota" }).strong());
                ui.horizontal(|ui| {
                    ui.label("Nome:");
                    let r = ui.text_edit_singleline(&mut self.tl.rename);
                    if r.changed() {
                        let n = self.tl.rename.clone();
                        self.project.track_mut().cues[i].note = n;
                    }
                });
                let mut b = self.project.track().cues[i].beat;
                ui.horizontal(|ui| {
                    ui.label("Posizione:");
                    if ui.add(crate::fields::dv(&mut b).speed(0.25).range(0.0..=1.0e6).custom_formatter(|v, _| bar_beat(v))).changed() {
                        let t = self.project.track_mut();
                        t.cues[i].beat = b;
                        let key = (t.cues[i].note.clone(), b);
                        t.sort_cues();
                        // keep editing the same cue after re-sorting
                        let ni = t.cues.iter().position(|c| c.note == key.0 && (c.beat - key.1).abs() < 1e-9);
                        self.tl.ctx_ruler = Some((beat, ni));
                    }
                });
                if is_section {
                    ui.label("A fine sezione:");
                    ui.horizontal(|ui| {
                        let c = &mut self.project.track_mut().cues[i];
                        for (k, n) in SECTION_END.iter().enumerate() {
                            ui.selectable_value(&mut c.at_end, k as u8, *n).on_hover_text(match k {
                                0 => "La riproduzione continua nella sezione successiva",
                                1 => "La riproduzione si ferma all'ultimo fotogramma della sezione",
                                _ => "La sezione ricomincia da capo",
                            });
                        }
                    });
                }
                ui.separator();
                if ui.button(if is_section { "Trasforma in nota" } else { "Trasforma in sezione" }).clicked() {
                    let c = &mut self.project.track_mut().cues[i];
                    c.section = !c.section;
                    ui.close_menu();
                }
                if ui.button("Vai qui").clicked() {
                    self.jump(b);
                    ui.close_menu();
                }
                if is_section && ui.button("Ripeti questa sezione").clicked() {
                    self.jump(b);
                    self.cmd_loop_section();
                    ui.close_menu();
                }
                if ui.button(egui::RichText::new("Elimina").color(Color32::from_rgb(240, 110, 100))).clicked() {
                    self.project.track_mut().cues.remove(i);
                    self.tl.ctx_ruler = None;
                    ui.close_menu();
                }
            }
        }
    }

    pub(crate) fn new_layer_menu_pub(&mut self, ui: &mut egui::Ui) {
        self.new_layer_menu(ui);
    }

    /// Right-click on an empty part of the timeline: a new layer of any kind, there.
    fn new_layer_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(220.0);
        let (beat, row) = self.tl.ctx_place.unwrap_or((self.beat, 0));
        ui.label(egui::RichText::new(format!("Nuovo layer qui · {}", bar_beat(beat))).strong());
        ui.separator();
        let pick = |filter: &str, exts: &[&str]| rfd::FileDialog::new().add_filter(filter, exts).pick_file();
        let mut file: Option<std::path::PathBuf> = None;
        let mut kind: Option<ModuleKind> = None;
        if ui.button("🎬  Video da file…").clicked() {
            file = pick("Video", crate::video::VIDEO_EXTS);
            ui.close_menu();
        }
        if ui.button("🖼  Immagine da file…").clicked() {
            file = pick("Immagini", crate::media::IMAGE_EXTS);
            ui.close_menu();
        }
        if ui.button("🔊  Audio da file…").clicked() {
            file = pick("Audio", crate::media::AUDIO_EXTS);
            if file.is_none() {
                kind = Some(ModuleKind::Audio);
            }
            ui.close_menu();
        }
        let cam = crate::live::webcam();
        let r = ui.add_enabled(cam.is_some(), egui::Button::new("📷  Webcam del portatile"));
        let r = match &cam {
            Some(c) => r.on_hover_text(format!("Ingresso live: {c}")),
            None => r.on_disabled_hover_text("Nessuna webcam trovata (Ingresso live › Aggiorna per cercare di nuovo)"),
        };
        if r.clicked() {
            if let Some(c) = cam {
                self.add_live_layer(&c, beat, row);
            }
            ui.close_menu();
        }
        // every input found: capture cards and cameras, NDI sources on the network
        let devs = crate::live::devices(false);
        let mut live_dev: Option<String> = None;
        for ndi in [false, true] {
            let title = if ndi { "📡  Ingresso NDI" } else { "📹  Ingresso live" };
            ui.menu_button(title, |ui| {
                ui.set_min_width(240.0);
                let list: Vec<&String> = devs.iter().filter(|d| d.starts_with(crate::live::NDI_PREFIX) == ndi).collect();
                if list.is_empty() {
                    let msg = if crate::live::searching() {
                        "ricerca…"
                    } else if ndi {
                        "Nessuna sorgente NDI in rete"
                    } else {
                        "Nessuna scheda o telecamera trovata"
                    };
                    ui.label(egui::RichText::new(msg).small().weak());
                }
                for d in list {
                    if ui.button(crate::live::label(d)).clicked() {
                        live_dev = Some(d.clone());
                        ui.close_menu();
                    }
                }
                ui.separator();
                let empty = if ndi { "Layer NDI vuoto (scegli dopo la sorgente)" } else { "Layer live vuoto (scegli dopo l'ingresso)" };
                if ui.button(empty).clicked() {
                    kind = Some(if ndi { ModuleKind::NdiInput } else { ModuleKind::LiveInput });
                    ui.close_menu();
                }
                let tip = if ndi { "Cerca di nuovo le sorgenti NDI in rete" } else { "Cerca di nuovo schede di acquisizione e webcam" };
                if ui.button("🔄  Aggiorna").on_hover_text(tip).clicked() {
                    crate::live::devices(true);
                }
            });
        }
        if let Some(d) = live_dev {
            self.add_live_layer(&d, beat, row);
        }
        ui.separator();
        for k in ModuleKind::ALL {
            if k.is_live() {
                continue; // in the two input menus above
            }
            if k == ModuleKind::Audio {
                continue;
            }
            let c = k.colour();
            let label = if k == ModuleKind::Video { "Video (clip interna)".to_string() } else { k.label().to_string() };
            if ui.button(egui::RichText::new(format!("■  {label}")).color(Color32::from_rgb(c[0], c[1], c[2]))).clicked() {
                kind = Some(k);
                ui.close_menu();
            }
        }
        if let Some(f) = file {
            self.import_files(vec![f], Some((beat, row)));
        } else if let Some(k) = kind {
            self.add_layer_at(k, beat, row);
        }
    }

    fn layer_menu(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.tl.ctx_layer else {
            self.new_layer_menu(ui);
            return;
        };
        let Some(l) = self.project.track().find(id).cloned() else {
            ui.close_menu();
            return;
        };
        let multi = self.selected.len() > 1;
        ui.label(egui::RichText::new(if multi { "Più layer - Opzioni".to_string() } else { format!("{} - Opzioni", l.name) }).strong());
        ui.separator();
        if !multi {
            ui.horizontal(|ui| {
                ui.label("Rinomina:");
                let r = ui.text_edit_singleline(&mut self.tl.rename);
                if r.lost_focus() && !self.tl.rename.trim().is_empty() {
                    let n = self.tl.rename.trim().to_string();
                    if let Some(l) = self.project.track_mut().find_mut(id) {
                        l.name = n;
                    }
                }
            });
        }
        let sel = self.selected.clone();
        let all = |app: &App, f: &dyn Fn(&Layer) -> bool| app.project.track().layers.iter().filter(|l| sel.contains(&l.id)).all(f);
        ui.horizontal(|ui| {
            if ui.button("Sposta su").clicked() {
                self.move_in_stack(id, MoveTo::Up);
            }
            if ui.button("Sposta giù").clicked() {
                self.move_in_stack(id, MoveTo::Down);
            }
            if ui.button("In cima").clicked() {
                self.move_in_stack(id, MoveTo::Top);
            }
            if ui.button("In fondo").clicked() {
                self.move_in_stack(id, MoveTo::Bottom);
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Dividi qui").clicked() {
                self.split_selected();
                ui.close_menu();
            }
            if ui.button("Copia").clicked() {
                self.copy_selected();
                ui.close_menu();
            }
            if ui.button("Duplica").clicked() {
                self.duplicate_selected();
                ui.close_menu();
            }
            if ui.button("Elimina").clicked() {
                self.delete_selected();
                ui.close_menu();
            }
        });
        ui.separator();
        let muted = all(self, &|l| !l.render);
        let isolated = all(self, &|l| l.isolated);
        let disabled = all(self, &|l| !l.enabled);
        let locked = all(self, &|l| l.locked);
        let anchored = all(self, &|l| l.anchored);
        let mut apply = |f: &dyn Fn(&mut Layer)| {
            for l in self.project.track_mut().layers.iter_mut() {
                if sel.contains(&l.id) {
                    f(l);
                }
            }
        };
        if ui.button(if muted { "Un-mute" } else { "Mute" }).on_hover_text("Puoi anche tenere premuto M e cliccare sul layer").clicked() {
            apply(&|l| l.render = muted);
        }
        if ui.button(if isolated { "De-isola" } else { "Isola" }).on_hover_text("Puoi anche tenere premuto I e cliccare sul layer").clicked() {
            apply(&|l| l.isolated = !isolated);
        }
        if ui.button(if disabled { "Abilita" } else { "Disabilita" }).on_hover_text("Puoi anche tenere premuto D e cliccare sul layer").clicked() {
            apply(&|l| l.enabled = disabled);
        }
        if ui.button(if locked { "Sblocca" } else { "Blocca" }).on_hover_text("I layer bloccati non si possono trascinare, ridimensionare o riordinare").clicked() {
            apply(&|l| l.locked = !locked);
        }
        if ui
            .button(if anchored { "Sgancia" } else { "Ancora" })
            .on_hover_text("I layer ancorati non si spostano nel tempo né si ridimensionano, ma i parametri restano modificabili")
            .clicked()
        {
            apply(&|l| l.anchored = !anchored);
        }
        if ui.button("Adatta al contenuto").on_hover_text("Allunga o accorcia il layer fino all'ultimo keyframe").clicked() {
            apply(&|l| {
                let last = l.key_times().last().copied().unwrap_or(0.0);
                if last > MIN_LEN && !l.locked && !l.anchored {
                    l.length = last;
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Vai all'inizio").clicked() {
                self.jump(l.start);
                ui.close_menu();
            }
            if ui.button("Vai alla fine").clicked() {
                self.jump(l.end());
                ui.close_menu();
            }
            if ui.button("Apri editor").clicked() {
                self.editors = vec![id];
                ui.close_menu();
            }
        });
    }
}
