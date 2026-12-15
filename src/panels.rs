//! Floating panels (timeline, side bar, layer editors, cue and track lists) that can be put
//! anywhere over the stage and snap to each other and to the window's edges when let go.

use eframe::egui;
use egui::{Color32, Id, Pos2, Rect, Stroke, Vec2};
use std::collections::{HashMap, HashSet};

/// How close (points) an edge must come to another to snap to it.
const SNAP: f32 = 14.0;

#[derive(Default)]
pub struct Panels {
    /// Panels drawn this frame and the previous one: their place on screen.
    now: Vec<(Id, Rect)>,
    last: Vec<(Id, Rect)>,
    /// Where each panel was at the previous frame, to see which one is being moved.
    prev: HashMap<Id, Rect>,
    moving: HashSet<Id>,
    /// Snapped places to apply at the next frame.
    pending: HashMap<Id, Pos2>,
    /// The area panels live in (below the menu bar).
    bounds: Option<Rect>,
    guides: Vec<[Pos2; 2]>,
    /// Panels whose place is locked (padlock in their title bar).
    pub locked: HashSet<Id>,
    /// Places from a loaded layout, used as each panel's starting place.
    preset: HashMap<Id, Rect>,
}

/// The panels a layout remembers, by a name that stays the same between runs.
pub const PANEL_KEYS: &[&str] = &["timeline_window", "side_window", "cue_window", "tracks_window"];

/// A saved arrangement of the panels.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Layout {
    pub name: String,
    pub floating: bool,
    pub show_side: bool,
    pub show_cues: bool,
    pub show_tracks: bool,
    /// Panel name → left, top, width, height.
    pub rects: Vec<(String, [f32; 4])>,
    pub locked: Vec<String>,
    pub tl_size: Option<[f32; 2]>,
}

/// Where layouts are kept: %APPDATA%\VideoPizza\layout.json.
fn layouts_file() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("PALCO_LAYOUT_FILE") {
        return Some(p.into());
    }
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))?;
    Some(base.join("VideoPizza").join("layout.json"))
}

/// The layouts saved so far.
pub fn load_layouts() -> Vec<Layout> {
    layouts_file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Keep the layouts on disk.
pub fn store_layouts(list: &[Layout]) -> Result<(), String> {
    let p = layouts_file().ok_or("cartella dei dati non trovata")?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let s = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    std::fs::write(p, s).map_err(|e| e.to_string())
}

impl Panels {
    /// Start of a frame: `bounds` is the free area of the window.
    pub fn begin_frame(&mut self, bounds: Rect) {
        self.last = std::mem::take(&mut self.now);
        self.bounds = Some(bounds);
        self.guides.clear();
    }

    /// Give a panel its snapped place, if it has one waiting, its place from a loaded layout,
    /// and hold it still when it is locked.
    pub fn place<'a>(&mut self, id: Id, w: egui::Window<'a>) -> egui::Window<'a> {
        let mut w = w;
        if let Some(r) = self.preset.get(&id) {
            // the saved rect is the whole panel; its content is smaller by the title and frame
            w = w.default_pos(r.min).default_size((r.size() - Vec2::new(14.0, 38.0)).max(Vec2::splat(60.0)));
        }
        if self.locked.contains(&id) {
            w = w.movable(false).resizable(false);
        }
        match self.pending.remove(&id) {
            Some(p) => w.current_pos(p),
            None => w,
        }
    }

    pub fn is_locked(&self, id: Id) -> bool {
        self.locked.contains(&id)
    }

    /// The padlock in a panel's title bar (left of its close button when it has one).
    pub fn lock_button(&mut self, ctx: &egui::Context, id: Id, rect: Rect, has_close: bool) {
        let off = if has_close { 44.0 } else { 24.0 };
        let locked = self.locked.contains(&id);
        let mut toggle = false;
        egui::Area::new(Id::new(("panel_lock", id)))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(rect.right() - off, rect.top() + 5.0))
            .show(ctx, |ui| {
                let tip = if locked { "Posizione bloccata: clic per sbloccare" } else { "Blocca la posizione e la misura di questa finestra" };
                let (r, resp) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::click());
                let resp = resp.on_hover_text(tip);
                let c = if locked {
                    Color32::from_rgb(255, 170, 70)
                } else if resp.hovered() {
                    Color32::from_gray(220)
                } else {
                    Color32::from_gray(140)
                };
                let p = ui.painter();
                // body
                let body = Rect::from_min_size(Pos2::new(r.left() + 2.5, r.top() + 6.5), Vec2::new(9.0, 7.0));
                p.rect_filled(body, 1.5, c);
                // shackle: closed over the body, or lifted and open on one side
                let lift = if locked { 0.0 } else { 2.0 };
                let (x0, x1) = (body.left() + 2.0, body.right() - 2.0);
                let top = r.top() + 1.5 - lift;
                let s = egui::Stroke::new(1.4_f32, c);
                let rad = 2.6;
                let pts: Vec<Pos2> = (0..=12)
                    .map(|k| {
                        let a = std::f32::consts::PI * k as f32 / 12.0;
                        Pos2::new((x0 + x1) * 0.5 - (x1 - x0) * 0.5 * a.cos(), top + rad - rad * a.sin())
                    })
                    .collect();
                p.add(egui::Shape::line(pts, s));
                p.line_segment([Pos2::new(x1, top + rad), Pos2::new(x1, body.top())], s);
                if locked {
                    p.line_segment([Pos2::new(x0, top + rad), Pos2::new(x0, body.top())], s);
                }
                if resp.clicked() {
                    toggle = true;
                }
            });
        if toggle {
            if locked {
                self.locked.remove(&id);
            } else {
                self.locked.insert(id);
            }
        }
    }

    /// The current place of a panel drawn at the last frame.
    pub fn rect_of(&self, id: Id) -> Option<Rect> {
        self.now.iter().chain(self.last.iter()).find(|(i, _)| *i == id).map(|(_, r)| *r)
    }

    /// Use a layout's places (the caller resets the window memory so they take effect).
    pub fn set_preset(&mut self, rects: HashMap<Id, Rect>, locked: HashSet<Id>) {
        self.preset = rects;
        self.locked = locked;
        self.pending.clear();
        self.moving.clear();
        self.prev.clear();
    }

    /// After a panel is drawn: remember where it is and, when the mouse lets it go after
    /// moving it, line it up with the nearest edges.
    pub fn track(&mut self, ctx: &egui::Context, id: Id, rect: Rect) {
        self.now.push((id, rect));
        let (down, released) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.primary_released()));
        if let Some(p) = self.prev.get(&id) {
            let moved = (p.min - rect.min).length() > 0.1;
            let same_size = (p.size() - rect.size()).length() < 0.5;
            if down && moved && same_size {
                self.moving.insert(id);
            }
        }
        self.prev.insert(id, rect);
        if !self.moving.contains(&id) {
            return;
        }
        let (d, guides) = self.snap_offset(id, rect);
        if down {
            self.guides.extend(guides);
        }
        if released || !down {
            self.moving.remove(&id);
            if d != Vec2::ZERO {
                self.pending.insert(id, rect.min + d);
                ctx.request_repaint();
            }
        }
    }

    /// How far to move `rect` so its edges meet the nearest other panel or window edge.
    fn snap_offset(&self, id: Id, rect: Rect) -> (Vec2, Vec<[Pos2; 2]>) {
        let mut xs: Vec<f32> = vec![];
        let mut ys: Vec<f32> = vec![];
        let mut others: Vec<Rect> = self.last.iter().filter(|(o, _)| *o != id).map(|(_, r)| *r).collect();
        if let Some(b) = self.bounds {
            others.push(b);
        }
        for r in &others {
            xs.extend([r.left(), r.right()]);
            ys.extend([r.top(), r.bottom()]);
        }
        let best = |edges: [f32; 2], cands: &[f32]| -> Option<(f32, f32)> {
            let mut out: Option<(f32, f32)> = None;
            for e in edges {
                for &c in cands {
                    let d = c - e;
                    if d.abs() < SNAP && out.map(|o| d.abs() < o.0.abs()).unwrap_or(true) {
                        out = Some((d, c));
                    }
                }
            }
            out
        };
        let mut guides = vec![];
        let mut off = Vec2::ZERO;
        if let Some((d, c)) = best([rect.left(), rect.right()], &xs) {
            off.x = d;
            guides.push([Pos2::new(c, rect.top() - 40.0), Pos2::new(c, rect.bottom() + 40.0)]);
        }
        if let Some((d, c)) = best([rect.top(), rect.bottom()], &ys) {
            off.y = d;
            guides.push([Pos2::new(rect.left() - 40.0, c), Pos2::new(rect.right() + 40.0, c)]);
        }
        (off, guides)
    }

    /// Lines showing where a panel being moved will snap.
    pub fn paint_guides(&self, ctx: &egui::Context) {
        if self.guides.is_empty() {
            return;
        }
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("snap_guides")));
        for g in &self.guides {
            p.line_segment(*g, Stroke::new(1.5_f32, Color32::from_rgb(80, 200, 255)));
        }
    }
}
