//! Right-click menu of the 3D view: editable details of the screen or projector under the
//! mouse (position, rotation, size, resolution, which layers and virtual outputs use it…).

use crate::app::{App, StageSel};
use crate::model::*;
use crate::outputs::OutTab;
use crate::view3d::V3;
use eframe::egui;
use egui::{Color32, RichText};

fn vec3_row(ui: &mut egui::Ui, v: &mut [f32; 3], speed: f64, labels: [&str; 3]) {
    ui.horizontal(|ui| {
        for (c, l) in v.iter_mut().zip(labels) {
            ui.add(crate::fields::dv(c).speed(speed).max_decimals(2).prefix(l));
        }
    });
}

/// The editable properties of a screen (also used by the side panel).
pub fn screen_props(ui: &mut egui::Ui, s: &mut Screen, salt: &str) {
    egui::Grid::new(("scrprops", salt)).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        ui.label("Nome");
        ui.text_edit_singleline(&mut s.name);
        ui.end_row();
        ui.label("Tipo");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut s.kind, ScreenKind::Led, "Schermo LED");
            ui.selectable_value(&mut s.kind, ScreenKind::Projection, "Superficie di proiezione")
                .on_hover_text("Mostra il contenuto solo dove la illumina un proiettore");
        });
        ui.end_row();
        ui.label("Posizione (m)");
        vec3_row(ui, &mut s.offset, 0.05, ["x ", "y ", "z "]);
        ui.end_row();
        ui.label("Rotazione (°)");
        vec3_row(ui, &mut s.rotation, 0.5, ["x ", "y ", "z "]);
        ui.end_row();
        ui.label("Dimensioni (m)");
        ui.horizontal(|ui| {
            ui.add(crate::fields::dv(&mut s.size[0]).speed(0.02).range(0.1..=200.0).prefix("l "));
            ui.add(crate::fields::dv(&mut s.size[1]).speed(0.02).range(0.1..=200.0).prefix("a "));
        });
        ui.end_row();
        ui.label("Risoluzione (px)");
        ui.horizontal(|ui| {
            ui.add(crate::fields::dv(&mut s.resolution[0]).speed(2.0).range(8..=16384));
            ui.label("×");
            ui.add(crate::fields::dv(&mut s.resolution[1]).speed(2.0).range(8..=16384));
        });
        ui.end_row();
        ui.label("Alfa");
        ui.add(crate::fields::slider(&mut s.alpha, 0.0..=1.0));
        ui.end_row();
        ui.label("Contenuto");
        ui.horizontal(|ui| {
            for (i, n) in CONTENT_SIDES.iter().enumerate() {
                ui.selectable_value(&mut s.content, i, *n);
            }
        });
        ui.end_row();
        ui.label("Master fade");
        ui.add(crate::fields::slider(&mut s.master_fade, 0.0..=1.0));
        ui.end_row();
    });
}

/// The editable properties of a projector (also used by the side panel).
pub fn projector_props(ui: &mut egui::Ui, p: &mut Projector, salt: &str) {
    egui::Grid::new(("projprops", salt)).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        ui.label("Nome");
        ui.text_edit_singleline(&mut p.name);
        ui.end_row();
        ui.label("Posizione (m)");
        vec3_row(ui, &mut p.offset, 0.05, ["x ", "y ", "z "]);
        ui.end_row();
        ui.label("Rotazione (°)");
        vec3_row(ui, &mut p.rotation, 0.5, ["inclin. ", "direz. ", "rollio "]);
        ui.end_row();
        ui.label("Visualizzazione");
        ui.horizontal(|ui| {
            for (i, n) in RENDER_MODES.iter().enumerate() {
                ui.selectable_value(&mut p.render_mode, i, *n);
            }
        });
        ui.end_row();
        ui.label("Lumen");
        ui.add(crate::fields::dv(&mut p.lumens).speed(100.0).range(0.0..=100000.0));
        ui.end_row();
        ui.label("Campo visivo (°)");
        ui.add(crate::fields::dv(&mut p.fov).speed(0.2).range(5.0..=120.0));
        ui.end_row();
        ui.label("Distanza fascio (m)");
        ui.add(crate::fields::dv(&mut p.throw).speed(0.1).range(1.0..=100.0));
        ui.end_row();
        ui.label("Risoluzione uscita (px)");
        ui.horizontal(|ui| {
            ui.add(crate::fields::dv(&mut p.resolution[0]).speed(2.0).range(64..=8192));
            ui.label("×");
            ui.add(crate::fields::dv(&mut p.resolution[1]).speed(2.0).range(64..=8192));
        });
        ui.end_row();
    });
    egui::CollapsingHeader::new("Colore").id_salt(("projcol", salt)).default_open(false).show(ui, |ui| {
        let mut c = Color32::from_rgb((p.colour[0] * 255.0) as u8, (p.colour[1] * 255.0) as u8, (p.colour[2] * 255.0) as u8);
        if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) {
            p.colour = [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0];
        }
    });
}

impl App {
    fn frame_object(&mut self, centre: V3, size: f32) {
        self.cam.target = centre;
        self.cam.dist = (size * 1.8 + 4.0).clamp(3.0, 120.0);
    }

    fn open_mapping(&mut self, feed: u32, region: Option<usize>) {
        self.view_mode = crate::app::ViewMode::Outputs;
        self.map.tab = OutTab::Mapping;
        self.map.feed = feed;
        self.map.region = region;
    }

    /// Name of the object whose properties are shown ("Schermo LED · LED centrale").
    fn object_title(&self) -> Option<String> {
        match self.ctx_obj {
            StageSel::Screen(id) => self.project.stage.screens.iter().find(|s| s.id == id).map(|s| format!("{} · {}", s.kind_label(), s.name)),
            StageSel::Projector(id) => self.project.stage.projectors.iter().find(|p| p.id == id).map(|p| format!("Proiettore · {}", p.name)),
            StageSel::None => None,
        }
    }

    /// The properties of a stage object (right-click on it in the 3D view): a window that opens
    /// on the right of the screen, can be dragged anywhere and held still with its padlock.
    pub fn object_window(&mut self, ctx: &egui::Context) {
        let Some(title) = self.object_title() else {
            self.ctx_obj = StageSel::None;
            return;
        };
        let wid = egui::Id::new("object_props");
        let free = ctx.available_rect();
        let width = 400.0;
        let right = egui::pos2(free.right() - width - 30.0, free.top() + 8.0);
        let mut open = true;
        let w = egui::Window::new(RichText::new(title).strong().size(12.0).color(Color32::from_rgb(255, 170, 70)))
            .id(wid)
            .open(&mut open)
            .default_pos(right)
            .default_width(width)
            .resizable(true);
        let mut w = self.panels.place(wid, w);
        if std::mem::take(&mut self.obj_win_new) && !self.panels.is_locked(wid) {
            w = w.current_pos(right);
        }
        let max_h = (free.height() - 60.0).max(200.0);
        if let Some(r) = w.show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| self.object_menu(ui));
        }) {
            self.panels.track(ctx, wid, r.response.rect);
            self.panels.lock_button(ctx, wid, r.response.rect, true);
        }
        if !open {
            self.ctx_obj = StageSel::None;
        }
    }

    /// Contents of an object's properties window (and of the empty-space menu).
    pub fn object_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(380.0);
        match self.ctx_obj {
            StageSel::Screen(id) => self.screen_menu(ui, id),
            StageSel::Projector(id) => self.projector_menu(ui, id),
            StageSel::None => self.empty_menu(ui),
        }
    }

    fn screen_menu(&mut self, ui: &mut egui::Ui, id: u32) {
        let Some(si) = self.project.stage.screens.iter().position(|s| s.id == id) else {
            ui.close_menu();
            return;
        };
        egui::CollapsingHeader::new(RichText::new("Posizione e dimensioni").strong()).id_salt("m_scr_props").default_open(true).show(ui, |ui| {
            screen_props(ui, &mut self.project.stage.screens[si], "menu");
        });

        // ---- which layers of the current track reach this screen (input mapping)
        let all_ids: Vec<u32> = self.project.stage.screens.iter().map(|s| s.id).collect();
        egui::CollapsingHeader::new(RichText::new("Mappatura: layer su questo schermo").strong()).id_salt("m_scr_layers").default_open(true).show(ui, |ui| {
            let t = self.project.track_mut();
            if t.layers.is_empty() {
                ui.label(RichText::new("La traccia non ha layer").weak());
            }
            egui::ScrollArea::vertical().max_height(170.0).id_salt("m_scr_layers_scroll").show(ui, |ui| {
                for l in t.layers.iter_mut() {
                    let mut on = l.maps_to(id);
                    let kc = l.kind.colour();
                    let label = RichText::new(format!("{}  ({})", l.name, l.kind.label())).color(Color32::from_rgb(kc[0], kc[1], kc[2]));
                    if ui.checkbox(&mut on, label).changed() {
                        if on {
                            if !l.screens.contains(&id) {
                                l.screens.push(id);
                            }
                            if all_ids.iter().all(|s| l.screens.contains(s)) {
                                l.screens.clear();
                            }
                        } else {
                            if l.screens.is_empty() {
                                l.screens = all_ids.clone();
                            }
                            l.screens.retain(|s| *s != id);
                        }
                    }
                }
            });
            ui.label(RichText::new("Un layer spuntato su tutti gli schermi vale «Tutti gli schermi».").small().weak());
        });

        // ---- which virtual outputs carry this screen (output mapping)
        let mut open_map: Option<(u32, Option<usize>)> = None;
        let mut add_to: Option<u32> = None;
        let mut new_feed = false;
        egui::CollapsingHeader::new(RichText::new("Mappatura: uscite virtuali").strong()).id_salt("m_scr_feeds").default_open(true).show(ui, |ui| {
            let mut any = false;
            for f in &self.project.feeds {
                let regs: Vec<usize> = f.regions.iter().enumerate().filter(|(_, r)| r.source == id).map(|(i, _)| i).collect();
                if regs.is_empty() {
                    continue;
                }
                any = true;
                ui.horizontal(|ui| {
                    let ndi = if f.ndi { "  · NDI" } else { "" };
                    ui.label(format!("{}  {}×{}  ({} regioni){}", f.name, f.resolution[0], f.resolution[1], regs.len(), ndi));
                    if ui.small_button("Mappa…").clicked() {
                        open_map = Some((f.id, regs.first().copied()));
                    }
                });
            }
            if !any {
                ui.label(RichText::new("Questo schermo non è in nessuna uscita virtuale").weak());
            }
            ui.horizontal(|ui| {
                ui.menu_button("Aggiungi a un'uscita virtuale…", |ui| {
                    for f in &self.project.feeds {
                        if ui.button(format!("{}  {}×{}", f.name, f.resolution[0], f.resolution[1])).clicked() {
                            add_to = Some(f.id);
                            ui.close_menu();
                        }
                    }
                });
                if ui.button("Nuova uscita da questo schermo").clicked() {
                    new_feed = true;
                }
            });
        });
        if let Some(fid) = add_to {
            let s = self.project.stage.screens[si].clone();
            if let Some(f) = self.project.feeds.iter_mut().find(|f| f.id == fid) {
                f.regions.push(Region::full(&s, 0.0, 0.0));
                let ri = f.regions.len() - 1;
                open_map = Some((fid, Some(ri)));
            }
        }
        if new_feed {
            let s = self.project.stage.screens[si].clone();
            let fid = self.project.new_feed_id();
            self.project.feeds.push(Feed::new(fid, &format!("Uscita {}", s.name), s.resolution, vec![Region::full(&s, 0.0, 0.0)]));
            open_map = Some((fid, Some(0)));
        }
        if let Some((f, r)) = open_map {
            self.open_mapping(f, r);
            ui.close_menu();
        }

        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Inquadra").clicked() {
                let s = &self.project.stage.screens[si];
                let (c, sz) = (s.offset, s.size[0].max(s.size[1]));
                self.frame_object(c, sz);
                ui.close_menu();
            }
            if ui.button("Duplica").clicked() {
                let mut s = self.project.stage.screens[si].clone();
                s.id = self.project.new_screen_id();
                s.name = format!("{} copia", s.name);
                s.offset[0] += s.size[0] + 0.5;
                let nid = s.id;
                self.project.stage.screens.push(s);
                self.stage_sel = StageSel::Screen(nid);
                ui.close_menu();
            }
            if ui.button(RichText::new("Elimina").color(Color32::from_rgb(240, 110, 100))).clicked() {
                self.project.stage.screens.remove(si);
                for f in self.project.feeds.iter_mut() {
                    f.regions.retain(|r| r.source != id);
                }
                self.stage_sel = StageSel::None;
                self.ctx_obj = StageSel::None;
                ui.close_menu();
            }
        });
    }

    fn projector_menu(&mut self, ui: &mut egui::Ui, id: u32) {
        let Some(pi) = self.project.stage.projectors.iter().position(|p| p.id == id) else {
            ui.close_menu();
            return;
        };
        projector_props(ui, &mut self.project.stage.projectors[pi], "menu");

        // ---- the projector's picture (what it throws on the projection surfaces) → virtual outputs
        let key = self.project.stage.projectors[pi].source_key();
        let pres = self.project.stage.projectors[pi].resolution;
        let pname = self.project.stage.projectors[pi].name.clone();
        let mut open_map: Option<(u32, Option<usize>)> = None;
        let mut add_to: Option<u32> = None;
        let mut new_feed = false;
        egui::CollapsingHeader::new(RichText::new("Uscita del proiettore").strong()).id_salt("m_proj_out").default_open(true).show(ui, |ui| {
            // live picture of what it throws: it follows position and rotation as you change them
            if let Some(t) = self.tex_ids.get(&key).copied() {
                let w = 360.0;
                let h = w * pres[1].max(1) as f32 / pres[0].max(1) as f32;
                let r = ui.add(egui::Image::new((t, egui::Vec2::new(w, h))));
                ui.painter().rect_stroke(r.rect, 0.0, egui::Stroke::new(1.0_f32, Color32::from_rgb(150, 110, 200)), egui::StrokeKind::Outside);
                if self.proj_hits.get(&key).copied().unwrap_or(0) == 0 {
                    ui.painter().text(
                        r.rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Non illumina nessuna superficie di proiezione",
                        egui::FontId::proportional(12.0),
                        Color32::from_rgb(220, 180, 110),
                    );
                }
            }
            let n_surf = self.project.stage.screens.iter().filter(|s| s.is_projection()).count();
            let lit: Vec<String> = self
                .project
                .stage
                .screens
                .iter()
                .filter(|s| s.is_projection())
                .filter(|s| {
                    let (c, _, _, n) = s.frame();
                    self.project.stage.projectors[pi].light_at(c, n) > 0.0
                })
                .map(|s| s.name.clone())
                .collect();
            if n_surf == 0 {
                ui.label(RichText::new("Non ci sono superfici di proiezione: aggiungine una da Impostazioni › Palco.").weak());
            } else if lit.is_empty() {
                ui.label(RichText::new("Non illumina il centro di nessuna superficie di proiezione").weak());
            } else {
                ui.label(format!("Illumina: {}", lit.join(", ")));
            }
            let mut any = false;
            for f in &self.project.feeds {
                let regs: Vec<usize> = f.regions.iter().enumerate().filter(|(_, r)| r.source == key).map(|(i, _)| i).collect();
                if regs.is_empty() {
                    continue;
                }
                any = true;
                ui.horizontal(|ui| {
                    let ndi = if f.ndi { "  · NDI" } else { "" };
                    ui.label(format!("{}  {}×{}{}", f.name, f.resolution[0], f.resolution[1], ndi));
                    if ui.small_button("Mappa…").clicked() {
                        open_map = Some((f.id, regs.first().copied()));
                    }
                });
            }
            if !any {
                ui.label(RichText::new("La sua immagine non va ancora in nessuna uscita virtuale").weak());
            }
            ui.horizontal(|ui| {
                ui.menu_button("Aggiungi a un'uscita virtuale…", |ui| {
                    for f in &self.project.feeds {
                        if ui.button(format!("{}  {}×{}", f.name, f.resolution[0], f.resolution[1])).clicked() {
                            add_to = Some(f.id);
                            ui.close_menu();
                        }
                    }
                });
                if ui.button("Nuova uscita da questo proiettore").clicked() {
                    new_feed = true;
                }
            });
        });
        if let Some(fid) = add_to {
            if let Some(f) = self.project.feeds.iter_mut().find(|f| f.id == fid) {
                f.regions.push(Region::from_source(key, pres, 0.0, 0.0));
                open_map = Some((fid, Some(f.regions.len() - 1)));
            }
        }
        if new_feed {
            let fid = self.project.new_feed_id();
            self.project.feeds.push(Feed::new(fid, &format!("Uscita {pname}"), pres, vec![Region::from_source(key, pres, 0.0, 0.0)]));
            open_map = Some((fid, Some(0)));
        }
        if let Some((f, r)) = open_map {
            self.open_mapping(f, r);
            ui.close_menu();
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Inquadra").clicked() {
                let c = self.project.stage.projectors[pi].offset;
                self.frame_object(c, 6.0);
                ui.close_menu();
            }
            if ui.button("Duplica").clicked() {
                let mut p = self.project.stage.projectors[pi].clone();
                p.id = self.project.new_projector_id();
                p.name = format!("{} copia", p.name);
                p.offset[0] += 2.0;
                let nid = p.id;
                self.project.stage.projectors.push(p);
                self.stage_sel = StageSel::Projector(nid);
                ui.close_menu();
            }
            if ui.button(RichText::new("Elimina").color(Color32::from_rgb(240, 110, 100))).clicked() {
                self.project.stage.projectors.remove(pi);
                self.stage_sel = StageSel::None;
                self.ctx_obj = StageSel::None;
                ui.close_menu();
            }
        });
    }

    fn empty_menu(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Vista 3D").strong());
        ui.separator();
        let at = self.ctx_floor.unwrap_or([0.0, 0.0, 3.0]);
        if ui.button("+ Schermo LED qui").clicked() {
            let id = self.project.new_screen_id();
            self.project.stage.screens.push(Screen {
                id,
                name: format!("Schermo {id}"),
                offset: [at[0], 1.6, at[2]],
                rotation: [0.0, 0.0, 0.0],
                size: [4.0, 2.25],
                resolution: [1280, 720],
                alpha: 1.0,
                content: 0,
                master_fade: 1.0,
                kind: ScreenKind::Led,
            });
            self.stage_sel = StageSel::Screen(id);
            ui.close_menu();
        }
        if ui.button("+ Proiettore qui").clicked() {
            let id = self.project.new_projector_id();
            self.project.stage.projectors.push(Projector {
                id,
                name: format!("Proiettore {id}"),
                offset: [at[0], 7.0, at[2]],
                rotation: [-15.0, 0.0, 0.0],
                colour: [0.6, 1.0, 0.4],
                render_mode: 3,
                lumens: 15000.0,
                fov: 40.0,
                throw: 15.0,
                resolution: [1920, 1080],
            });
            self.stage_sel = StageSel::Projector(id);
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Ripristina camera").clicked() {
            self.cam = crate::view3d::Cam::default();
            ui.close_menu();
        }
        ui.label(RichText::new("Tasto destro su uno schermo o un proiettore per modificarlo").small().weak());
    }
}
