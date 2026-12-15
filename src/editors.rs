//! Floating layer editors (module fields with keyframes) and the cue list.

use crate::app::App;
use crate::fields::*;
use crate::model::*;
use crate::render::CLIPS;
use eframe::egui;
use egui::{Color32, RichText, Vec2};

impl App {
    pub fn editor_windows(&mut self, ctx: &egui::Context) {
        let ids = self.editors.clone();
        let mut close = vec![];
        let screen = ctx.screen_rect();
        for (n, id) in ids.iter().enumerate() {
            let Some(orig) = self.project.track().find(*id).cloned() else {
                close.push(*id);
                continue;
            };
            let mut layer = orig.clone();
            let mut open = true;
            let local = self.beat - layer.start;
            let c = layer.kind.colour();
            let title = RichText::new(format!("■ {}", layer.name)).size(12.0).color(Color32::from_rgb(c[0], c[1], c[2]));
            let screens: Vec<(u32, String)> = self.project.stage.screens.iter().map(|s| (s.id, s.name.clone())).collect();
            let mut jump_to: Option<f64> = None;
            let wid = egui::Id::new(("editor", *id));
            let w = egui::Window::new(title)
                .id(wid)
                .open(&mut open)
                .default_pos(egui::pos2(screen.right() - 380.0 - n as f32 * 26.0, 60.0 + n as f32 * 26.0))
                .default_width(340.0)
                .resizable(true);
            let w = self.panels.place(wid, w);
            if let Some(r) = w.show(ctx, |ui| {
                editor_body(ui, &mut layer, local, &screens, &mut jump_to);
            }) {
                self.panels.track(ctx, wid, r.response.rect);
                self.panels.lock_button(ctx, wid, r.response.rect, true);
            }
            if layer != orig {
                if let Some(l) = self.project.track_mut().find_mut(*id) {
                    *l = layer;
                }
            }
            if let Some(b) = jump_to {
                self.jump(b);
            }
            if !open {
                close.push(*id);
            }
        }
        self.editors.retain(|i| !close.contains(i));
    }

    pub fn cue_window(&mut self, ctx: &egui::Context) {
        if !self.show_cues {
            return;
        }
        let mut open = true;
        let mut jump_to = None;
        let beat = self.beat;
        let spb = self.project.track().sec_per_beat();
        let fps = self.project.fps;
        let wid = egui::Id::new("cue_window");
        let w = egui::Window::new("Lista cue").id(wid).open(&mut open).default_width(420.0).default_pos(egui::pos2(300.0, 120.0));
        let w = self.panels.place(wid, w);
        let shown = w.show(ctx, |ui| {
                let t = self.project.track_mut();
                ui.horizontal(|ui| {
                    if ui.button("+ Nota al cursore").clicked() {
                        t.cues.push(Cue { beat, note: "Nota".into(), section: false, at_end: 0 });
                        t.sort_cues();
                    }
                    if ui.button("+ Sezione al cursore").clicked() {
                        t.cues.push(Cue { beat, note: "Sezione".into(), section: true, at_end: 0 });
                        t.sort_cues();
                    }
                });
                ui.separator();
                let mut remove = None;
                let mut resort = false;
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    egui::Grid::new("cues").num_columns(6).striped(true).spacing([8.0, 4.0]).show(ui, |ui| {
                        ui.label(RichText::new("").small());
                        ui.label(RichText::new("Battito").strong());
                        ui.label(RichText::new("Tempo").strong());
                        ui.label(RichText::new("Nota").strong());
                        ui.label(RichText::new("Sezione").strong());
                        ui.label("");
                        ui.end_row();
                        for (i, c) in t.cues.iter_mut().enumerate() {
                            let current = c.beat <= beat + 1e-9;
                            if ui.button(if current { "▶" } else { "▷" }).on_hover_text("Vai a questa cue").clicked() {
                                jump_to = Some(c.beat);
                            }
                            let r = ui.add(crate::fields::dv(&mut c.beat).speed(0.25).range(0.0..=1.0e6).custom_formatter(|v, _| bar_beat(v)));
                            if r.drag_stopped() || r.lost_focus() {
                                resort = true;
                            }
                            ui.label(RichText::new(timecode(c.beat * spb, fps)).monospace().small());
                            ui.add(egui::TextEdit::singleline(&mut c.note).desired_width(130.0));
                            ui.checkbox(&mut c.section, "");
                            if ui.button("×").clicked() {
                                remove = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                });
                if let Some(i) = remove {
                    t.cues.remove(i);
                }
                if resort {
                    t.sort_cues();
                }
                if t.cues.is_empty() {
                    ui.label(RichText::new("Nessuna cue. Doppio clic sul righello della timeline per aggiungerne una.").weak());
                }
            });
        if let Some(r) = shown {
            self.panels.track(ctx, wid, r.response.rect);
            self.panels.lock_button(ctx, wid, r.response.rect, true);
        }
        if let Some(b) = jump_to {
            self.jump(b);
        }
        self.show_cues = open;
    }
}

fn editor_body(ui: &mut egui::Ui, layer: &mut Layer, local: f64, screens: &[(u32, String)], jump_to: &mut Option<f64>) {
    ui.horizontal(|ui| {
        ui.label("Nome");
        ui.add(egui::TextEdit::singleline(&mut layer.name).desired_width(170.0));
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Tipo: {}", layer.kind.label())).weak());
        if layer.kind.is_effect() {
            ui.label(RichText::new("(effetto sui layer sotto)").weak().small());
        }
    });
    let can_move = !layer.locked && !layer.anchored;
    ui.horizontal(|ui| {
        ui.label("Inizio");
        ui.add_enabled(can_move, crate::fields::dv(&mut layer.start).speed(0.25).range(0.0..=1.0e6).custom_formatter(|v, _| bar_beat(v)));
        ui.label("Durata");
        ui.add_enabled(can_move, crate::fields::dv(&mut layer.length).speed(0.25).range(0.25..=1.0e6).suffix(" batt."));
    });
    ui.horizontal(|ui| {
        let mut mute = !layer.render;
        if ui.toggle_value(&mut mute, "Mute").changed() {
            layer.render = !mute;
        }
        ui.toggle_value(&mut layer.isolated, "Isola");
        let mut dis = !layer.enabled;
        if ui.toggle_value(&mut dis, "Disabilita").changed() {
            layer.enabled = !dis;
        }
        ui.toggle_value(&mut layer.locked, "Blocca");
        ui.toggle_value(&mut layer.anchored, "Ancora");
    });
    let active = local >= 0.0 && local < layer.length;
    ui.label(
        RichText::new(if active {
            format!("Cursore dentro il layer: {:.2} battiti dall'inizio", local)
        } else {
            "Cursore fuori dal layer: i keyframe vengono messi al tempo del cursore".to_string()
        })
        .small()
        .color(if active { Color32::from_rgb(140, 200, 140) } else { Color32::from_rgb(200, 170, 110) }),
    );

    egui::CollapsingHeader::new("Mappatura (schermi)").default_open(false).show(ui, |ui| {
        let mut all = layer.screens.is_empty();
        if ui.checkbox(&mut all, "Tutti gli schermi").changed() {
            if all {
                layer.screens.clear();
            } else {
                layer.screens = screens.iter().map(|s| s.0).collect();
            }
        }
        if !all {
            for (sid, name) in screens {
                let mut on = layer.screens.contains(sid);
                if ui.checkbox(&mut on, name).changed() {
                    if on {
                        layer.screens.push(*sid);
                    } else {
                        layer.screens.retain(|x| x != sid);
                    }
                }
            }
        }
    });

    egui::ScrollArea::vertical().max_height((ui.ctx().screen_rect().height() - 560.0).clamp(160.0, 470.0)).auto_shrink([false, true]).show(ui, |ui| {
        let defs = layer.kind.fields();
        let mut groups: Vec<&str> = vec![];
        for d in &defs {
            if !groups.contains(&d.group) {
                groups.push(d.group);
            }
        }
        for g in groups {
            egui::CollapsingHeader::new(RichText::new(g).strong()).id_salt(("grp", layer.id, g)).default_open(true).show(ui, |ui| {
                egui::Grid::new(("fields", layer.id, g)).num_columns(3).spacing([6.0, 4.0]).show(ui, |ui| {
                    for d in defs.iter().filter(|d| d.group == g) {
                        field_row(ui, layer, d, local, jump_to);
                        ui.end_row();
                    }
                });
            });
        }
    });
    let nk: usize = layer.keys.values().map(|s| s.keys.len()).sum();
    ui.separator();
    ui.label(
        RichText::new(format!("{nk} keyframe · il rombo aggiunge/toglie un keyframe al cursore · tasto destro sul rombo per altre opzioni"))
            .small()
            .weak(),
    );
}

fn field_row(ui: &mut egui::Ui, layer: &mut Layer, d: &FieldDef, local: f64, jump_to: &mut Option<f64>) {
    let seq = layer.keys.get(d.key).cloned().unwrap_or_default();
    let sequenced = !seq.keys.is_empty();
    let at_key = seq.index_at(local);
    let (filled, colr) = match (sequenced, at_key.is_some()) {
        (_, true) => (true, Color32::from_rgb(255, 220, 90)),
        (true, false) => (false, Color32::from_rgb(220, 190, 90)),
        _ => (false, Color32::from_gray(95)),
    };
    let (rect, kb) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), egui::Sense::click());
    {
        let c = rect.center();
        let s = if kb.hovered() { 6.0 } else { 5.0 };
        let pts = vec![c + Vec2::new(0.0, -s), c + Vec2::new(s, 0.0), c + Vec2::new(0.0, s), c + Vec2::new(-s, 0.0)];
        let fill = if filled { colr } else { Color32::TRANSPARENT };
        ui.painter().add(egui::Shape::convex_polygon(pts, fill, egui::Stroke::new(1.2_f32, colr)));
    }
    let kb = kb.on_hover_text(if at_key.is_some() { "Togli il keyframe al cursore" } else { "Aggiungi un keyframe al cursore" });
    if kb.clicked() {
        if let Some(i) = at_key {
            let s = layer.keys.get_mut(d.key).unwrap();
            let v = s.keys[i].v.clone();
            s.keys.remove(i);
            if s.keys.is_empty() {
                layer.keys.remove(d.key);
                layer.params.insert(d.key.to_string(), v);
            }
        } else {
            layer.add_key(d.key, local);
        }
    }
    kb.context_menu(|ui| {
        ui.label(RichText::new(d.label).strong());
        if sequenced {
            if let Some(s) = layer.keys.get_mut(d.key) {
                ui.checkbox(&mut s.looping, "Ripeti la sequenza (looping)");
                let idx = s.keys.iter().rposition(|k| k.t <= local + 1e-3).unwrap_or(0);
                ui.label("Interpolazione dal keyframe corrente:");
                ui.horizontal(|ui| {
                    for (i, n) in INTERP.iter().enumerate() {
                        if ui.selectable_label(s.keys[idx].interp as usize == i, *n).clicked() {
                            s.keys[idx].interp = i as u8;
                        }
                    }
                });
                ui.separator();
                ui.label("Vai al keyframe:");
                ui.horizontal_wrapped(|ui| {
                    for k in &s.keys {
                        if ui.small_button(format!("{:.2}", k.t)).clicked() {
                            *jump_to = Some(layer.start + k.t);
                        }
                    }
                });
            }
            ui.separator();
            if ui.button("Togli tutti i keyframe").clicked() {
                let v = layer.value(d.key, local);
                layer.keys.remove(d.key);
                layer.params.insert(d.key.to_string(), v);
                ui.close_menu();
            }
        } else {
            ui.label(RichText::new("Nessun keyframe: il valore è fisso").weak());
        }
    });

    ui.label(d.label);
    let cur = layer.value(d.key, local);
    let new;
    match d.kind {
        Kind::Float { min, max, speed } => {
            let mut v = cur.f();
            if max - min <= 1.0 + 1e-6 && min >= 0.0 {
                ui.add(crate::fields::slider(&mut v, min..=max).max_decimals(3));
            } else {
                ui.add(crate::fields::dv(&mut v).speed(speed).range(min..=max).max_decimals(3));
            }
            new = FieldValue::F(v);
        }
        Kind::Int { min, max } => {
            let mut v = cur.f().round() as i32;
            ui.add(crate::fields::dv(&mut v).range(min..=max));
            new = FieldValue::F(v as f32);
        }
        Kind::Choice(opts) => {
            let mut i = cur.i().min(opts.len().saturating_sub(1));
            egui::ComboBox::from_id_salt(("ch", layer.id, d.key)).selected_text(opts[i]).width(150.0).show_ui(ui, |ui| {
                for (k, o) in opts.iter().enumerate() {
                    ui.selectable_value(&mut i, k, *o);
                }
            });
            new = FieldValue::I(i);
        }
        Kind::Colour => {
            let mut c = cur.c();
            ui.color_edit_button_rgba_unmultiplied(&mut c);
            new = FieldValue::C(c);
        }
        Kind::Vec2 { speed } => {
            let mut v = cur.v2();
            ui.horizontal(|ui| {
                ui.add(crate::fields::dv(&mut v[0]).speed(speed).max_decimals(3).prefix("x "));
                ui.add(crate::fields::dv(&mut v[1]).speed(speed).max_decimals(3).prefix("y "));
            });
            new = FieldValue::V2(v);
        }
        Kind::Media => {
            let s = cur.s().to_string();
            let shown = match (s.strip_prefix("clip:"), s.strip_prefix(crate::live::PREFIX)) {
                (Some(n), _) => format!("▶ {n}"),
                (_, Some(d)) => format!("📹 {d}"),
                _ => std::path::Path::new(&s)
                    .file_name()
                    .map(|f| {
                        let icon = if crate::video::is_video(&s) { "🎬" } else { "🖼" };
                        format!("{icon} {}", f.to_string_lossy())
                    })
                    .unwrap_or_else(|| "(nessuno)".into()),
            };
            let mut chosen = s.clone();
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("media", layer.id)).selected_text(shown).width(150.0).show_ui(ui, |ui| {
                    for c in CLIPS {
                        let v = format!("clip:{c}");
                        ui.selectable_value(&mut chosen, v, format!("▶ {c}"));
                    }
                });
                if ui.button("File…").on_hover_text("Usa un file video (MP4, MOV, AVI, MKV…) o un'immagine (PNG, JPG)").clicked() {
                    let mut all: Vec<&str> = crate::video::VIDEO_EXTS.to_vec();
                    all.extend(crate::media::IMAGE_EXTS);
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Video e immagini", &all)
                        .add_filter("Video", crate::video::VIDEO_EXTS)
                        .add_filter("Immagini", crate::media::IMAGE_EXTS)
                        .pick_file()
                    {
                        chosen = p.to_string_lossy().to_string();
                    }
                }
            });
            if crate::video::is_video(&s) {
                if let Ok(p) = crate::video::probe(&s) {
                    let dec = crate::video::decoder_for(&s);
                    let dec = if dec.is_empty() { String::new() } else { format!(" · decodifica: {dec}") };
                    ui.label(egui::RichText::new(format!("{}×{} · {:.2} fps{dec}", p.w, p.h, p.fps)).small().weak());
                }
            }
            new = FieldValue::S(chosen);
        }
        Kind::LiveDevice => {
            let s = cur.s().to_string();
            let mut chosen = s.clone();
            let ndi = layer.kind == crate::model::ModuleKind::NdiInput;
            let shown = if s.is_empty() {
                if ndi { "(scegli una sorgente NDI)".to_string() } else { "(scegli un ingresso)".to_string() }
            } else {
                crate::live::label(&s)
            };
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("live", layer.id)).selected_text(shown).width(220.0).show_ui(ui, |ui| {
                    // an NDI layer lists only NDI sources, a live layer only cards and cameras
                    let devs: Vec<String> = crate::live::devices(false).into_iter().filter(|d| d.starts_with(crate::live::NDI_PREFIX) == ndi).collect();
                    if crate::live::searching() {
                        ui.label(egui::RichText::new(if ndi { "ricerca delle sorgenti NDI…" } else { "ricerca degli ingressi…" }).small().weak());
                    } else if devs.is_empty() {
                        let msg = if ndi { "Nessuna sorgente NDI trovata in rete: premi Aggiorna o scrivi il nome qui sotto" } else { "Nessun ingresso trovato: collega la scheda e premi Aggiorna" };
                        ui.label(egui::RichText::new(msg).small().weak());
                    }
                    // the current one stays visible even when it isn't found right now
                    if !s.is_empty() && !devs.contains(&s) {
                        ui.selectable_value(&mut chosen, s.clone(), format!("{} (non trovato)", crate::live::label(&s)));
                    }
                    for d in devs {
                        ui.selectable_value(&mut chosen, d.clone(), crate::live::label(&d));
                    }
                });
                let tip = if ndi { "Cerca di nuovo le sorgenti NDI in rete" } else { "Cerca di nuovo schede di acquisizione e webcam" };
                if ui.button("Aggiorna").on_hover_text(tip).clicked() {
                    crate::live::devices(true);
                }
            });
            if ndi {
                // a source that isn't announced yet can be typed by name: "PC-REGIA (OBS)"
                let mut name = chosen.trim_start_matches(crate::live::NDI_PREFIX).to_string();
                ui.horizontal(|ui| {
                    ui.label("Nome:");
                    let r = ui.add(egui::TextEdit::singleline(&mut name).hint_text("COMPUTER (Sorgente)").desired_width(200.0));
                    if r.changed() {
                        chosen = if name.trim().is_empty() { String::new() } else { format!("{}{}", crate::live::NDI_PREFIX, name) };
                    }
                });
                ui.label(egui::RichText::new("Sorgenti NDI in rete (OBS, vMix, TriCaster, telecamere NDI, NDI Tools). Serve NDI Runtime installato").small().weak());
            } else {
                ui.label(egui::RichText::new("Schede Blackmagic (driver Desktop Video), altre schede di acquisizione e webcam").small().weak());
            }
            new = FieldValue::S(chosen);
        }
        Kind::AudioFile => {
            let s = cur.s().to_string();
            let shown = std::path::Path::new(&s).file_name().map(|f| format!("🔊 {}", f.to_string_lossy())).unwrap_or_else(|| "(nessuno)".into());
            let mut chosen = s.clone();
            ui.horizontal(|ui| {
                ui.label(shown);
                if ui.button("File…").on_hover_text("Usa un file audio (WAV, MP3, AAC, FLAC, OGG…)").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Audio", crate::media::AUDIO_EXTS).pick_file() {
                        chosen = p.to_string_lossy().to_string();
                    }
                }
            });
            if !s.is_empty() {
                if let Some(d) = crate::media::duration(&s) {
                    ui.label(egui::RichText::new(format!("durata {:.1} s", d)).small().weak());
                }
            }
            new = FieldValue::S(chosen);
        }
    }
    if new != cur {
        layer.set_value(d.key, new, local);
    }
}
