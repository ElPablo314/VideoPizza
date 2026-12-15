//! Video outputs. Virtual outputs ("feeds") are canvases of their own resolution made of
//! regions: a part of a stage screen (input mapping) placed, scaled and turned on the
//! output (output mapping). Each real display of the graphics card shows one virtual output.

use crate::app::App;
use crate::displays::{self, DisplayInfo};
use crate::model::*;
use eframe::egui;
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
pub enum OutTab {
    /// "Gestione uscite": real displays of the graphics card and NDI.
    Displays,
    /// "Mapping": the screens canvas (input) and the virtual outputs (output) together.
    Mapping,
}

#[derive(Clone, Copy, PartialEq)]
pub enum DragView {
    Input,
    Output,
    Keystone,
    Warp,
    Point,
}

/// What dragging in the output view changes.
#[derive(Clone, Copy, PartialEq)]
pub enum EditMode {
    Place,
    Keystone,
    Warp,
    Points,
}

/// handle: 0 move, 1 top-left, 2 top-right, 3 bottom-right, 4 bottom-left.
#[derive(Clone, Copy)]
pub struct MapDrag {
    pub view: DragView,
    pub handle: u8,
    pub start: [f32; 4],
    pub origin: Pos2,
}

pub struct MapState {
    pub tab: OutTab,
    pub feed: u32,
    pub region: Option<usize>,
    pub drag: Option<MapDrag>,
    pub snap: bool,
    pub edit: EditMode,
    /// Selected point of the point correction.
    pub point: Option<usize>,
    /// Zoom and pan of the output view (1 and zero: the whole output fits).
    pub out_zoom: f32,
    pub out_pan: Vec2,
}

impl Default for MapState {
    fn default() -> Self {
        MapState { tab: OutTab::Mapping, feed: 0, region: None, drag: None, snap: true, edit: EditMode::Place, point: None, out_zoom: 1.0, out_pan: Vec2::ZERO }
    }
}

pub const REGION_COLOURS: [Color32; 6] = [
    Color32::from_rgb(255, 160, 40),
    Color32::from_rgb(80, 200, 255),
    Color32::from_rgb(130, 230, 110),
    Color32::from_rgb(240, 100, 200),
    Color32::from_rgb(250, 230, 80),
    Color32::from_rgb(170, 140, 255),
];

const RESOLUTIONS: &[(&str, [u32; 2])] = &[
    ("HD 1280×720", [1280, 720]),
    ("Full HD 1920×1080", [1920, 1080]),
    ("WUXGA 1920×1200", [1920, 1200]),
    ("2K 2560×1440", [2560, 1440]),
    ("4K UHD 3840×2160", [3840, 2160]),
    ("DCI 4K 4096×2160", [4096, 2160]),
];

pub fn fit_rect(area: Rect, aspect: f32) -> Rect {
    let (w, h) = if area.width() / area.height().max(1.0) > aspect { (area.height() * aspect, area.height()) } else { (area.width(), area.width() / aspect) };
    Rect::from_center_size(area.center(), Vec2::new(w, h))
}

/// Draw a virtual output into `area` (which has the output's proportions).
pub fn paint_feed(painter: &egui::Painter, area: Rect, feed: &Feed, srcs: &HashMap<u32, (egui::TextureId, f32)>) {
    let sx = area.width() / feed.resolution[0].max(1) as f32;
    let sy = area.height() / feed.resolution[1].max(1) as f32;
    for r in &feed.regions {
        let Some((tex, fade)) = srcs.get(&r.source) else { continue };
        // a grid mesh carries the keystone / warp / point correction
        let (n, verts) = crate::warp::region_mesh(r);
        let col = Color32::WHITE.gamma_multiply((r.opacity * fade).clamp(0.0, 1.0));
        let mut mesh = egui::Mesh::with_texture(*tex);
        for (p, uv) in &verts {
            mesh.vertices.push(egui::epaint::Vertex { pos: area.min + Vec2::new(p[0] * sx, p[1] * sy), uv: Pos2::new(uv[0], uv[1]), color: col });
        }
        let row = (n + 1) as u32;
        for j in 0..n as u32 {
            for i in 0..n as u32 {
                let a = j * row + i;
                mesh.add_triangle(a, a + 1, a + row + 1);
                mesh.add_triangle(a, a + row + 1, a + row);
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

pub fn apply_drag(handle: u8, s: [f32; 4], d: Vec2, min: f32) -> [f32; 4] {
    let (mut x0, mut y0, mut x1, mut y1) = (s[0], s[1], s[0] + s[2], s[1] + s[3]);
    match handle {
        0 => {
            x0 += d.x;
            x1 += d.x;
            y0 += d.y;
            y1 += d.y;
        }
        1 => {
            x0 = (x0 + d.x).min(x1 - min);
            y0 = (y0 + d.y).min(y1 - min);
        }
        2 => {
            x1 = (x1 + d.x).max(x0 + min);
            y0 = (y0 + d.y).min(y1 - min);
        }
        3 => {
            x1 = (x1 + d.x).max(x0 + min);
            y1 = (y1 + d.y).max(y0 + min);
        }
        _ => {
            x0 = (x0 + d.x).min(x1 - min);
            y1 = (y1 + d.y).max(y0 + min);
        }
    }
    [x0, y0, x1 - x0, y1 - y0]
}

/// Snap the moved edges to the nearest target within `thr`, and to whole pixels.
pub fn snap_rect(handle: u8, r: [f32; 4], xs: &[f32], ys: &[f32], thr: f32) -> [f32; 4] {
    let near = |v: f32, t: &[f32]| t.iter().copied().filter(|x| (x - v).abs() < thr).min_by(|a, b| (a - v).abs().partial_cmp(&(b - v).abs()).unwrap());
    let (mut x0, mut y0, mut x1, mut y1) = (r[0], r[1], r[0] + r[2], r[1] + r[3]);
    if handle == 0 {
        let (w, h) = (r[2], r[3]);
        let dx = [near(x0, xs).map(|t| t - x0), near(x1, xs).map(|t| t - x1)].into_iter().flatten().min_by(|a, b| a.abs().partial_cmp(&b.abs()).unwrap());
        let dy = [near(y0, ys).map(|t| t - y0), near(y1, ys).map(|t| t - y1)].into_iter().flatten().min_by(|a, b| a.abs().partial_cmp(&b.abs()).unwrap());
        x0 = (x0 + dx.unwrap_or(0.0)).round();
        y0 = (y0 + dy.unwrap_or(0.0)).round();
        return [x0, y0, w.round(), h.round()];
    }
    let moves_left = handle == 1 || handle == 4;
    let moves_top = handle == 1 || handle == 2;
    if moves_left {
        x0 = near(x0, xs).unwrap_or(x0);
    } else {
        x1 = near(x1, xs).unwrap_or(x1);
    }
    if moves_top {
        y0 = near(y0, ys).unwrap_or(y0);
    } else {
        y1 = near(y1, ys).unwrap_or(y1);
    }
    let (x0, y0, x1, y1) = (x0.round(), y0.round(), x1.round(), y1.round());
    [x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0)]
}

pub fn handle_at(r: Rect, p: Pos2) -> Option<u8> {
    let cs = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    cs.iter().position(|c| c.distance(p) < 9.0).map(|i| i as u8 + 1)
}

pub fn draw_handles(painter: &egui::Painter, r: Rect, c: Color32) {
    for p in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] {
        painter.rect_filled(Rect::from_center_size(p, Vec2::splat(9.0)), 0.0, c);
        painter.rect_stroke(Rect::from_center_size(p, Vec2::splat(9.0)), 0.0, Stroke::new(1.0_f32, Color32::BLACK), egui::StrokeKind::Inside);
    }
}

fn checker(painter: &egui::Painter, r: Rect) {
    painter.rect_filled(r, 0.0, Color32::from_rgb(12, 12, 14));
    let step = 16.0;
    let mut y = r.top();
    let mut row = 0;
    while y < r.bottom() {
        let mut x = r.left() + if row % 2 == 0 { 0.0 } else { step };
        while x < r.right() {
            let c = Rect::from_min_max(Pos2::new(x, y), Pos2::new((x + step).min(r.right()), (y + step).min(r.bottom())));
            painter.rect_filled(c, 0.0, Color32::from_rgb(22, 22, 26));
            x += step * 2.0;
        }
        y += step;
        row += 1;
    }
}

impl App {
    pub fn refresh_displays(&mut self) {
        self.displays = displays::list();
        let present: Vec<String> = self.displays.iter().map(|d| d.device.clone()).collect();
        self.active_outputs.retain(|d| present.contains(d));
    }

    /// Everything a region can take its picture from: the stage screens and each projector's
    /// output (as screen-like entries keyed PROJECTOR_SOURCE + id).
    pub fn region_sources(&self) -> Vec<Screen> {
        let mut v = self.project.stage.screens.clone();
        for p in &self.project.stage.projectors {
            v.push(Screen {
                id: p.source_key(),
                name: format!("Proiettore · {}", p.name),
                offset: p.offset,
                rotation: p.rotation,
                size: [1.0, 1.0],
                resolution: p.resolution,
                alpha: 1.0,
                content: 0,
                master_fade: 1.0,
                kind: ScreenKind::Led,
            });
        }
        v
    }

    fn texture_sources(&self) -> HashMap<u32, (egui::TextureId, f32)> {
        self.region_sources().iter().filter_map(|s| self.tex_ids.get(&s.id).map(|t| (s.id, (*t, 1.0)))).collect()
    }

    /// The longest side a screen must be drawn at: bigger when a live output shows it.
    pub fn render_size_for(&self, screen: u32) -> f32 {
        // previews at the chosen quality (never above the screen's own resolution)
        let mut m = PREVIEW_QUALITY[self.preview_q.min(PREVIEW_QUALITY.len() - 1)].1;
        for o in &self.project.outputs {
            if !self.active_outputs.contains(&o.device) {
                continue;
            }
            if let Some(f) = self.project.feeds.iter().find(|f| f.id == o.feed) {
                if f.regions.iter().any(|r| r.source == screen) {
                    m = m.max(OUTPUT_QUALITY[o.quality.min(OUTPUT_QUALITY.len() - 1)].1);
                }
            }
        }
        for f in self.project.feeds.iter().filter(|f| f.ndi) {
            let div = if f.ndi_half { 0.5 } else { 1.0 };
            for r in f.regions.iter().filter(|r| r.source == screen) {
                let (ow, oh) = if r.rotation % 2 == 1 { (r.output[3], r.output[2]) } else { (r.output[2], r.output[3]) };
                let need = (ow / r.input[2].max(1e-3)).max(oh / r.input[3].max(1e-3)) * div;
                m = m.max(need.min(1920.0));
            }
        }
        if self.view_mode == crate::app::ViewMode::Outputs && self.map.tab == OutTab::Mapping {
            m = m.max(480.0);
        }
        m
    }

    pub fn mapping_mut_pub(&mut self, device: &str) {
        self.mapping_mut(device);
    }

    fn mapping_mut(&mut self, device: &str) -> &mut OutputMap {
        if let Some(i) = self.project.outputs.iter().position(|o| o.device == device) {
            return &mut self.project.outputs[i];
        }
        let feed = self.project.feeds.first().map(|f| f.id).unwrap_or(0);
        self.project.outputs.push(OutputMap { device: device.to_string(), screen: 0, stretch: false, quality: 3, feed, fit: 0 });
        self.project.outputs.last_mut().unwrap()
    }

    /// The "Uscite video" tab next to Vista 3D: screen previews, real displays + NDI, and the
    /// virtual-output mapping, each on its own sub-tab.
    pub fn outputs_page(&mut self, ui: &mut egui::Ui, full: Rect) {
        // sub-tabs at the top of the Feed view (Stage / Feed are on the menu line)
        let bar = Rect::from_min_size(full.min + Vec2::new(10.0, 6.0), Vec2::new(full.width() - 20.0, 28.0));
        let sep_y = bar.bottom() + 4.0;
        let content = Rect::from_min_max(Pos2::new(full.left() + 12.0, sep_y + 8.0), full.max - Vec2::new(12.0, 6.0));

        // content first, entirely below the sub-tab row, so it can never cover the buttons
        match self.map.tab {
            OutTab::Displays => {
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content), |ui| {
                    egui::ScrollArea::vertical().id_salt("out_displays").auto_shrink([false, false]).show(ui, |ui| self.displays_tab(ui));
                });
            }
            OutTab::Mapping => {
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content), |ui| self.mapping_tab(ui));
            }
        }

        // then the sub-tab row on top
        let n_on = self.active_outputs.len();
        let n_ndi = self.ndi.len();
        ui.painter().rect_filled(Rect::from_min_max(Pos2::new(full.left(), bar.top() - 4.0), Pos2::new(full.right(), sep_y)), 0.0, Color32::from_rgb(18, 19, 22));
        // the two sub-tabs in the middle, the output count on the right
        let tabs_w = 250.0;
        let tabs = Rect::from_center_size(bar.center(), Vec2::new(tabs_w, bar.height()));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(tabs).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.selectable_value(&mut self.map.tab, OutTab::Mapping, RichText::new("Mapping").strong().size(15.0));
            ui.add_space(8.0);
            if ui.selectable_value(&mut self.map.tab, OutTab::Displays, RichText::new("Gestione uscite").strong().size(15.0)).clicked() {
                self.refresh_displays();
            }
        });
        let info = Rect::from_min_max(Pos2::new(tabs.right() + 10.0, bar.top()), bar.max);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(info).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            let txt = format!("{} display · {} attive · {} NDI", self.displays.len(), n_on, n_ndi);
            let live = n_on > 0 || n_ndi > 0;
            ui.label(RichText::new(txt).small().color(if live { Color32::from_rgb(255, 120, 90) } else { Color32::from_gray(140) }));
        });
        ui.painter().line_segment([Pos2::new(full.left() + 10.0, sep_y), Pos2::new(full.right() - 10.0, sep_y)], Stroke::new(1.0_f32, Color32::from_gray(55)));
    }

    fn displays_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new(
                "Ogni monitor, proiettore o processore LED collegato alla scheda video (NVIDIA o altra) compare qui. \
                 Scegli quale uscita virtuale deve mostrare e premi «Attiva»: va a tutto schermo su quel display. Esc sull'uscita la spegne.",
            )
            .small(),
        );
        ui.horizontal(|ui| {
            if ui.button("Aggiorna elenco").clicked() {
                self.refresh_displays();
            }
            ui.toggle_value(&mut self.identify, "Identifica le uscite");
            ui.separator();
            ui.label("Qualità anteprime");
            egui::ComboBox::from_id_salt("preview_q")
                .selected_text(PREVIEW_QUALITY[self.preview_q.min(PREVIEW_QUALITY.len() - 1)].0)
                .width(190.0)
                .show_ui(ui, |ui| {
                    for (i, (n, _)) in PREVIEW_QUALITY.iter().enumerate() {
                        ui.selectable_value(&mut self.preview_q, i, *n);
                    }
                })
                .response
                .on_hover_text("Nitidezza dello Stage e delle anteprime. Le uscite attive usano la loro qualità (Piena = risoluzione dello schermo)");
            if !self.active_outputs.is_empty() && ui.button("Spegni tutte").clicked() {
                self.active_outputs.clear();
            }
        });
        ui.separator();
        ui.label(RichText::new("Uscite NDI (in rete)").strong());
        ui.label(RichText::new("Ogni uscita virtuale può anche andare in rete come sorgente NDI (si riceve con NDI Studio Monitor, vMix, OBS, Resolume…).").small().weak());
        for fi in 0..self.project.feeds.len() {
            ui.horizontal(|ui| {
                let f = &self.project.feeds[fi];
                ui.add_sized([230.0, 18.0], egui::Label::new(format!("{}  {}×{}", f.name, f.resolution[0], f.resolution[1])).truncate());
                self.ndi_controls(ui, fi);
            });
        }
        ui.separator();
        ui.label(RichText::new("Display della scheda video").strong());
        if self.displays.is_empty() {
            ui.label(RichText::new("Nessun display trovato.").weak());
            return;
        }
        let feeds: Vec<(u32, String, [u32; 2])> = self.project.feeds.iter().map(|f| (f.id, f.name.clone(), f.resolution)).collect();
        let displays = self.displays.clone();
        let mut edit_feed = None;
        egui::Grid::new("outputs").num_columns(7).striped(true).spacing([10.0, 6.0]).show(ui, |ui| {
            for h in ["Display", "Scheda video", "Uscita virtuale", "", "Adatta", "Qualità", ""] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for d in &displays {
                let mut title = format!("{}  {}×{}", d.short_name(), d.width(), d.height());
                if d.primary {
                    title.push_str("  (principale)");
                }
                ui.vertical(|ui| {
                    ui.set_min_width(190.0);
                    ui.add(egui::Label::new(RichText::new(title).strong()).wrap_mode(egui::TextWrapMode::Extend));
                    if !d.monitor.is_empty() {
                        ui.label(RichText::new(&d.monitor).small().weak());
                    }
                });
                let card = if d.adapter.is_empty() { "?".to_string() } else { d.adapter.clone() };
                ui.label(if d.is_nvidia() { RichText::new(card).color(Color32::from_rgb(118, 185, 0)) } else { RichText::new(card) });

                let m = self.mapping_mut(&d.device).clone();
                let mut feed = m.feed;
                let current = feeds.iter().find(|f| f.0 == feed).map(|f| format!("{}  {}×{}", f.1, f.2[0], f.2[1])).unwrap_or_else(|| "(nessuna)".into());
                egui::ComboBox::from_id_salt(("outfeed", &d.device)).selected_text(current).width(230.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut feed, 0, "(nessuna)");
                    for (id, name, res) in &feeds {
                        ui.selectable_value(&mut feed, *id, format!("{name}  {}×{}", res[0], res[1]));
                    }
                });
                if ui.small_button("Mappa…").on_hover_text("Modifica questa uscita virtuale").clicked() && feed != 0 {
                    edit_feed = Some(feed);
                }
                let mut fit = m.fit.min(2);
                egui::ComboBox::from_id_salt(("outfit", &d.device)).selected_text(OUTPUT_FIT[fit as usize]).width(105.0).show_ui(ui, |ui| {
                    for (i, n) in OUTPUT_FIT.iter().enumerate() {
                        ui.selectable_value(&mut fit, i as u8, *n);
                    }
                });
                let mut q = m.quality.min(OUTPUT_QUALITY.len() - 1);
                egui::ComboBox::from_id_salt(("outq", &d.device)).selected_text(OUTPUT_QUALITY[q].0).width(120.0).show_ui(ui, |ui| {
                    for (i, (n, _)) in OUTPUT_QUALITY.iter().enumerate() {
                        ui.selectable_value(&mut q, i, *n);
                    }
                });
                if feed != m.feed || fit != m.fit || q != m.quality {
                    let mm = self.mapping_mut(&d.device);
                    mm.feed = feed;
                    mm.fit = fit;
                    mm.quality = q;
                }
                let active = self.active_outputs.contains(&d.device);
                let label = if active { RichText::new("● Attiva").color(Color32::from_rgb(255, 90, 70)) } else { RichText::new("Attiva") };
                let r = ui.add(egui::Button::new(label).selected(active));
                let r = if d.primary { r.on_hover_text("È il display di questa finestra: l'uscita la coprirà (Esc per tornare)") } else { r };
                if r.clicked() {
                    if active {
                        self.active_outputs.retain(|x| x != &d.device);
                    } else {
                        self.active_outputs.push(d.device.clone());
                        self.status = format!("Uscita attiva su {}", d.short_name());
                    }
                }
                ui.end_row();
            }
        });
        if let Some(f) = edit_feed {
            self.map.feed = f;
            self.map.region = None;
            self.map.tab = OutTab::Mapping;
        }
        ui.add_space(6.0);
        ui.label(RichText::new("«Pixel 1:1» mette ogni pixel dell'uscita virtuale su un pixel del display, partendo dall'angolo in alto a sinistra (utile per i processori LED).").small().weak());
    }

    fn mapping_tab(&mut self, ui: &mut egui::Ui) {
        if self.project.feeds.is_empty() {
            ui.label("Nessuna uscita.");
        }
        if !self.project.feeds.iter().any(|f| f.id == self.map.feed) {
            self.map.feed = self.project.feeds.first().map(|f| f.id).unwrap_or(0);
            self.map.region = None;
        }
        // ---- virtual output bar
        ui.horizontal(|ui| {
            ui.label("Uscita");
            let cur = self.project.feeds.iter().find(|f| f.id == self.map.feed).map(|f| f.name.clone()).unwrap_or_default();
            let mut sel = self.map.feed;
            egui::ComboBox::from_id_salt("feedsel").selected_text(cur).width(220.0).show_ui(ui, |ui| {
                for f in &self.project.feeds {
                    ui.selectable_value(&mut sel, f.id, format!("{}  {}×{}", f.name, f.resolution[0], f.resolution[1]));
                }
            });
            if sel != self.map.feed {
                self.map.feed = sel;
                self.map.region = None;
            }
            if ui.button("+ Nuova uscita").clicked() {
                let id = self.project.new_feed_id();
                self.project.feeds.push(Feed::new(id, &format!("Uscita {id}"), [1920, 1080], vec![]));
                self.map.feed = id;
                self.map.region = None;
            }
            if self.map.feed != 0 && ui.button("Duplica").clicked() {
                if let Some(f) = self.project.feeds.iter().find(|f| f.id == self.map.feed).cloned() {
                    let id = self.project.new_feed_id();
                    self.project.feeds.push(Feed { id, name: format!("{} copia", f.name), ndi: false, ..f });
                    self.map.feed = id;
                }
            }
            if self.map.feed != 0 && ui.button("Elimina").clicked() {
                let id = self.map.feed;
                self.project.feeds.retain(|f| f.id != id);
                for o in self.project.outputs.iter_mut() {
                    if o.feed == id {
                        o.feed = 0;
                    }
                }
                self.map.feed = 0;
                self.map.region = None;
            }
        });
        let fid = self.map.feed;
        let Some(fi) = self.project.feeds.iter().position(|f| f.id == fid) else { return };
        let screens = self.region_sources();

        ui.horizontal(|ui| {
            let f = &mut self.project.feeds[fi];
            ui.label("Nome");
            ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(200.0));
            ui.label("Risoluzione");
            ui.add(crate::fields::dv(&mut f.resolution[0]).range(16..=16384).speed(4.0));
            ui.label("×");
            ui.add(crate::fields::dv(&mut f.resolution[1]).range(16..=16384).speed(4.0));
            ui.menu_button("Formati…", |ui| {
                for (n, r) in RESOLUTIONS {
                    if ui.button(*n).clicked() {
                        f.resolution = *r;
                        ui.close_menu();
                    }
                }
            });
            ui.separator();
            ui.checkbox(&mut self.map.snap, "Aggancia ai bordi");
            if ui.button("Disposizione automatica").on_hover_text("Mette tutti gli schermi del palco, a pixel 1:1, uno accanto all'altro").clicked() {
                let f = &mut self.project.feeds[fi];
                f.regions.clear();
                let (mut x, mut y, mut row_h) = (0.0f32, 0.0f32, 0.0f32);
                for s in screens.iter().filter(|s| s.id < PROJECTOR_SOURCE) {
                    let (w, h) = (s.resolution[0] as f32, s.resolution[1] as f32);
                    if x > 0.0 && x + w > f.resolution[0] as f32 {
                        x = 0.0;
                        y += row_h;
                        row_h = 0.0;
                    }
                    f.regions.push(Region::full(s, x, y));
                    x += w;
                    row_h = row_h.max(h);
                }
                self.map.region = Some(0);
            }
        });

        // ---- region chips (NDI is set in "Gestione uscite")
        ui.horizontal_wrapped(|ui| {
            ui.label("Regioni:");
            let regions = self.project.feeds[fi].regions.clone();
            for (i, r) in regions.iter().enumerate() {
                let name = screens.iter().find(|s| s.id == r.source).map(|s| s.name.clone()).unwrap_or_else(|| "?".into());
                let c = REGION_COLOURS[i % REGION_COLOURS.len()];
                if ui.selectable_label(self.map.region == Some(i), RichText::new(format!("{} {}", i + 1, name)).color(c)).clicked() {
                    self.map.region = Some(i);
                }
            }
            ui.menu_button("+ Regione", |ui| {
                ui.label(RichText::new("Prendi da quale schermo del palco?").small());
                for s in &screens {
                    if ui.button(format!("{}  {}×{}", s.name, s.resolution[0], s.resolution[1])).clicked() {
                        let f = &mut self.project.feeds[fi];
                        f.regions.push(Region::full(s, 0.0, 0.0));
                        self.map.region = Some(f.regions.len() - 1);
                        ui.close_menu();
                    }
                }
            });
        });
        if let Some(i) = self.map.region {
            if i >= self.project.feeds[fi].regions.len() {
                self.map.region = None;
            }
        }

        // ---- left: all screens (the input of each region is drawn on its screen);
        //      right: the virtual output with placement and geometric corrections
        let srcs = self.texture_sources();
        let avail = ui.available_size();
        // the region settings below take two compact rows
        let h = (avail.y - 62.0).clamp(240.0, 1600.0);
        let w_in = (avail.x * 0.47).max(280.0);
        let w_out = (avail.x - w_in - 16.0).max(280.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Schermi · ingresso: trascina i riquadri colorati per scegliere la parte presa").strong());
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w_in, h - 20.0), Sense::hover());
                self.outputs_view(ui, rect);
            });
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Uscita ·").strong());
                    for (m, n, tip) in [
                        (EditMode::Place, "Posiziona", "Sposta e scala la regione"),
                        (EditMode::Keystone, "Keystone", "Trascina i 4 angoli per correggere la prospettiva"),
                        (EditMode::Warp, "Warp", "Trascina i punti della griglia per deformare"),
                        (EditMode::Points, "Point correction", "Clic per aggiungere un punto, trascinalo per spingere quella zona; tasto destro per toglierlo"),
                    ] {
                        if ui.selectable_value(&mut self.map.edit, m, n).on_hover_text(tip).clicked() {
                            if let Some(ri) = self.map.region {
                                let d = &mut self.project.feeds[fi].regions[ri].deform;
                                match m {
                                    EditMode::Keystone => d.keystone = true,
                                    EditMode::Warp => {
                                        d.warp = true;
                                        if d.grid.is_empty() {
                                            d.set_grid(4, 4);
                                        }
                                    }
                                    EditMode::Points => d.points_on = true,
                                    EditMode::Place => {}
                                }
                            }
                        }
                    }
                });
                self.output_view(ui, fi, Vec2::new(w_out, h - 44.0), &srcs, &screens);
            });
        });

        // ---- numbers for the selected region
        ui.separator();
        egui::ScrollArea::vertical().id_salt("region_fields").auto_shrink([false, true]).show(ui, |ui| self.region_fields(ui, fi, &screens));
    }

    #[allow(dead_code)]
    fn input_view(&mut self, ui: &mut egui::Ui, fi: usize, size: Vec2, srcs: &HashMap<u32, (egui::TextureId, f32)>, screens: &[Screen]) {
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(20, 21, 25));
        let Some(ri) = self.map.region else {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "Seleziona una regione", egui::FontId::proportional(14.0), Color32::GRAY);
            return;
        };
        let region = self.project.feeds[fi].regions[ri].clone();
        let Some(s) = screens.iter().find(|s| s.id == region.source) else { return };
        let res = [s.resolution[0] as f32, s.resolution[1] as f32];
        let area = fit_rect(Rect::from_min_max(rect.min + Vec2::splat(12.0), rect.max - Vec2::new(12.0, 26.0)), res[0] / res[1].max(1.0));
        if let Some((t, _)) = srcs.get(&s.id) {
            painter.image(*t, area, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        painter.rect_stroke(area, 0.0, Stroke::new(1.0_f32, Color32::from_gray(80)), egui::StrokeKind::Outside);
        let scale = area.width() / res[0];
        let px = [region.input[0] * res[0], region.input[1] * res[1], region.input[2] * res[0], region.input[3] * res[1]];
        let r = Rect::from_min_size(area.min + Vec2::new(px[0], px[1]) * scale, Vec2::new(px[2], px[3]) * scale);
        // darken what is not taken
        let shade = Color32::from_black_alpha(150);
        for part in [
            Rect::from_min_max(area.min, Pos2::new(area.right(), r.top().max(area.top()))),
            Rect::from_min_max(Pos2::new(area.left(), r.bottom().min(area.bottom())), area.max),
            Rect::from_min_max(Pos2::new(area.left(), r.top()), Pos2::new(r.left().max(area.left()), r.bottom())),
            Rect::from_min_max(Pos2::new(r.right().min(area.right()), r.top()), Pos2::new(area.right(), r.bottom())),
        ] {
            if part.is_positive() {
                painter.rect_filled(part.intersect(area), 0.0, shade);
            }
        }
        let c = REGION_COLOURS[ri % REGION_COLOURS.len()];
        painter.rect_stroke(r, 0.0, Stroke::new(2.0_f32, c), egui::StrokeKind::Middle);
        draw_handles(&painter, r, c);
        painter.text(
            area.left_bottom() + Vec2::new(0.0, 4.0),
            egui::Align2::LEFT_TOP,
            format!("{}  {}×{}  ·  preso: {:.0},{:.0}  {:.0}×{:.0}", s.name, res[0], res[1], px[0], px[1], px[2], px[3]),
            egui::FontId::proportional(11.0),
            Color32::from_gray(170),
        );

        if resp.drag_started() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                let handle = handle_at(r, p).or(if r.contains(p) { Some(0) } else { None });
                if let Some(hd) = handle {
                    self.map.drag = Some(MapDrag { view: DragView::Input, handle: hd, start: px, origin: p });
                }
            }
        }
        if resp.dragged() {
            if let (Some(d), Some(p)) = (self.map.drag, resp.interact_pointer_pos()) {
                if d.view == DragView::Input {
                    let delta = (p - d.origin) / scale;
                    let mut n = apply_drag(d.handle, d.start, delta, 1.0);
                    if self.map.snap {
                        n = snap_rect(d.handle, n, &[0.0, res[0] * 0.5, res[0]], &[0.0, res[1] * 0.5, res[1]], 10.0 / scale);
                    }
                    // stay inside the screen
                    n[2] = n[2].min(res[0]);
                    n[3] = n[3].min(res[1]);
                    n[0] = n[0].clamp(0.0, res[0] - n[2]);
                    n[1] = n[1].clamp(0.0, res[1] - n[3]);
                    self.project.feeds[fi].regions[ri].input = [n[0] / res[0], n[1] / res[1], n[2] / res[0], n[3] / res[1]];
                }
            }
        }
        if resp.drag_stopped() {
            self.map.drag = None;
        }
        if let Some(hp) = resp.hover_pos() {
            if handle_at(r, hp).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            } else if r.contains(hp) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
        }
    }

    fn output_view(&mut self, ui: &mut egui::Ui, fi: usize, size: Vec2, srcs: &HashMap<u32, (egui::TextureId, f32)>, screens: &[Screen]) {
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(20, 21, 25));
        let feed = self.project.feeds[fi].clone();
        let res = [feed.resolution[0] as f32, feed.resolution[1] as f32];
        let fit = fit_rect(Rect::from_min_max(rect.min + Vec2::splat(12.0), rect.max - Vec2::new(12.0, 26.0)), res[0] / res[1].max(1.0));
        // ---- navigation: wheel zooms where the mouse is, right/middle drag moves, double
        //      click on the empty part fits the whole output again
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let f = (scroll * 0.0018).exp();
                let nz = (self.map.out_zoom * f).clamp(0.2, 40.0);
                let f = nz / self.map.out_zoom;
                if let Some(m) = resp.hover_pos() {
                    let c = fit.center() + self.map.out_pan;
                    let nc = m + (c - m) * f;
                    self.map.out_pan = nc - fit.center();
                }
                self.map.out_zoom = nz;
            }
        }
        if resp.dragged_by(egui::PointerButton::Secondary) || resp.dragged_by(egui::PointerButton::Middle) {
            self.map.out_pan += resp.drag_delta();
        }
        let area = Rect::from_center_size(fit.center() + self.map.out_pan, fit.size() * self.map.out_zoom);
        let zoomed = (self.map.out_zoom - 1.0).abs() > 1e-3 || self.map.out_pan.length() > 0.5;
        checker(&painter.with_clip_rect(area.intersect(rect)), area);
        paint_feed(&painter.with_clip_rect(area.intersect(rect)), area, &feed, srcs);
        painter.rect_stroke(area, 0.0, Stroke::new(1.0_f32, Color32::from_gray(110)), egui::StrokeKind::Outside);
        let scale = area.width() / res[0];
        let to_rect = |o: [f32; 4]| Rect::from_min_size(area.min + Vec2::new(o[0], o[1]) * scale, Vec2::new(o[2], o[3]) * scale);
        let ts = |p: [f32; 2]| area.min + Vec2::new(p[0], p[1]) * scale;
        let mode = self.map.edit;
        for (i, r) in feed.regions.iter().enumerate() {
            let rr = to_rect(r.output);
            let c = REGION_COLOURS[i % REGION_COLOURS.len()];
            let sel = self.map.region == Some(i);
            let stroke = Stroke::new(if sel { 2.0_f32 } else { 1.0_f32 }, if sel { c } else { c.gamma_multiply(0.6) });
            if r.deform.any() {
                // corrected outline, and the plain placement rectangle faintly
                let pts: Vec<Pos2> = crate::warp::region_outline(r).into_iter().map(ts).collect();
                painter.add(egui::Shape::closed_line(pts, stroke));
                if sel && mode == EditMode::Place {
                    painter.rect_stroke(rr, 0.0, Stroke::new(1.0_f32, c.gamma_multiply(0.35)), egui::StrokeKind::Middle);
                }
            } else {
                painter.rect_stroke(rr, 0.0, stroke, egui::StrokeKind::Middle);
            }
            let name = screens.iter().find(|s| s.id == r.source).map(|s| s.name.clone()).unwrap_or_default();
            let txt = if r.rotation % 4 != 0 { format!("{} {} ↻{}°", i + 1, name, r.rotation as u32 % 4 * 90) } else { format!("{} {}", i + 1, name) };
            painter.text(ts(crate::warp::deform_point(r, 0.0, 0.0)) + Vec2::new(4.0, 3.0), egui::Align2::LEFT_TOP, txt, egui::FontId::proportional(11.0), c);
            if !sel {
                continue;
            }
            match mode {
                EditMode::Place => draw_handles(&painter, rr, c),
                EditMode::Keystone => {
                    for q in crate::warp::corners(r) {
                        let p = ts(q);
                        painter.circle(p, 6.0, c, Stroke::new(1.5_f32, Color32::BLACK));
                    }
                }
                EditMode::Warp => {
                    let d = &r.deform;
                    if d.cols >= 2 && d.rows >= 2 && d.grid.len() == d.cols * d.rows {
                        let gs = Stroke::new(1.0_f32, c.gamma_multiply(0.8));
                        for j in 0..d.rows {
                            for i2 in 0..d.cols {
                                let p = ts(crate::warp::warp_node(r, i2, j));
                                if i2 + 1 < d.cols {
                                    painter.line_segment([p, ts(crate::warp::warp_node(r, i2 + 1, j))], gs);
                                }
                                if j + 1 < d.rows {
                                    painter.line_segment([p, ts(crate::warp::warp_node(r, i2, j + 1))], gs);
                                }
                            }
                        }
                        for j in 0..d.rows {
                            for i2 in 0..d.cols {
                                let p = ts(crate::warp::warp_node(r, i2, j));
                                painter.circle(p, 5.0, c, Stroke::new(1.0_f32, Color32::BLACK));
                            }
                        }
                    }
                }
                EditMode::Points => {
                    for (k, pt) in r.deform.points.iter().enumerate() {
                        let p = ts(crate::warp::deform_point(r, pt.at[0], pt.at[1]));
                        let rad = pt.radius * r.output[2].abs().max(r.output[3].abs()) * scale;
                        let selp = self.map.point == Some(k);
                        painter.circle_stroke(p, rad.max(4.0), Stroke::new(1.0_f32, c.gamma_multiply(0.5)));
                        painter.circle(p, if selp { 7.0 } else { 5.0 }, if selp { Color32::WHITE } else { c }, Stroke::new(1.5_f32, Color32::BLACK));
                    }
                }
            }
        }
        painter.text(
            rect.left_bottom() + Vec2::new(8.0, -6.0),
            egui::Align2::LEFT_BOTTOM,
            format!("{}  ·  {}×{}", feed.name, feed.resolution[0], feed.resolution[1]),
            egui::FontId::proportional(11.0),
            Color32::from_gray(170),
        );
        painter.text(
            rect.right_bottom() + Vec2::new(-8.0, -6.0),
            egui::Align2::RIGHT_BOTTOM,
            format!("{:.0}%  ·  rotella: zoom · destro/centrale: muovi · doppio clic sul vuoto: adatta", self.map.out_zoom * 100.0),
            egui::FontId::proportional(11.0),
            Color32::from_gray(120),
        );
        if resp.double_clicked() && zoomed {
            if let Some(p) = resp.interact_pointer_pos() {
                if !feed.regions.iter().any(|r| to_rect(r.output).contains(p)) {
                    self.map.out_zoom = 1.0;
                    self.map.out_pan = Vec2::ZERO;
                }
            }
        }

        // ---- handles of the geometric corrections (selected region, Keystone / Warp / Point modes)
        let corr_hit = |p: Pos2| -> Option<(DragView, u8, [f32; 2])> {
            let si = self.map.region?;
            let r = feed.regions.get(si)?;
            match mode {
                EditMode::Keystone => crate::warp::corners(r)
                    .iter()
                    .position(|q| ts(*q).distance(p) < 10.0)
                    .map(|k| (DragView::Keystone, k as u8, r.deform.corners[k])),
                EditMode::Warp => {
                    let d = &r.deform;
                    for j in 0..d.rows {
                        for i2 in 0..d.cols {
                            if ts(crate::warp::warp_node(r, i2, j)).distance(p) < 9.0 {
                                let k = j * d.cols + i2;
                                return Some((DragView::Warp, k as u8, d.grid.get(k).copied().unwrap_or([0.0, 0.0])));
                            }
                        }
                    }
                    None
                }
                EditMode::Points => r
                    .deform
                    .points
                    .iter()
                    .position(|pt| ts(crate::warp::deform_point(r, pt.at[0], pt.at[1])).distance(p) < 10.0)
                    .map(|k| (DragView::Point, k as u8, r.deform.points[k].offset)),
                EditMode::Place => None,
            }
        };
        if resp.secondary_clicked() && mode == EditMode::Points {
            if let (Some(p), Some(si)) = (resp.interact_pointer_pos(), self.map.region) {
                if let Some((_, k, _)) = corr_hit(p) {
                    self.project.feeds[fi].regions[si].deform.points.remove(k as usize);
                    self.map.point = None;
                }
            }
        }
        if resp.drag_started_by(egui::PointerButton::Primary) && mode != EditMode::Place {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                if let Some((view, k, start)) = corr_hit(p) {
                    if view == DragView::Point {
                        self.map.point = Some(k as usize);
                    }
                    self.map.drag = Some(MapDrag { view, handle: k, start: [start[0], start[1], 0.0, 0.0], origin: p });
                }
            }
        }
        if resp.dragged_by(egui::PointerButton::Primary) {
            if let (Some(d), Some(p), Some(si)) = (self.map.drag, resp.interact_pointer_pos(), self.map.region) {
                let delta = (p - d.origin) / scale;
                let off = [(d.start[0] + delta.x).round(), (d.start[1] + delta.y).round()];
                if let Some(r) = self.project.feeds[fi].regions.get_mut(si) {
                    match d.view {
                        DragView::Keystone => r.deform.corners[d.handle as usize] = off,
                        DragView::Warp => {
                            if let Some(g) = r.deform.grid.get_mut(d.handle as usize) {
                                *g = off;
                            }
                        }
                        DragView::Point => {
                            if let Some(pt) = r.deform.points.get_mut(d.handle as usize) {
                                pt.offset = off;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if resp.clicked() && mode == EditMode::Points {
            // click inside the selected region: a new correction point there
            if let (Some(p), Some(si)) = (resp.interact_pointer_pos(), self.map.region) {
                if corr_hit(p).is_none() {
                    let r = &feed.regions[si];
                    let a = ((p.x - area.min.x) / scale - r.output[0]) / r.output[2].max(1e-3);
                    let b = ((p.y - area.min.y) / scale - r.output[1]) / r.output[3].max(1e-3);
                    if (0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b) {
                        let d = &mut self.project.feeds[fi].regions[si].deform;
                        d.points_on = true;
                        d.points.push(PointFix { at: [a, b], offset: [0.0, 0.0], radius: 0.15 });
                        self.map.point = Some(d.points.len() - 1);
                    }
                }
            }
        }

        if resp.drag_started_by(egui::PointerButton::Primary) && mode == EditMode::Place {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                let mut handle = None;
                if let Some(si) = self.map.region {
                    if let Some(r) = feed.regions.get(si) {
                        handle = handle_at(to_rect(r.output), p);
                    }
                }
                if handle.is_none() {
                    if let Some(i) = feed.regions.iter().rposition(|r| to_rect(r.output).contains(p)) {
                        self.map.region = Some(i);
                        handle = Some(0);
                    }
                }
                if let (Some(hd), Some(si)) = (handle, self.map.region) {
                    self.map.drag = Some(MapDrag { view: DragView::Output, handle: hd, start: feed.regions[si].output, origin: p });
                }
            }
        }
        if resp.dragged_by(egui::PointerButton::Primary) {
            if let (Some(d), Some(p), Some(si)) = (self.map.drag, resp.interact_pointer_pos(), self.map.region) {
                if d.view == DragView::Output && si < feed.regions.len() {
                    let delta = (p - d.origin) / scale;
                    let mut n = apply_drag(d.handle, d.start, delta, 2.0);
                    if self.map.snap {
                        let mut xs = vec![0.0, res[0]];
                        let mut ys = vec![0.0, res[1]];
                        for (j, r) in feed.regions.iter().enumerate() {
                            if j != si {
                                xs.extend([r.output[0], r.output[0] + r.output[2]]);
                                ys.extend([r.output[1], r.output[1] + r.output[3]]);
                            }
                        }
                        n = snap_rect(d.handle, n, &xs, &ys, 10.0 / scale);
                    }
                    self.project.feeds[fi].regions[si].output = n;
                }
            }
        }
        if resp.drag_stopped() {
            self.map.drag = None;
        }
        if resp.clicked() && mode != EditMode::Points {
            if let Some(p) = resp.interact_pointer_pos() {
                self.map.region = feed.regions.iter().rposition(|r| to_rect(r.output).contains(p));
            }
        }
        if let Some(hp) = resp.hover_pos() {
            let on_handle = self.map.region.and_then(|si| feed.regions.get(si)).map(|r| handle_at(to_rect(r.output), hp).is_some()).unwrap_or(false);
            if on_handle {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            } else if feed.regions.iter().any(|r| to_rect(r.output).contains(hp)) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
        }
        // arrow keys nudge the selected region by one pixel (Shift: 10)
        if let Some(si) = self.map.region {
            if resp.hovered() && !ui.ctx().wants_keyboard_input() && si < feed.regions.len() {
                let (l, r, u, dn, sh) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::ArrowLeft),
                        i.key_pressed(egui::Key::ArrowRight),
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::ArrowDown),
                        i.modifiers.shift,
                    )
                });
                let step = if sh { 10.0 } else { 1.0 };
                let o = &mut self.project.feeds[fi].regions[si].output;
                if l {
                    o[0] -= step;
                }
                if r {
                    o[0] += step;
                }
                if u {
                    o[1] -= step;
                }
                if dn {
                    o[1] += step;
                }
            }
        }
    }

    fn region_fields(&mut self, ui: &mut egui::Ui, fi: usize, screens: &[Screen]) {
        let Some(ri) = self.map.region else {
            ui.label(RichText::new("Clicca una regione nell'uscita (o aggiungine una) per modificarla. Trascina per spostare, gli angoli per scalare; frecce per spostare di 1 pixel.").weak());
            return;
        };
        let fres = self.project.feeds[fi].resolution;
        let mut delete = false;
        let mut dup = false;
        {
            let r = &mut self.project.feeds[fi].regions[ri];
            let Some(s) = screens.iter().find(|s| s.id == r.source).cloned() else { return };
            let res = [s.resolution[0] as f32, s.resolution[1] as f32];
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 3.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("Regione {}", ri + 1)).strong());
                egui::ComboBox::from_id_salt("regsrc").selected_text(s.name.clone()).width(130.0).show_ui(ui, |ui| {
                    for sc in screens {
                        ui.selectable_value(&mut r.source, sc.id, sc.name.clone());
                    }
                });
                ui.separator();
                ui.label("Ingresso");
                let mut ip = [r.input[0] * res[0], r.input[1] * res[1], r.input[2] * res[0], r.input[3] * res[1]];
                let before = ip;
                ui.add(crate::fields::dv(&mut ip[0]).prefix("x ").speed(1.0).max_decimals(0));
                ui.add(crate::fields::dv(&mut ip[1]).prefix("y ").speed(1.0).max_decimals(0));
                ui.add(crate::fields::dv(&mut ip[2]).prefix("l ").speed(1.0).range(1.0..=res[0]).max_decimals(0));
                ui.add(crate::fields::dv(&mut ip[3]).prefix("a ").speed(1.0).range(1.0..=res[1]).max_decimals(0));
                if ip != before {
                    r.input = [ip[0] / res[0], ip[1] / res[1], ip[2] / res[0], ip[3] / res[1]];
                }
                if ui.small_button("Intero").on_hover_text("Prende tutto lo schermo").clicked() {
                    r.input = [0.0, 0.0, 1.0, 1.0];
                }
                ui.separator();
                ui.label("Uscita");
                ui.add(crate::fields::dv(&mut r.output[0]).prefix("x ").speed(1.0).max_decimals(0));
                ui.add(crate::fields::dv(&mut r.output[1]).prefix("y ").speed(1.0).max_decimals(0));
                ui.add(crate::fields::dv(&mut r.output[2]).prefix("l ").speed(1.0).range(1.0..=100000.0).max_decimals(0));
                ui.add(crate::fields::dv(&mut r.output[3]).prefix("a ").speed(1.0).range(1.0..=100000.0).max_decimals(0));
                let in_w = r.input[2] * res[0];
                let in_h = r.input[3] * res[1];
                let odd = r.rotation % 2 == 1;
                if ui.small_button("1:1").on_hover_text("Pixel 1:1: stessa dimensione in pixel della parte presa").clicked() {
                    r.output[2] = if odd { in_h } else { in_w };
                    r.output[3] = if odd { in_w } else { in_h };
                }
                if ui.small_button("Riempi").on_hover_text("Riempie tutta l'uscita").clicked() {
                    r.output = [0.0, 0.0, fres[0] as f32, fres[1] as f32];
                }
                if ui.small_button("Prop.").on_hover_text("Proporzioni: corregge l'altezza per non deformare l'immagine").clicked() {
                    let asp = if odd { in_h / in_w.max(1.0) } else { in_w / in_h.max(1.0) };
                    r.output[3] = (r.output[2] / asp.max(1e-3)).round();
                }
                ui.separator();
                egui::ComboBox::from_id_salt("regrot").selected_text(format!("↻ {}°", r.rotation as u32 % 4 * 90)).width(64.0).show_ui(ui, |ui| {
                    for k in 0..4u8 {
                        ui.selectable_value(&mut r.rotation, k, format!("{}°", k as u32 * 90));
                    }
                });
                ui.toggle_value(&mut r.flip_h, "↔").on_hover_text("Specchia");
                ui.toggle_value(&mut r.flip_v, "↕").on_hover_text("Capovolgi");
                ui.add(crate::fields::slider(&mut r.opacity, 0.0..=1.0).max_decimals(2).text("opacità"));
            });
            // ---- geometric corrections, then duplicate / delete, on one row
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Deformazione").strong()).on_hover_text(
                    "Le deformazioni si vedono sull'uscita, sui display e in NDI. Keystone: angoli · Warp: punti della griglia · Point correction: clic per aggiungere, trascina, tasto destro per togliere",
                );
                let d = &mut r.deform;
                if ui.toggle_value(&mut d.keystone, "Keystone").on_hover_text("Correzione prospettica dei 4 angoli").changed() && d.keystone {
                    self.map.edit = EditMode::Keystone;
                }
                if ui.small_button("azzera").clicked() {
                    d.corners = [[0.0, 0.0]; 4];
                }
                ui.separator();
                if ui.toggle_value(&mut d.warp, "Warp").on_hover_text("Griglia di punti per deformare la superficie").changed() && d.warp {
                    if d.grid.is_empty() {
                        d.set_grid(4, 4);
                    }
                    self.map.edit = EditMode::Warp;
                }
                let (mut c, mut rw) = (d.cols.max(2), d.rows.max(2));
                ui.add(crate::fields::dv(&mut c).range(2..=12).prefix("col "));
                ui.add(crate::fields::dv(&mut rw).range(2..=12).prefix("righe "));
                if (c, rw) != (d.cols, d.rows) && d.warp {
                    d.set_grid(c, rw);
                }
                if ui.small_button("azzera").clicked() {
                    for g in d.grid.iter_mut() {
                        *g = [0.0, 0.0];
                    }
                }
                ui.separator();
                if ui.toggle_value(&mut d.points_on, "Point correction").on_hover_text("Spinte locali attorno a singoli punti").changed() && d.points_on {
                    self.map.edit = EditMode::Points;
                }
                ui.label(format!("{} punti", d.points.len()));
                if let Some(k) = self.map.point {
                    if let Some(pt) = d.points.get_mut(k) {
                        ui.label(format!("punto {}:", k + 1));
                        ui.add(crate::fields::slider(&mut pt.radius, 0.02..=1.0).text("raggio"));
                        ui.add(crate::fields::dv(&mut pt.offset[0]).prefix("dx ").speed(0.5));
                        ui.add(crate::fields::dv(&mut pt.offset[1]).prefix("dy ").speed(0.5));
                    }
                }
                if ui.small_button("togli tutti").clicked() {
                    d.points.clear();
                    self.map.point = None;
                }
                ui.separator();
                dup = ui.small_button("Duplica regione").clicked();
                delete = ui.small_button("Elimina regione").clicked();
            });
        }
        if dup {
            let r = self.project.feeds[fi].regions[ri].clone();
            self.project.feeds[fi].regions.push(r);
            self.map.region = Some(self.project.feeds[fi].regions.len() - 1);
        }
        if delete {
            self.project.feeds[fi].regions.remove(ri);
            self.map.region = None;
        }
    }

    /// One borderless fullscreen window per active output, each on its own display.
    pub fn output_viewports(&mut self, ctx: &egui::Context) {
        if self.screenshot.is_some() || self.active_outputs.is_empty() {
            return;
        }
        let ppp = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0).max(0.25);
        let srcs = self.texture_sources();
        let mut close = vec![];
        let actives = self.active_outputs.clone();
        self.out_tick += 1;
        self.out_fix.retain(|k, _| actives.contains(k));
        for dev in actives {
            let Some(d) = self.displays.iter().find(|x| x.device == dev).cloned() else {
                close.push(dev);
                continue;
            };
            let map = self.project.outputs.iter().find(|o| o.device == dev).cloned();
            let feed = map.as_ref().and_then(|m| self.project.feeds.iter().find(|f| f.id == m.feed)).cloned();
            let fit = map.as_ref().map(|m| m.fit).unwrap_or(0);
            let identify = self.identify;
            // first guess, with this window's scale: the window then corrects itself below
            let pos = Pos2::new(d.rect[0] as f32 / ppp, d.rect[1] as f32 / ppp);
            let size = Vec2::new(d.width() as f32 / ppp, d.height() as f32 / ppp);
            let builder = egui::ViewportBuilder::default()
                .with_title(format!("Uscita {}", d.short_name()))
                .with_position(pos)
                .with_inner_size(size)
                .with_decorations(false)
                .with_window_level(egui::WindowLevel::AlwaysOnTop)
                .with_taskbar(false);
            let id = egui::ViewportId::from_hash_of(("output", &dev));
            let mut want_close = false;
            let tick = self.out_tick;
            let last = self.out_fix.get(&dev).copied().unwrap_or(0);
            let mut sent = false;
            let mut report = String::new();
            ctx.show_viewport_immediate(id, builder, |vctx, _class| {
                // Each display has its own scaling (TVs and projectors often differ from the main
                // monitor). Using this window's own scale: if it isn't on its display yet, move it
                // there; once it is, make it full screen on that display, so the picture covers
                // every pixel instead of being cut or shifted.
                let info = vctx.input(|i| i.viewport().clone());
                let vp = info.native_pixels_per_point.unwrap_or(1.0).max(0.25);
                let fullscreen = info.fullscreen.unwrap_or(false);
                let covers = info
                    .outer_rect
                    .map(|r| {
                        let (x0, y0, x1, y1) = (r.min.x * vp, r.min.y * vp, r.max.x * vp, r.max.y * vp);
                        (x0 - d.rect[0] as f32).abs() <= 2.0
                            && (y0 - d.rect[1] as f32).abs() <= 2.0
                            && (x1 - d.rect[2] as f32).abs() <= 2.0
                            && (y1 - d.rect[3] as f32).abs() <= 2.0
                    })
                    .unwrap_or(false);
                if !(fullscreen && covers) && tick.saturating_sub(last) >= 15 {
                    let on_display = info
                        .outer_rect
                        .map(|r| {
                            let c = r.center();
                            let (cx, cy) = (c.x * vp, c.y * vp);
                            cx >= d.rect[0] as f32 && cx < d.rect[2] as f32 && cy >= d.rect[1] as f32 && cy < d.rect[3] as f32
                        })
                        .unwrap_or(false);
                    if on_display {
                        vctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                    } else {
                        if fullscreen {
                            vctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                        }
                        vctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(d.rect[0] as f32 / vp + 40.0, d.rect[1] as f32 / vp + 40.0)));
                        vctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(d.width() as f32 / vp * 0.5, d.height() as f32 / vp * 0.5)));
                    }
                    sent = true;
                }
                if let Some(r) = info.outer_rect {
                    report = format!(
                        "fullscreen={fullscreen} copre_tutto={covers} finestra_px=({:.0},{:.0})-({:.0},{:.0}) display_px={:?} scala={vp}",
                        r.min.x * vp,
                        r.min.y * vp,
                        r.max.x * vp,
                        r.max.y * vp,
                        d.rect
                    );
                }
                egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK).inner_margin(egui::Margin::ZERO)).show(vctx, |ui| {
                    // the whole window, edge to edge
                    let full = vctx.screen_rect();
                    draw_output(ui, full, &d, feed.as_ref(), &srcs, fit, vp, identify);
                });
                if vctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
                    want_close = true;
                }
            });
            if sent {
                self.out_fix.insert(dev.clone(), tick);
            }
            if !report.is_empty() {
                self.out_report.insert(dev.clone(), report);
            }
            if want_close {
                close.push(dev);
            }
        }
        if !close.is_empty() {
            self.active_outputs.retain(|d| !close.contains(d));
            self.status = "Uscita spenta".into();
        }
    }
}

/// Composite a virtual output on the processor into a BGRA picture of `w`×`h` pixels, the same
/// way `paint_feed` draws it on screen: each region's mesh (with its keystone / warp / point
/// correction) is filled triangle by triangle, regions in order, later ones on top.
pub fn compose_bgra(feed: &Feed, w: usize, h: usize, bufs: &HashMap<u32, (usize, usize, Vec<crate::render::Px>)>, fades: &HashMap<u32, f32>) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    for px in out.chunks_exact_mut(4) {
        px[3] = 255;
    }
    let sx = w as f32 / feed.resolution[0].max(1) as f32;
    let sy = h as f32 / feed.resolution[1].max(1) as f32;
    // triangles in output pixels, each with its uvs, source picture and opacity
    struct Tri<'a> {
        p: [[f32; 2]; 3],
        uv: [[f32; 2]; 3],
        src: &'a (usize, usize, Vec<crate::render::Px>),
        a: f32,
    }
    let mut tris: Vec<Tri> = vec![];
    for r in &feed.regions {
        let Some(src) = bufs.get(&r.source) else { continue };
        let a = (r.opacity * fades.get(&r.source).copied().unwrap_or(1.0)).clamp(0.0, 1.0);
        let (n, v) = crate::warp::region_mesh(r);
        let row = n + 1;
        let at = |k: usize| ([v[k].0[0] * sx, v[k].0[1] * sy], v[k].1);
        for j in 0..n {
            for i in 0..n {
                let k = j * row + i;
                for (x, y, z) in [(k, k + 1, k + row + 1), (k, k + row + 1, k + row)] {
                    let (p0, t0) = at(x);
                    let (p1, t1) = at(y);
                    let (p2, t2) = at(z);
                    tris.push(Tri { p: [p0, p1, p2], uv: [t0, t1, t2], src, a });
                }
            }
        }
    }
    if tris.is_empty() {
        return out;
    }
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);
    let band = h.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (bi, chunk) in out.chunks_mut(band * w * 4).enumerate() {
            let tris = &tris;
            s.spawn(move || {
                let y0 = bi * band;
                let y1 = y0 + chunk.len() / (w * 4);
                for t in tris.iter() {
                    let [p0, p1, p2] = t.p;
                    let area = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1]);
                    if area.abs() < 1e-6 {
                        continue;
                    }
                    let miny = p0[1].min(p1[1]).min(p2[1]).floor().max(y0 as f32) as usize;
                    let maxy = (p0[1].max(p1[1]).max(p2[1]).ceil().max(0.0) as usize).min(y1);
                    let minx = p0[0].min(p1[0]).min(p2[0]).floor().max(0.0) as usize;
                    let maxx = (p0[0].max(p1[0]).max(p2[0]).ceil().max(0.0) as usize).min(w);
                    let (bw, bh, buf) = (t.src.0, t.src.1, &t.src.2);
                    for y in miny..maxy {
                        let row = &mut chunk[(y - y0) * w * 4..(y - y0 + 1) * w * 4];
                        let py = y as f32 + 0.5;
                        for x in minx..maxx {
                            let px = x as f32 + 0.5;
                            let w0 = ((p1[0] - px) * (p2[1] - py) - (p2[0] - px) * (p1[1] - py)) / area;
                            let w1 = ((p2[0] - px) * (p0[1] - py) - (p0[0] - px) * (p2[1] - py)) / area;
                            let w2 = 1.0 - w0 - w1;
                            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                                continue;
                            }
                            let u = t.uv[0][0] * w0 + t.uv[1][0] * w1 + t.uv[2][0] * w2;
                            let v = t.uv[0][1] * w0 + t.uv[1][1] * w1 + t.uv[2][1] * w2;
                            let ix = ((u.clamp(0.0, 1.0) * bw as f32) as usize).min(bw - 1);
                            let iy = ((v.clamp(0.0, 1.0) * bh as f32) as usize).min(bh - 1);
                            let p = buf[iy * bw + ix];
                            let i = x * 4;
                            // BGRA, blended over what is already there
                            for (ch, src) in [(0usize, 2usize), (1, 1), (2, 0)] {
                                let d = row[i + ch] as f32 / 255.0;
                                let c = d + (p[src].clamp(0.0, 1.0) - d) * t.a;
                                row[i + ch] = (c * 255.0) as u8;
                            }
                        }
                    }
                }
            });
        }
    });
    out
}

impl App {
    /// Start, stop and feed the NDI sources of the virtual outputs that have NDI switched on.
    pub fn ndi_step(&mut self) {
        // (the NDI-input self-test sends while taking its picture, to receive itself)
        if self.screenshot.is_some() && std::env::var("PALCO_TEST_LIVE").as_deref() != Ok("ndi") {
            return;
        }
        let wanted: Vec<(u32, String)> = self.project.feeds.iter().filter(|f| f.ndi).map(|f| (f.id, f.ndi_name())).collect();
        self.ndi.retain(|id, o| wanted.iter().any(|(w, n)| w == id && n == &o.name));
        for (id, name) in &wanted {
            if self.ndi.contains_key(id) || self.wall < self.ndi_retry_at {
                continue;
            }
            match crate::ndi::NdiOut::start(name) {
                Ok(o) => {
                    self.ndi.insert(*id, o);
                    self.ndi_error = None;
                    self.status = format!("NDI attivo: «{name}»");
                }
                Err(e) => {
                    self.ndi_error = Some(e.clone());
                    self.status = e;
                    self.ndi_retry_at = self.wall + 5.0;
                }
            }
        }
        if self.ndi.is_empty() {
            return;
        }
        // master fade is already in each screen's picture
        let fades: HashMap<u32, f32> = HashMap::new();
        for f in self.project.feeds.iter().filter(|f| f.ndi) {
            let Some(o) = self.ndi.get_mut(&f.id) else { continue };
            if let Some(e) = o.error() {
                self.ndi_error = Some(e);
            }
            let fps = f.ndi_fps.max(1) as f64;
            if self.wall - o.last_send < 1.0 / fps - 0.004 {
                continue;
            }
            o.last_send = self.wall;
            let div = if f.ndi_half { 2 } else { 1 };
            let w = ((f.resolution[0] / div).clamp(16, 4096) & !1) as usize;
            let h = ((f.resolution[1] / div).clamp(16, 4096) & !1) as usize;
            let data = compose_bgra(f, w, h, &self.screen_bufs, &fades);
            o.send(crate::ndi::Frame { w, h, data, fps: f.ndi_fps });
        }
    }

    /// NDI switch, frame rate and status for one virtual output.
    pub fn ndi_controls(&mut self, ui: &mut egui::Ui, fi: usize) {
        let id = self.project.feeds[fi].id;
        let running = self.ndi.get(&id).map(|o| o.connections());
        let f = &mut self.project.feeds[fi];
        ui.checkbox(&mut f.ndi, RichText::new("Uscita NDI").strong()).on_hover_text("Manda questa uscita in rete come sorgente NDI");
        egui::ComboBox::from_id_salt(("ndifps", id)).selected_text(format!("{} fps", f.ndi_fps)).width(70.0).show_ui(ui, |ui| {
            for v in NDI_FPS {
                ui.selectable_value(&mut f.ndi_fps, *v, format!("{v} fps"));
            }
        });
        ui.checkbox(&mut f.ndi_half, "½ risoluzione");
        if f.ndi {
            match running {
                Some(n) => {
                    let txt = format!("«{}» · {} {}", f.ndi_name(), n, if n == 1 { "ricevitore" } else { "ricevitori" });
                    ui.label(RichText::new(txt).color(if n > 0 { Color32::from_rgb(120, 220, 120) } else { Color32::from_rgb(220, 200, 120) }));
                }
                None => {
                    let e = self.ndi_error.clone().unwrap_or_else(|| "in avvio…".into());
                    ui.label(RichText::new(e).color(Color32::from_rgb(240, 120, 100)));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_output(ui: &mut egui::Ui, full: Rect, d: &DisplayInfo, feed: Option<&Feed>, srcs: &HashMap<u32, (egui::TextureId, f32)>, fit: u8, ppp: f32, identify: bool) {
    let painter = ui.painter_at(full);
    if let Some(f) = feed {
        let (fw, fh) = (f.resolution[0] as f32, f.resolution[1] as f32);
        let area = match fit {
            1 => full,
            2 => Rect::from_min_size(full.min, Vec2::new(fw / ppp, fh / ppp)),
            _ => fit_rect(full, fw / fh.max(1.0)),
        };
        paint_feed(&painter, area, f, srcs);
    }
    if identify || feed.is_none() {
        let what = feed.map(|f| format!("{} {}×{}", f.name, f.resolution[0], f.resolution[1])).unwrap_or_else(|| "nessuna uscita virtuale".into());
        painter.rect_stroke(full.shrink(6.0), 0.0, Stroke::new(8.0_f32, Color32::from_rgb(255, 150, 30)), egui::StrokeKind::Inside);
        painter.text(
            full.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}\n{}×{}\n{}\n→ {}", d.short_name(), d.width(), d.height(), d.adapter, what),
            egui::FontId::proportional((full.height() * 0.06).clamp(18.0, 90.0)),
            Color32::WHITE,
        );
    }
}
