//! "Anteprima schermi": every stage screen and projector output as a tile at its real pixel
//! size, laid out freely by dragging, with snapping to a grid and to the other tiles' edges.

use crate::app::{App, StageSel};
use crate::model::*;
use eframe::egui;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;

pub const GRID_SIZES: &[f32] = &[8.0, 16.0, 32.0, 64.0, 120.0, 240.0];

pub struct PreviewState {
    /// Tile being dragged: key, its position when the drag started, where the mouse was.
    pub drag: Option<(u32, [f32; 2], Pos2)>,
    /// Zoom and pan set by the person (screen points per pixel, offset from the view's corner);
    /// None = fit everything automatically.
    pub cam: Option<(f32, Vec2)>,
    /// Dragging the empty background moves the view.
    pub panning: bool,
    /// Zoom asked for by a toolbar button (applied once the view is known; 0 = 100%).
    pub zoom_req: Option<f32>,
    /// Zoom shown in the toolbar, in percent.
    pub zoom_pct: f32,
    pub snap_grid: bool,
    pub snap_edges: bool,
    pub grid: f32,
    pub show_grid: bool,
    /// Edges the dragged tile is snapped to (workspace x and y), drawn as guides.
    guides: (Vec<f32>, Vec<f32>),
    pub selected: Option<u32>,
    /// Dragging edits the regions' input (true) or moves the screen tiles (false).
    pub edit_regions: bool,
}

impl Default for PreviewState {
    fn default() -> Self {
        PreviewState { drag: None, cam: None, panning: false, zoom_req: None, zoom_pct: 100.0, snap_grid: false, snap_edges: true, grid: 32.0, show_grid: true, guides: (vec![], vec![]), selected: None, edit_regions: true }
    }
}

const GAP_X: f32 = 80.0;
const GAP_Y: f32 = 140.0;

/// Default arrangement: rows of tiles, left to right, at their real sizes.
fn auto_layout(sources: &[Screen]) -> HashMap<u32, [f32; 2]> {
    let area: f32 = sources.iter().map(|s| s.resolution[0] as f32 * s.resolution[1] as f32).sum();
    let max_w = sources.iter().map(|s| s.resolution[0] as f32).fold(0.0, f32::max);
    let width = max_w.max(area.sqrt() * 1.8);
    let (mut x, mut y, mut row_h) = (0.0f32, 0.0f32, 0.0f32);
    let mut out = HashMap::new();
    for s in sources {
        let (w, h) = (s.resolution[0] as f32, s.resolution[1] as f32);
        if x > 0.0 && x + w > width {
            x = 0.0;
            y += row_h + GAP_Y;
            row_h = 0.0;
        }
        out.insert(s.id, [x, y]);
        x += w + GAP_X;
        row_h = row_h.max(h);
    }
    out
}

/// Snap a tile at `p` of size `size`: to other tiles' edges (both sides of each), then to the grid.
fn snap(p: [f32; 2], size: [f32; 2], others: &[([f32; 2], [f32; 2])], st: &PreviewState, thr: f32) -> ([f32; 2], Vec<f32>, Vec<f32>) {
    let mut out = p;
    let mut gx = vec![];
    let mut gy = vec![];
    let mut done = [false, false];
    if st.snap_edges {
        for axis in 0..2 {
            let mut best: Option<(f32, f32)> = None; // (delta, guide)
            for (op, os) in others {
                let targets = [op[axis], op[axis] + os[axis]];
                let mine = [p[axis], p[axis] + size[axis]];
                for t in targets {
                    for m in mine {
                        let d = t - m;
                        if d.abs() < thr && best.map(|b| d.abs() < b.0.abs()).unwrap_or(true) {
                            best = Some((d, t));
                        }
                    }
                }
            }
            if let Some((d, t)) = best {
                out[axis] = p[axis] + d;
                done[axis] = true;
                if axis == 0 {
                    gx.push(t);
                } else {
                    gy.push(t);
                }
            }
        }
    }
    if st.snap_grid && st.grid > 0.0 {
        for axis in 0..2 {
            if !done[axis] {
                out[axis] = (out[axis] / st.grid).round() * st.grid;
            }
        }
    }
    if !st.snap_grid {
        out = [out[0].round(), out[1].round()];
    }
    (out, gx, gy)
}

impl App {
    pub fn outputs_view(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(22, 23, 27));
        let sources = self.region_sources();
        if sources.is_empty() {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "Nessuno schermo", egui::FontId::proportional(14.0), Color32::GRAY);
            return;
        }

        // ---- toolbar: snapping options
        let bar = Rect::from_min_size(rect.min + Vec2::new(14.0, 6.0), Vec2::new(rect.width() - 28.0, 54.0));
        let mut auto = false;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar), |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Trascina:").strong());
                ui.selectable_value(&mut self.pv.edit_regions, true, "Regioni").on_hover_text("Trascinare cambia la parte di schermo presa dalle regioni (riquadri colorati)");
                ui.selectable_value(&mut self.pv.edit_regions, false, "Schermi").on_hover_text("Trascinare sposta i riquadri degli schermi");
                ui.separator();
                ui.label(egui::RichText::new("Aggancio:").strong());
                ui.toggle_value(&mut self.pv.snap_edges, "Bordi");
                ui.toggle_value(&mut self.pv.snap_grid, "Griglia");
                egui::ComboBox::from_id_salt("pv_grid").selected_text(format!("{} px", self.pv.grid)).width(70.0).show_ui(ui, |ui| {
                    for g in GRID_SIZES {
                        ui.selectable_value(&mut self.pv.grid, *g, format!("{g} px"));
                    }
                });
                ui.checkbox(&mut self.pv.show_grid, "Mostra");
            });
            ui.horizontal(|ui| {
                auto = ui.button("Disponi automaticamente").clicked();
                ui.separator();
                ui.label(egui::RichText::new("Vista:").strong());
                if ui.button("Adatta").on_hover_text("Mostra tutti gli schermi (anche doppio clic sul vuoto)").clicked() {
                    self.pv.cam = None;
                }
                if ui.button("100%").on_hover_text("Un pixel dello schermo = un pixel del monitor").clicked() {
                    self.pv.zoom_req = Some(0.0);
                }
                if ui.button("−").on_hover_text("Zoom indietro (anche rotella)").clicked() {
                    self.pv.zoom_req = Some(0.8);
                }
                if ui.button("+").on_hover_text("Zoom avanti (anche rotella)").clicked() {
                    self.pv.zoom_req = Some(1.25);
                }
                ui.label(egui::RichText::new(format!("{:.0}%", self.pv.zoom_pct)).monospace());
            });
        });
        // help line under the view
        painter.text(
            Pos2::new(rect.left() + 14.0, rect.bottom() - 6.0),
            egui::Align2::LEFT_BOTTOM,
            "doppio clic su uno schermo: nuova regione · rotella: zoom · destro/centrale o trascina sul vuoto: muovi · doppio clic sul vuoto: adatta",
            egui::FontId::proportional(11.0),
            Color32::from_gray(110),
        );
        if auto {
            self.project.preview_layout.clear();
            self.pv.cam = None;
        }

        // ---- positions (saved ones, or the automatic arrangement)
        let auto_pos = auto_layout(&sources);
        let pos_of = |app: &App, k: u32| -> [f32; 2] { app.project.preview_layout.get(&k).copied().or_else(|| auto_pos.get(&k).copied()).unwrap_or([0.0, 0.0]) };
        let tiles: Vec<(Screen, [f32; 2], [f32; 2])> = sources
            .iter()
            .map(|s| (s.clone(), pos_of(self, s.id), [s.resolution[0] as f32, s.resolution[1] as f32]))
            .collect();

        let work = Rect::from_min_max(rect.min + Vec2::new(14.0, 72.0), rect.max - Vec2::new(14.0, 26.0));
        let fit = {
            {
                let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for (_, p, s) in &tiles {
                    x0 = x0.min(p[0]);
                    y0 = y0.min(p[1]);
                    x1 = x1.max(p[0] + s[0]);
                    y1 = y1.max(p[1] + s[1] + 60.0);
                }
                let bw = (x1 - x0).max(1.0);
                let bh = (y1 - y0).max(1.0);
                let sc = (work.width() / bw).min(work.height() / bh) * 0.96;
                let o = work.center() - Vec2::new((x0 + x1) * 0.5, (y0 + y1) * 0.5) * sc;
                (sc, o)
            }
        };

        // ---- navigation: the view is fitted automatically until you zoom or move it
        let resp = ui.interact(work, ui.id().with("preview_tiles"), Sense::click_and_drag());
        if self.screenshot.is_some() && self.pv.cam.is_none() {
            // test switch: start zoomed in around the middle
            if let Some(z) = std::env::var("PALCO_PV_ZOOM").ok().and_then(|z| z.parse::<f32>().ok()) {
                let c = work.center();
                let o = c - (c - fit.1) * z;
                self.pv.cam = Some((fit.0 * z, o - work.min));
            }
        }
        let (mut scale, mut origin) = match self.pv.cam {
            Some((s, off)) => (s, work.min + off),
            None => fit,
        };
        if resp.hovered() {
            let (scroll, pinch, mouse) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta(), i.pointer.hover_pos()));
            let f = (scroll * 0.0015).exp() * pinch;
            if (f - 1.0).abs() > 1e-4 {
                let m = mouse.unwrap_or(work.center());
                let ns = (scale * f).clamp(0.005, 8.0);
                origin = m - (m - origin) * (ns / scale);
                scale = ns;
                self.pv.cam = Some((scale, origin - work.min));
            }
        }
        let pan_button = resp.dragged_by(egui::PointerButton::Secondary) || resp.dragged_by(egui::PointerButton::Middle);
        if pan_button || (self.pv.panning && resp.dragged_by(egui::PointerButton::Primary)) {
            origin += resp.drag_delta();
            self.pv.cam = Some((scale, origin - work.min));
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if resp.drag_stopped() {
            self.pv.panning = false;
        }
        // zoom requested from the toolbar buttons (0 = 100%, one image pixel per monitor pixel)
        let ppp = ui.ctx().pixels_per_point();
        let zoom_by = self.pv.zoom_req.take().map(|z| if z == 0.0 { 1.0 / ppp / scale } else { z });
        self.pv.zoom_pct = scale * ppp * 100.0;
        if let Some(f) = zoom_by {
            let c = work.center();
            let ns = (scale * f).clamp(0.005, 8.0);
            origin = c - (c - origin) * (ns / scale);
            scale = ns;
            self.pv.cam = Some((scale, origin - work.min));
        }

        let to_screen = |p: [f32; 2]| origin + Vec2::new(p[0], p[1]) * scale;
        let tile_rect = |p: [f32; 2], s: [f32; 2]| Rect::from_min_size(to_screen(p), Vec2::new(s[0], s[1]) * scale);

        // ---- grid
        let wp = painter.with_clip_rect(work);
        if self.pv.show_grid && self.pv.grid > 0.0 {
            // when the squares are tiny on screen, draw every n-th line so it stays readable
            let k = (8.0 / (self.pv.grid * scale)).ceil().max(1.0);
            let g = self.pv.grid * k;
            let gx0 = ((work.left() - origin.x) / scale / g).floor() as i64;
            let gx1 = ((work.right() - origin.x) / scale / g).ceil() as i64;
            let gy0 = ((work.top() - origin.y) / scale / g).floor() as i64;
            let gy1 = ((work.bottom() - origin.y) / scale / g).ceil() as i64;
            if (gx1 - gx0) < 600 && (gy1 - gy0) < 600 {
                let c = Color32::from_rgb(32, 34, 40);
                for i in gx0..=gx1 {
                    let x = origin.x + i as f32 * g * scale;
                    wp.line_segment([Pos2::new(x, work.top()), Pos2::new(x, work.bottom())], Stroke::new(1.0_f32, c));
                }
                for j in gy0..=gy1 {
                    let y = origin.y + j as f32 * g * scale;
                    wp.line_segment([Pos2::new(work.left(), y), Pos2::new(work.right(), y)], Stroke::new(1.0_f32, c));
                }
            }
        }

        // ---- interaction
        let hit = |p: Pos2| tiles.iter().rev().find(|(_, tp, ts)| tile_rect(*tp, *ts).contains(p)).map(|(s, _, _)| s.id);
        // ---- regions of the current virtual output, drawn on their screens (input mapping)
        let feed_regions: Vec<(usize, Region)> = self
            .project
            .feeds
            .iter()
            .find(|f| f.id == self.map.feed)
            .map(|f| f.regions.iter().cloned().enumerate().collect())
            .unwrap_or_default();
        let tile_of = |app: &App, k: u32| -> Option<Rect> { tiles.iter().find(|t| t.0.id == k).map(|t| tile_rect(pos_of(app, k), t.2)) };
        let in_rect = |app: &App, r: &Region| -> Option<Rect> {
            let t = tile_of(app, r.source)?;
            Some(Rect::from_min_size(
                t.min + Vec2::new(r.input[0] * t.width(), r.input[1] * t.height()),
                Vec2::new(r.input[2] * t.width(), r.input[3] * t.height()),
            ))
        };
        let mut region_drag_started = false;
        if resp.drag_started_by(egui::PointerButton::Primary) && self.pv.edit_regions {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                // the selected region's corners first, then any region under the mouse
                let mut found: Option<(usize, u8)> = None;
                if let Some(ri) = self.map.region {
                    if let Some((_, r)) = feed_regions.iter().find(|(i, _)| *i == ri) {
                        if let Some(rr) = in_rect(self, r) {
                            if let Some(hd) = crate::outputs::handle_at(rr, p) {
                                found = Some((ri, hd));
                            }
                        }
                    }
                }
                if found.is_none() {
                    if let Some((i, _)) = feed_regions.iter().rev().find(|(_, r)| in_rect(self, r).map(|rr| rr.contains(p)).unwrap_or(false)) {
                        found = Some((*i, 0));
                    }
                }
                if let Some((ri, hd)) = found {
                    let r = &feed_regions.iter().find(|(i, _)| *i == ri).unwrap().1;
                    let res = tiles.iter().find(|t| t.0.id == r.source).map(|t| t.2).unwrap_or([1.0, 1.0]);
                    self.map.region = Some(ri);
                    self.map.drag = Some(crate::outputs::MapDrag {
                        view: crate::outputs::DragView::Input,
                        handle: hd,
                        start: [r.input[0] * res[0], r.input[1] * res[1], r.input[2] * res[0], r.input[3] * res[1]],
                        origin: p,
                    });
                    if self.pv.cam.is_none() {
                        self.pv.cam = Some((scale, origin - work.min));
                    }
                    region_drag_started = true;
                }
            }
        }
        if resp.dragged() {
            if let (Some(d), Some(p), Some(ri)) = (self.map.drag, resp.interact_pointer_pos(), self.map.region) {
                if d.view == crate::outputs::DragView::Input {
                    if let Some(fi) = self.project.feeds.iter().position(|f| f.id == self.map.feed) {
                        if let Some(src) = self.project.feeds[fi].regions.get(ri).map(|r| r.source) {
                            let res = tiles.iter().find(|t| t.0.id == src).map(|t| t.2).unwrap_or([1.0, 1.0]);
                            let delta = (p - d.origin) / scale;
                            let mut n = crate::outputs::apply_drag(d.handle, d.start, delta, 1.0);
                            if self.map.snap {
                                n = crate::outputs::snap_rect(d.handle, n, &[0.0, res[0] * 0.5, res[0]], &[0.0, res[1] * 0.5, res[1]], 10.0 / scale);
                            }
                            n[2] = n[2].min(res[0]);
                            n[3] = n[3].min(res[1]);
                            n[0] = n[0].clamp(0.0, res[0] - n[2]);
                            n[1] = n[1].clamp(0.0, res[1] - n[3]);
                            self.project.feeds[fi].regions[ri].input = [n[0] / res[0], n[1] / res[1], n[2] / res[0], n[3] / res[1]];
                        }
                    }
                }
            }
        }
        if resp.drag_stopped() && self.map.drag.map(|d| d.view == crate::outputs::DragView::Input).unwrap_or(false) {
            self.map.drag = None;
        }

        if resp.drag_started_by(egui::PointerButton::Primary) && !region_drag_started {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                if hit(p).is_none() || self.pv.edit_regions {
                    self.pv.panning = hit(p).is_none();
                }
                if let (Some(k), false) = (hit(p), self.pv.edit_regions) {
                    // fix every tile where it is now, so only the dragged one moves
                    for (s, tp, _) in &tiles {
                        self.project.preview_layout.entry(s.id).or_insert(*tp);
                    }
                    let start = self.project.preview_layout[&k];
                    self.pv.drag = Some((k, start, p));
                    // keep the view still while the tile moves
                    self.pv.cam = Some((scale, origin - work.min));
                    self.pv.selected = Some(k);
                }
            }
        }
        if resp.dragged() {
            if let (Some((k, start, from)), Some(p)) = (self.pv.drag, resp.interact_pointer_pos()) {
                let d = (p - from) / scale;
                let raw = [start[0] + d.x, start[1] + d.y];
                let size = tiles.iter().find(|t| t.0.id == k).map(|t| t.2).unwrap_or([1.0, 1.0]);
                let others: Vec<([f32; 2], [f32; 2])> = tiles.iter().filter(|t| t.0.id != k).map(|t| (self.project.preview_layout.get(&t.0.id).copied().unwrap_or(t.1), t.2)).collect();
                let (np, gx, gy) = snap(raw, size, &others, &self.pv, 12.0 / scale);
                self.project.preview_layout.insert(k, np);
                self.pv.guides = (gx, gy);
            }
        }
        if resp.drag_stopped() {
            self.pv.drag = None;
            self.pv.guides = (vec![], vec![]);
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.pv.selected = hit(p);
                if let Some(k) = self.pv.selected {
                    self.stage_sel = if k >= PROJECTOR_SOURCE { StageSel::Projector(k - PROJECTOR_SOURCE) } else { StageSel::Screen(k) };
                }
            }
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                match hit(p) {
                    None => self.pv.cam = None,
                    Some(k) => {
                        // a new region of the current virtual output, taking this whole screen
                        let src = sources.iter().find(|s| s.id == k).cloned();
                        if let (Some(s), Some(fi)) = (src, self.project.feeds.iter().position(|f| f.id == self.map.feed)) {
                            self.project.feeds[fi].regions.push(Region::full(&s, 0.0, 0.0));
                            self.map.region = Some(self.project.feeds[fi].regions.len() - 1);
                            self.status = format!("Nuova regione da «{}»", s.name);
                        }
                    }
                }
            }
        }
        if let Some(hp) = resp.hover_pos() {
            if hit(hp).is_some() {
                ui.ctx().set_cursor_icon(if self.pv.drag.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
        }
        // arrow keys nudge the selected tile
        if let Some(k) = self.pv.selected {
            if resp.hovered() && !ui.ctx().wants_keyboard_input() {
                let (l, r, u, dn, sh) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::ArrowLeft),
                        i.key_pressed(egui::Key::ArrowRight),
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::ArrowDown),
                        i.modifiers.shift,
                    )
                });
                if l || r || u || dn {
                    for (s, tp, _) in &tiles {
                        self.project.preview_layout.entry(s.id).or_insert(*tp);
                    }
                    let step = if sh { 10.0 } else if self.pv.snap_grid { self.pv.grid } else { 1.0 };
                    if let Some(p) = self.project.preview_layout.get_mut(&k) {
                        if l {
                            p[0] -= step;
                        }
                        if r {
                            p[0] += step;
                        }
                        if u {
                            p[1] -= step;
                        }
                        if dn {
                            p[1] += step;
                        }
                    }
                }
            }
        }

        // ---- tiles (positions read again, so a drag shows at once)
        for (s, _, size) in &tiles {
            let p = pos_of(self, s.id);
            let r = tile_rect(p, *size);
            let is_proj = s.id >= PROJECTOR_SOURCE;
            if let Some(t) = self.tex_ids.get(&s.id) {
                wp.image(*t, r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
            let selected = self.pv.selected == Some(s.id)
                || if is_proj { self.stage_sel == StageSel::Projector(s.id - PROJECTOR_SOURCE) } else { self.stage_sel == StageSel::Screen(s.id) };
            let edge = if is_proj { Color32::from_rgb(150, 110, 200) } else { Color32::from_gray(80) };
            wp.rect_stroke(
                r,
                0.0,
                Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, if selected { Color32::from_rgb(255, 160, 40) } else { edge }),
                egui::StrokeKind::Outside,
            );
            let caption = if is_proj { format!("Uscita {}  ·  {}×{}", s.name, s.resolution[0], s.resolution[1]) } else { format!("{}  ·  {}×{}", s.name, s.resolution[0], s.resolution[1]) };
            let cap_clip = Rect::from_min_max(Pos2::new(r.left(), r.bottom()), Pos2::new(r.right().max(r.left() + 40.0), r.bottom() + 18.0)).intersect(work);
            painter.with_clip_rect(cap_clip).text(Pos2::new(r.left(), r.bottom() + 3.0), egui::Align2::LEFT_TOP, caption, egui::FontId::proportional(11.0), Color32::from_gray(170));
            if self.pv.drag.map(|d| d.0) == Some(s.id) {
                wp.text(
                    Pos2::new(r.left(), r.top() - 3.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("x {:.0}  y {:.0}", p[0], p[1]),
                    egui::FontId::monospace(11.0),
                    Color32::from_rgb(255, 190, 110),
                );
            }
            if is_proj {
                if self.proj_hits.get(&s.id).copied().unwrap_or(0) == 0 && r.width() > 150.0 {
                    wp.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        "Non illumina nessuna\nsuperficie di proiezione",
                        egui::FontId::proportional(11.0),
                        Color32::from_rgb(220, 180, 110),
                    );
                }
                continue;
            }
            // label of a visible test pattern layer
            let t = self.project.track();
            let lab = t.layers.iter().any(|l| {
                l.kind == ModuleKind::TestPattern
                    && l.enabled
                    && l.render
                    && l.active_at(self.beat)
                    && l.maps_to(s.id)
                    && l.value("label", self.beat - l.start).i() == 1
            });
            if lab {
                wp.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}\n{}×{}", s.name, s.resolution[0], s.resolution[1]),
                    egui::FontId::proportional((r.height() * 0.08).clamp(10.0, 28.0)),
                    Color32::WHITE,
                );
            }
        }
        // input of each region of the current virtual output, on its screen
        let feed_regions_now: Vec<(usize, Region)> = self
            .project
            .feeds
            .iter()
            .find(|f| f.id == self.map.feed)
            .map(|f| f.regions.iter().cloned().enumerate().collect())
            .unwrap_or_default();
        for (i, r) in &feed_regions_now {
            let Some(rr) = in_rect(self, r) else { continue };
            let c = crate::outputs::REGION_COLOURS[i % crate::outputs::REGION_COLOURS.len()];
            let sel = self.map.region == Some(*i);
            if sel {
                if let Some(t) = tile_of(self, r.source) {
                    let shade = Color32::from_black_alpha(120);
                    for part in [
                        Rect::from_min_max(t.min, Pos2::new(t.right(), rr.top())),
                        Rect::from_min_max(Pos2::new(t.left(), rr.bottom()), t.max),
                        Rect::from_min_max(Pos2::new(t.left(), rr.top()), Pos2::new(rr.left(), rr.bottom())),
                        Rect::from_min_max(Pos2::new(rr.right(), rr.top()), Pos2::new(t.right(), rr.bottom())),
                    ] {
                        if part.is_positive() {
                            wp.rect_filled(part, 0.0, shade);
                        }
                    }
                }
            }
            wp.rect_stroke(rr, 0.0, Stroke::new(if sel { 2.0_f32 } else { 1.0_f32 }, if sel { c } else { c.gamma_multiply(0.7) }), egui::StrokeKind::Middle);
            wp.text(rr.left_top() + Vec2::new(3.0, 2.0), egui::Align2::LEFT_TOP, format!("{}", i + 1), egui::FontId::proportional(12.0), c);
            if sel && self.pv.edit_regions {
                crate::outputs::draw_handles(&wp, rr, c);
            }
        }

        // snapping guides
        let gc = Color32::from_rgb(80, 200, 255);
        for x in &self.pv.guides.0 {
            let sx = origin.x + x * scale;
            wp.line_segment([Pos2::new(sx, work.top()), Pos2::new(sx, work.bottom())], Stroke::new(1.0_f32, gc));
        }
        for y in &self.pv.guides.1 {
            let sy = origin.y + y * scale;
            wp.line_segment([Pos2::new(work.left(), sy), Pos2::new(work.right(), sy)], Stroke::new(1.0_f32, gc));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_neighbour_edge() {
        let st = PreviewState::default(); // edges on, grid off
        // other tile at x 0..576; we drop ours at x=580 (4 px from its right edge)
        let others = vec![([0.0, 0.0], [576.0, 1008.0])];
        let (p, gx, _) = snap([580.0, 3.0], [576.0, 1008.0], &others, &st, 12.0);
        assert_eq!(p, [576.0, 0.0]);
        assert_eq!(gx, vec![576.0]);
    }

    #[test]
    fn snaps_to_grid_when_no_edge_near() {
        let mut st = PreviewState::default();
        st.snap_grid = true;
        st.grid = 32.0;
        let (p, _, _) = snap([1000.0, 47.0], [100.0, 100.0], &[], &st, 12.0);
        assert_eq!(p, [992.0, 32.0]);
    }

    #[test]
    fn free_move_keeps_whole_pixels() {
        let mut st = PreviewState::default();
        st.snap_edges = false;
        let (p, _, _) = snap([10.4, 20.6], [100.0, 100.0], &[], &st, 12.0);
        assert_eq!(p, [10.0, 21.0]);
    }
}
