//! The main window: menus, stage panel, 3D visualiser / outputs, timeline and editors.

use crate::model::*;
use crate::render::*;
use crate::timeline::TimelineState;
use crate::view3d::*;
use eframe::egui;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;

/// Screen pictures: smooth when enlarged, and mipmapped so a full-resolution picture shown
/// small (Stage, thumbnails) stays clean instead of flickering.
const SCREEN_TEX: egui::TextureOptions = egui::TextureOptions {
    magnification: egui::TextureFilter::Linear,
    minification: egui::TextureFilter::Linear,
    wrap_mode: egui::TextureWrapMode::ClampToEdge,
    mipmap_mode: Some(egui::TextureFilter::Linear),
};

#[derive(Clone, Copy, PartialEq)]
pub enum PlayMode {
    Play,
    Section,
    Loop,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ViewMode {
    /// "Stage": the 3D view.
    Stage,
    /// "Feed": mapping and output management.
    Outputs,
}

#[derive(Clone, Copy, PartialEq)]
pub enum StageSel {
    None,
    Screen(u32),
    Projector(u32),
}

pub struct App {
    pub project: Project,
    pub stable: Project,
    pub history: Vec<Project>,
    pub future: Vec<Project>,
    pub path: Option<PathBuf>,
    pub engine: Engine,
    pub textures: HashMap<u32, egui::TextureHandle>,
    pub beat: f64,
    pub playing: bool,
    pub play_mode: PlayMode,
    pub loop_range: (f64, f64),
    pub jumped: bool,
    pub wall: f64,
    pub cam: Cam,
    pub view_mode: ViewMode,
    pub selected: Vec<u64>,
    pub editors: Vec<u64>,
    pub clipboard: Vec<Layer>,
    pub tl: TimelineState,
    pub show_cues: bool,
    pub show_help: bool,
    pub stage_sel: StageSel,
    pub screenshot: Option<PathBuf>,
    pub frame: u64,
    pub shot_requested: bool,
    pub status: String,
    pub displays: Vec<crate::displays::DisplayInfo>,
    pub active_outputs: Vec<String>,
    pub identify: bool,
    pub map: crate::outputs::MapState,
    pub ndi: HashMap<u32, crate::ndi::NdiOut>,
    pub ndi_error: Option<String>,
    pub ndi_retry_at: f64,
    pub screen_bufs: HashMap<u32, (usize, usize, Vec<Px>)>,
    /// Self-test: turn NDI on, check the source is visible on the network, write the result here.
    pub ndi_test: Option<PathBuf>,
    /// Object under the mouse when the 3D view's right-click menu was opened.
    /// The stage object whose properties window is open (right-click on it in the 3D view).
    pub ctx_obj: StageSel,
    /// The properties window was just opened for another object: put it back on the right.
    pub obj_win_new: bool,
    /// Point on the floor under the mouse at that moment.
    pub ctx_floor: Option<[f32; 3]>,
    /// The side panel (show, tracks, stage, outputs): hidden until right-click on empty space.
    /// The Impostazioni window open, and its tab (see SETTINGS_TABS).
    pub show_side: bool,
    pub settings_tab: usize,
    /// A track being dragged in the track list (its index).
    pub track_drag: Option<usize>,
    /// How many pixels of each projector's picture land on a projection surface.
    pub proj_hits: HashMap<u32, usize>,
    /// Layout and snapping options of the screen preview.
    pub pv: crate::preview::PreviewState,
    /// Tracks playing or paused in the background (track index → playhead).
    pub bg: HashMap<usize, crate::tracks::Player>,
    pub show_tracks: bool,
    /// Output windows: frame counter, and when each one was last moved / made full screen.
    pub out_tick: u64,
    pub out_fix: HashMap<String, u64>,
    /// Last known placement of each output window (for the output self-test).
    pub out_report: HashMap<String, String>,
    /// Frame rate: smoothed, shown value, and when it was last updated.
    pub fps_avg: f32,
    /// When the next frame should start (frame pacing, since windows don't wait for vsync).
    pub frame_next: Option<std::time::Instant>,
    /// Floating panels: timeline and side bar as movable panels that snap together.
    pub floating: bool,
    pub panels: crate::panels::Panels,
    /// Where the floating timeline is this frame.
    pub tl_win_rect: Option<Rect>,
    /// Size of the floating timeline's content (set with its corner grip).
    pub tl_size: Option<Vec2>,
    /// Saved layouts, the name being typed, and a layout to apply at the next frame.
    pub layouts: Vec<crate::panels::Layout>,
    pub layout_name: String,
    pub layout_to_apply: Option<crate::panels::Layout>,
    /// Show mode while it is on.
    pub show: Option<crate::showmode::ShowMode>,
    /// MIDI input, SMPTE timecode and MIDI links.
    pub control: crate::control::Control,
    /// Local control by the MCP server (videopizza-mcp.exe), and its info window.
    pub remote: Option<crate::remote::Remote>,
    pub show_mcp: bool,
    /// Aiuto › Chat con Claude (Claude Code in the background, driving VideoPizza through MCP).
    pub chat: crate::chat::Chat,
    /// Test hook PALCO_CHAT: a message sent once at start.
    pub chat_test: Option<String>,
    /// Ctrl+V held down at the last frame.
    pub ctrl_v_was: bool,
    /// Sound output for audio layers (opened when the show has one).
    pub audio: Option<crate::audio::Audio>,
    /// Load test (PALCO_STRESS): report file and (start time, frames, video uploads) once measuring.
    pub stress: Option<(String, Option<(std::time::Instant, u64, u64)>)>,
    pub frames_drawn: u64,
    /// Seconds spent in update() and in render_canvases() (load test).
    pub prof: [f64; 2],
    /// Start of the previous frame and the intervals between frames (load test).
    pub last_frame_at: Option<std::time::Instant>,
    /// The display refresh period as measured (seconds).
    pub avg_period: f64,
    /// The desktop refresh the last frame started after, and the exact refresh period from
    /// Windows (0 when unknown).
    pub last_refresh: Option<i64>,
    pub refresh_period: f64,
    pub intervals: Vec<f32>,
    pub fps_shown: f32,
    /// Vista menu: show the output fps / the computer load next to Stage and Feed.
    pub show_fps: bool,
    pub show_usage: bool,
    pub fps_last: f64,
    /// Index into PREVIEW_QUALITY: how sharp Stage and the mapping previews are.
    pub preview_q: usize,
    /// Drawing on the graphics card (else the processor); its state and any error.
    pub use_gpu: bool,
    pub gpu: Option<crate::gpu::Gpu>,
    pub gpu_tried: bool,
    pub gpu_error: Option<String>,
    /// What egui shows for each source (screen id / projector key), card or processor.
    pub tex_ids: HashMap<u32, egui::TextureId>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<PathBuf>, open: Option<PathBuf>) -> Self {
        style(&cc.egui_ctx);
        // the MCP server can reach VideoPizza (not while taking a test picture)
        let remote_on = screenshot.is_none() || std::env::var("PALCO_MCP_WIN").is_ok() || std::env::var("PALCO_CHAT").is_ok();
        // look for capture cards, the webcam and NDI sources in the background, so the lists
        // are ready when opened
        crate::live::devices(false);
        // opens with one LED screen, 50 people and a test pattern (the test switches use the example show)
        let mut project = if std::env::vars().any(|(k, _)| k.starts_with("PALCO_")) { Project::demo() } else { Project::blank() };
        let mut path = None;
        let mut status = String::from("Pronto");
        if let Some(p) = open {
            match load(&p) {
                Ok(pr) => {
                    project = pr;
                    path = Some(p);
                }
                Err(e) => status = e,
            }
        }
        let mut app = App {
            stable: project.clone(),
            project,
            history: vec![],
            future: vec![],
            path,
            engine: Engine::default(),
            textures: HashMap::new(),
            beat: 0.0,
            playing: false,
            play_mode: PlayMode::Play,
            loop_range: (0.0, 0.0),
            jumped: true,
            wall: 0.0,
            cam: Cam::default(),
            view_mode: ViewMode::Stage,
            selected: vec![],
            editors: vec![],
            clipboard: vec![],
            tl: TimelineState::default(),
            show_cues: false,
            show_help: false,
            stage_sel: StageSel::None,
            screenshot,
            frame: 0,
            shot_requested: false,
            status,
            displays: vec![],
            active_outputs: vec![],
            identify: false,
            map: crate::outputs::MapState::default(),
            ndi: HashMap::new(),
            ndi_error: None,
            ndi_retry_at: 0.0,
            screen_bufs: HashMap::new(),
            ndi_test: std::env::var("PALCO_NDI_TEST").ok().map(PathBuf::from),
            ctx_obj: StageSel::None,
            obj_win_new: false,
            ctx_floor: None,
            show_side: false,
            track_drag: None,
            settings_tab: std::env::var("PALCO_SETTINGS_TAB").ok().and_then(|v| v.parse().ok()).unwrap_or(0),
            proj_hits: HashMap::new(),
            pv: crate::preview::PreviewState::default(),
            bg: HashMap::new(),
            show_tracks: false,
            out_tick: 0,
            out_fix: HashMap::new(),
            out_report: HashMap::new(),
            fps_avg: 0.0,
            frame_next: None,
            ctrl_v_was: false,
            show: None,
            control: Default::default(),
            remote: if remote_on { crate::remote::start() } else { None },
            show_mcp: std::env::var("PALCO_MCP_WIN").is_ok(),
            chat: crate::chat::Chat {
                open: std::env::var("PALCO_CHAT").is_ok(),
                // test hook: text already typed in the chat box
                input: std::env::var("PALCO_CHAT_INPUT").unwrap_or_default(),
                ..Default::default()
            },
            chat_test: std::env::var("PALCO_CHAT").ok().filter(|v| v.len() > 1),
            // the timeline starts anchored at the bottom, across the whole width
            floating: std::env::var("PALCO_FLOATING").is_ok(),
            panels: Default::default(),
            tl_win_rect: None,
            tl_size: None,
            layouts: crate::panels::load_layouts(),
            layout_name: String::new(),
            layout_to_apply: None,
            audio: None,
            stress: None,
            frames_drawn: 0,
            prof: [0.0; 2],
            last_frame_at: None,
            avg_period: 0.0,
            last_refresh: None,
            refresh_period: 0.0,
            intervals: vec![],
            fps_shown: 0.0,
            show_fps: crate::sysstats::load_view().0,
            show_usage: crate::sysstats::load_view().1,
            fps_last: 0.0,
            preview_q: std::env::var("PALCO_PREVIEW_Q").ok().and_then(|v| v.parse().ok()).unwrap_or(2),
            use_gpu: std::env::var("PALCO_CPU").is_err(),
            gpu: None,
            gpu_tried: false,
            gpu_error: None,
            tex_ids: HashMap::new(),
        };
        if let Ok(dev) = std::env::var("PALCO_OUTPUT_TEST") {
            // self-test: turn on the output on this display, report where its window ends up
            app.mapping_mut_pub(&dev);
            app.active_outputs = vec![dev];
        }
        if let Ok(path) = std::env::var("PALCO_AUDIO_TEST") {
            // self-test: an audio layer from the start, played for a few seconds (see update)
            app.import_files(vec![PathBuf::from(path)], Some((0.0, 0)));
            app.beat = 0.0;
            app.playing = true;
        }
        if let Ok(path) = std::env::var("PALCO_STRESS") {
            // load test: N full-screen video layers of one file, outputs on, fps measured
            let n: usize = std::env::var("PALCO_STRESS_LAYERS").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
            if let Some(base) = app.project.track().layers.iter().find(|l| l.name == "Video barre").cloned() {
                for l in app.project.track_mut().layers.iter_mut() {
                    l.enabled = false;
                }
                for i in 0..n {
                    let mut l = base.clone();
                    l.id = app.project.new_id();
                    l.name = format!("Video 4K {}", i + 1);
                    l.enabled = true;
                    l.start = 0.0;
                    l.length = 100_000.0;
                    l.keys.clear();
                    l.screens.clear();
                    // several files separated by ';' are shared out among the layers
                    let files: Vec<&str> = path.split(';').filter(|s| !s.is_empty()).collect();
                    let file = files.get(i % files.len().max(1)).copied().unwrap_or("").to_string();
                    l.params.insert("video".into(), crate::fields::FieldValue::S(file));
                    l.params.insert("blendMode".into(), crate::fields::FieldValue::I(if i == 0 { 0 } else { 2 }));
                    l.params.insert("brightness".into(), crate::fields::FieldValue::F(if i == 0 { 1.0 } else { 0.25 }));
                    app.project.track_mut().layers.insert(0, l);
                }
            }
            if let Some(s) = app.project.stage.screens.first_mut() {
                s.resolution = [3840, 2160];
            }
            app.refresh_displays();
            let outs = std::env::var("PALCO_STRESS_OUTS").unwrap_or_default();
            let devs: Vec<String> = app.displays.iter().filter(|d| outs == "all" || (outs == "secondary" && !d.primary)).map(|d| d.device.clone()).collect();
            for d in &devs {
                app.mapping_mut_pub(d);
            }
            app.active_outputs = devs;
            app.playing = true;
            app.stress = Some((std::env::var("PALCO_STRESS_REPORT").unwrap_or_else(|_| "stress.txt".into()), None));
        }
        if app.ndi_test.is_some() {
            for f in app.project.feeds.iter_mut() {
                f.ndi = true;
            }
            app.beat = 37.0;
            app.playing = true;
        }
        app.project.migrate_outputs();
        app.stable = app.project.clone();
        app.refresh_displays();
        if app.screenshot.is_some() {
            // Show a busy moment of the demo show for the picture.
            app.beat = 37.0;
            if std::env::var("PALCO_TRACKS").is_ok() {
                // test: the second track playing in the background, track list open
                app.show_tracks = true;
                app.bg.insert(1, crate::tracks::Player { beat: 20.0, playing: true, jumped: true });
                app.editors.clear();
                if std::env::var("PALCO_TRACK_TEST").is_ok() {
                    // test: the second track moved to the top of the list, see-through
                    app.project.tracks[1].opacity = 0.4;
                    app.move_track(1, 0);
                }
            }
            if std::env::var("PALCO_SIDE").is_ok() {
                app.show_side = true;
                app.project.stage.people = 150;
                app.editors.clear();
            }
            if let Ok(v) = std::env::var("PALCO_OUTPUTS") {
                app.view_mode = ViewMode::Outputs;
                app.map.tab = crate::outputs::OutTab::Displays;
                if v == "map" {
                    app.map.tab = crate::outputs::OutTab::Mapping;
                    if let Some(dx) = std::env::var("PALCO_PROJ_SHIFT").ok().and_then(|f| f.parse::<f32>().ok()) {
                        if let Some(p) = app.project.stage.projectors.iter_mut().find(|p| p.id == 3) {
                            p.offset[0] += dx;
                            p.rotation[1] += dx * 2.0;
                        }
                    }
                    app.map.feed = std::env::var("PALCO_FEED").ok().and_then(|f| f.parse().ok()).unwrap_or(2);
                    app.map.region = Some(if app.map.feed == 2 { 3 } else { 0 });
                    if std::env::var("PALCO_DEFORM").is_ok() {
                        // test: keystone + warp on the first region of the virtual output
                        let fid = app.map.feed;
                        if let Some(f) = app.project.feeds.iter_mut().find(|f| f.id == fid) {
                            if let Some(r) = f.regions.get_mut(0) {
                                r.deform.keystone = true;
                                r.deform.corners = [[60.0, 40.0], [-30.0, 0.0], [0.0, -50.0], [40.0, 0.0]];
                                r.deform.warp = true;
                                r.deform.set_grid(4, 4);
                                r.deform.grid[5] = [40.0, 30.0];
                                r.deform.grid[10] = [-30.0, -20.0];
                            }
                        }
                        app.map.region = Some(0);
                        app.map.edit = crate::outputs::EditMode::Warp;
                    }
                    app.editors.clear();
                }
                if v == "preview" {
                    app.map.tab = crate::outputs::OutTab::Mapping;
                    app.editors.clear();
                }
            }
            if let Ok(v) = std::env::var("PALCO_TEST_VIDEO") {
                let leds: Vec<u32> = app.project.stage.screens.iter().filter(|s| !s.is_projection() && s.size[1] > 2.0).map(|s| s.id).collect();
                if std::env::var("PALCO_SPREAD").is_ok() {
                    for l in app.project.track_mut().layers.iter_mut() {
                        l.enabled = l.name == "Video barre";
                    }
                }
                if let Some(l) = app.project.track_mut().layers.iter_mut().find(|l| l.name == "Video barre") {
                    l.params.insert("video".into(), crate::fields::FieldValue::S(v));
                    l.params.insert("blendMode".into(), crate::fields::FieldValue::I(0));
                    l.keys.clear();
                    if std::env::var("PALCO_SPREAD").is_ok() {
                        // test: one picture spread across the big LED screens
                        l.params.insert("spread".into(), crate::fields::FieldValue::I(1));
                        l.screens = leds;
                    }
                }
            }
            if let Ok(list) = std::env::var("PALCO_IMPORT") {
                // test: files dropped at "beat,row" (PALCO_IMPORT_AT), or pasted from the clipboard
                let place = std::env::var("PALCO_IMPORT_AT").ok().and_then(|v| {
                    let (b, r) = v.split_once(',')?;
                    Some((b.trim().parse().ok()?, r.trim().parse().ok()?))
                });
                let files: Vec<PathBuf> = if list == "clipboard" { crate::media::clipboard_files() } else { list.split(';').filter(|s| !s.is_empty()).map(PathBuf::from).collect() };
                app.import_files(files, place);
                app.editors.clear();
                app.tl.scroll = 0.0;
                if let Ok(r) = std::env::var("PALCO_IMPORT_REPORT") {
                    let t = app.project.track();
                    let rows: Vec<String> = t.layers.iter().map(|l| format!("{} [{}] start {:.2} len {:.2} file {}", l.name, l.kind.label(), l.start, l.length, l.value(if l.kind == ModuleKind::Audio { "audio" } else { "video" }, 0.0).s())).collect();
                    let _ = std::fs::write(r, format!("{}\n{}\n", app.status, rows.join("\n")));
                }
            }
            match std::env::var("PALCO_VIEW").unwrap_or_default().as_str() {
                "outputs" => app.view_mode = ViewMode::Outputs,
                _ => {}
            }
            app.playing = true;
            if let Some(l) = app.project.track().layers.iter().find(|l| l.name == "Video barre") {
                app.selected = vec![l.id];
                if std::env::var("PALCO_VIEW").is_err() {
                    app.editors = vec![l.id];
                }
            }
        }
        app
    }

    // ---------------- transport ----------------

    pub fn jump(&mut self, beat: f64) {
        let len = self.project.track().length_beats;
        self.beat = beat.clamp(0.0, len);
        self.jumped = true;
    }

    pub fn cmd_play(&mut self) {
        if self.beat >= self.project.track().length_beats - 1e-6 {
            self.jump(0.0);
        }
        self.play_mode = PlayMode::Play;
        self.playing = true;
    }
    pub fn cmd_play_section(&mut self) {
        self.loop_range = self.project.track().section_at(self.beat);
        self.play_mode = PlayMode::Section;
        self.playing = true;
    }
    pub fn cmd_loop_section(&mut self) {
        self.loop_range = self.project.track().section_at(self.beat);
        self.play_mode = PlayMode::Loop;
        self.playing = true;
    }
    pub fn cmd_stop(&mut self) {
        self.playing = false;
    }
    pub fn cmd_prev_section(&mut self) {
        let b = self.project.track().prev_section_start(self.beat);
        self.jump(b);
    }
    pub fn cmd_next_section(&mut self) {
        let b = self.project.track().next_section_start(self.beat);
        self.jump(b);
    }

    fn advance(&mut self, dt: f64) {
        if !self.playing {
            return;
        }
        let t = self.project.track();
        let d = dt * t.bpm / 60.0;
        if self.play_mode == PlayMode::Play {
            // sections decide: continue, hold at their end, or loop
            let (nb, playing, jumped) = t.advance_play(self.beat, d);
            self.beat = nb;
            self.playing = playing;
            self.jumped |= jumped;
            return;
        }
        self.beat += d;
        match self.play_mode {
            PlayMode::Play => {}
            PlayMode::Section => {
                if self.beat >= self.loop_range.1 {
                    self.beat = self.loop_range.1;
                    self.playing = false;
                }
            }
            PlayMode::Loop => {
                let (a, b) = self.loop_range;
                if self.beat >= b && b > a {
                    self.beat = a + (self.beat - b).rem_euclid(b - a);
                    self.jumped = true;
                }
            }
        }
    }

    // ---------------- undo ----------------

    fn commit_if_idle(&mut self, ctx: &egui::Context) {
        let idle = !ctx.input(|i| i.pointer.any_down()) && !ctx.wants_keyboard_input();
        if idle && self.project != self.stable {
            self.history.push(std::mem::replace(&mut self.stable, self.project.clone()));
            if self.history.len() > 200 {
                self.history.remove(0);
            }
            self.future.clear();
        }
    }

    pub fn undo(&mut self) {
        if self.project != self.stable {
            self.history.push(std::mem::replace(&mut self.stable, self.project.clone()));
        }
        if let Some(prev) = self.history.pop() {
            self.future.push(std::mem::replace(&mut self.project, prev));
            self.stable = self.project.clone();
            self.status = "Annullato".into();
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            self.history.push(std::mem::replace(&mut self.project, next));
            self.stable = self.project.clone();
            self.status = "Ripetuto".into();
        }
    }

    // ---------------- files ----------------

    pub(crate) fn save(&mut self, as_new: bool) {
        let path = if as_new || self.path.is_none() {
            rfd::FileDialog::new()
                .add_filter("Spettacolo VideoPizza", &["videopizza"])
                .set_file_name(format!("{}.videopizza", self.project.name))
                .save_file()
        } else {
            self.path.clone()
        };
        if let Some(p) = path {
            match serde_json::to_string_pretty(&self.project) {
                Ok(s) => match std::fs::write(&p, s) {
                    Ok(_) => {
                        self.status = format!("Salvato: {}", p.display());
                        self.path = Some(p);
                    }
                    Err(e) => self.status = format!("Errore nel salvataggio: {e}"),
                },
                Err(e) => self.status = format!("Errore: {e}"),
            }
        }
    }

    fn open(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("Spettacolo VideoPizza", &["videopizza", "palco", "json"]).pick_file() {
            match load(&p) {
                Ok(pr) => {
                    self.set_project(pr);
                    self.status = format!("Aperto: {}", p.display());
                    self.path = Some(p);
                }
                Err(e) => self.status = e,
            }
        }
    }

    pub(crate) fn set_project(&mut self, p: Project) {
        self.project = p;
        self.project.migrate_outputs();
        self.map.region = None;
        self.stable = self.project.clone();
        self.history.clear();
        self.future.clear();
        self.selected.clear();
        self.editors.clear();
        self.engine.vstate.clear();
        self.textures.clear();
        self.jump(0.0);
        self.playing = false;
    }

    // ---------------- keyboard ----------------

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // Ctrl+V with files copied in Explorer (read from the keys: Windows sends no paste then)
        let ctrl_v = crate::media::ctrl_v_pressed(&mut self.ctrl_v_was);
        if ctx.wants_keyboard_input() {
            return;
        }
        if ctrl_v && ctx.input(|i| i.focused) {
            self.paste_files_or_layers(ctx);
        }
        // Ctrl+C arrives as a copy event rather than a key
        if !self.selected.is_empty() && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
            self.copy_selected();
        }
        use egui::Key;
        let (m, keys): (egui::Modifiers, Vec<Key>) = ctx.input(|i| {
            let ks = [
                Key::Space, Key::Home, Key::Delete, Key::Z, Key::Y, Key::C, Key::V, Key::D, Key::S, Key::O, Key::N,
                Key::ArrowLeft, Key::ArrowRight, Key::PageUp, Key::PageDown, Key::Slash, Key::Plus, Key::Minus,
                Key::Equals, Key::F1, Key::F11,
            ];
            (i.modifiers, ks.into_iter().filter(|k| i.key_pressed(*k)).collect())
        });
        for k in keys {
            match k {
                Key::Space if !m.ctrl => {
                    if self.playing {
                        self.cmd_stop()
                    } else {
                        self.cmd_play()
                    }
                }
                Key::Home => self.jump(0.0),
                Key::Delete => self.delete_selected(),
                Key::Z if m.ctrl => self.undo(),
                Key::Y if m.ctrl => self.redo(),
                Key::C if m.ctrl => self.copy_selected(),
                // on Windows Ctrl+V is read in update() (it may carry files instead of text)
                Key::V if m.ctrl && !cfg!(windows) => self.paste(),
                Key::D if m.ctrl => self.duplicate_selected(),
                Key::S if m.ctrl => self.save(m.shift),
                Key::O if m.ctrl => self.open(),
                Key::ArrowLeft if m.ctrl && m.alt => self.move_selected_by(-BEATS_PER_BAR),
                Key::ArrowRight if m.ctrl && m.alt => self.move_selected_by(BEATS_PER_BAR),
                Key::PageUp => self.cmd_prev_section(),
                Key::PageDown => self.cmd_next_section(),
                Key::Slash => self.show_cues = !self.show_cues,
                Key::Plus | Key::Equals => self.tl.zoom(1.25),
                Key::Minus => self.tl.zoom(0.8),
                Key::F1 => self.show_help = !self.show_help,
                // in show mode the window stays full screen
                Key::F11 if self.show.is_none() => {
                    let fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fs));
                }
                _ => {}
            }
        }
    }

    // ---------------- layer commands ----------------

    pub fn add_layer(&mut self, kind: ModuleKind) {
        let id = self.project.new_id();
        let q = self.project.track().quant as f64;
        let start = if q > 0.0 { (self.beat / q).floor() * q } else { self.beat };
        let name = self.project.track().unique_name(kind.label());
        let layer = Layer::new(id, kind, &name, start, NEW_LAYER_BEATS);
        self.project.track_mut().layers.insert(0, layer);
        self.selected = vec![id];
        self.editors = vec![id];
        self.status = format!("Aggiunto layer «{name}»");
    }

    /// A new layer of `kind` starting at `beat`, on timeline row `row` (0 = top).
    pub fn add_layer_at(&mut self, kind: ModuleKind, beat: f64, row: usize) {
        let id = self.project.new_id();
        let name = self.project.track().unique_name(kind.label());
        let layer = Layer::new(id, kind, &name, beat.max(0.0), NEW_LAYER_BEATS);
        let at = row.min(self.project.track().layers.len());
        self.project.track_mut().layers.insert(at, layer);
        self.selected = vec![id];
        self.editors = vec![id];
        self.status = format!("Aggiunto layer «{name}»");
    }

    /// A layer showing `device`: an Ingresso NDI layer for an NDI source, otherwise an
    /// Ingresso live layer (capture card, the webcam).
    pub fn add_live_layer(&mut self, device: &str, beat: f64, row: usize) {
        let kind = if device.starts_with(crate::live::NDI_PREFIX) { ModuleKind::NdiInput } else { ModuleKind::LiveInput };
        self.add_layer_at(kind, beat, row);
        let name = if crate::live::is_webcam(device) { "Webcam".to_string() } else { device.trim_start_matches(crate::live::NDI_PREFIX).to_string() };
        let uname = self.project.track().unique_name(&name);
        if let Some(id) = self.selected.first().copied() {
            if let Some(l) = self.project.track_mut().find_mut(id) {
                l.params.insert("device".into(), crate::fields::FieldValue::S(device.to_string()));
                l.name = uname;
            }
        }
        self.status = format!("{}: {}", kind.label(), device.trim_start_matches(crate::live::NDI_PREFIX));
    }

    /// Files dropped on the window: into the timeline where they were let go (over a layer of
    /// the same kind: its file is replaced), otherwise at the playhead.
    fn dropped_files(&mut self, ctx: &egui::Context) {
        let files: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if files.is_empty() {
            return;
        }
        let place = if self.view_mode == ViewMode::Stage { os_cursor_pos(ctx).and_then(|p| self.tl.place_at(p)) } else { None };
        self.import_files(files, place);
    }

    /// Ctrl+V: files copied in Explorer go into the timeline (where the mouse is over it, else at
    /// the playhead); otherwise the copied layers are pasted.
    fn paste_files_or_layers(&mut self, ctx: &egui::Context) {
        let files = crate::media::clipboard_files();
        if files.is_empty() {
            self.paste();
            return;
        }
        let place = if self.view_mode == ViewMode::Stage { ctx.input(|i| i.pointer.hover_pos()).and_then(|p| self.tl.place_at(p)) } else { None };
        self.import_files(files, place);
    }

    /// Make layers from media files, recognising each one: video and pictures become Video
    /// layers, sounds Audio layers, as long as the file (pictures: 16 beats). `place` is the
    /// beat and layer row they go to; one file let go over a layer of its kind replaces that
    /// layer's file instead.
    pub fn import_files(&mut self, files: Vec<std::path::PathBuf>, place: Option<(f64, usize)>) {
        use crate::media::{kind_of, MediaKind};
        let q = self.project.track().quant as f64;
        let spb = self.project.track().sec_per_beat();
        let (beat, row) = match place {
            Some((b, r)) => (if q > 0.0 { (b / q).round() * q } else { b }, r),
            None => (if q > 0.0 { (self.beat / q).floor() * q } else { self.beat }, 0),
        };
        if files.len() == 1 {
            if let Some((b, r)) = place {
                let s = files[0].to_string_lossy().to_string();
                let k = kind_of(&s);
                let hit = self.project.track().layers.get(r).filter(|l| b >= l.start && b <= l.end() && crate::timeline::compatible(l.kind, k)).map(|l| (l.id, l.start, l.kind, l.name.clone()));
                if let Some((id, start, lk, name)) = hit {
                    let key = if lk == ModuleKind::Audio { "audio" } else { "video" };
                    if let Some(l) = self.project.track_mut().find_mut(id) {
                        l.set_value(key, crate::fields::FieldValue::S(s), b - start);
                    }
                    self.selected = vec![id];
                    self.status = format!("File sostituito nel layer «{name}»");
                    return;
                }
            }
        }
        let mut at = row.min(self.project.track().layers.len());
        let (mut added, mut skipped) = (vec![], vec![]);
        let mut counts: Vec<(MediaKind, usize)> = vec![];
        for p in files {
            let s = p.to_string_lossy().to_string();
            let stem = p.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "Media".into());
            let Some(kind) = kind_of(&s) else {
                skipped.push(p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default());
                continue;
            };
            let (lk, key) = if kind == MediaKind::Audio { (ModuleKind::Audio, "audio") } else { (ModuleKind::Video, "video") };
            let len = match kind {
                MediaKind::Image => NEW_LAYER_BEATS,
                _ => crate::media::duration(&s).map(|d| d / spb).unwrap_or(NEW_LAYER_BEATS),
            }
            .max(0.25);
            let id = self.project.new_id();
            let name = self.project.track().unique_name(&stem);
            let mut layer = Layer::new(id, lk, &name, beat, len);
            layer.params.insert(key.into(), crate::fields::FieldValue::S(s));
            self.project.track_mut().layers.insert(at, layer);
            at += 1;
            added.push(id);
            match counts.iter_mut().find(|c| c.0 == kind) {
                Some(c) => c.1 += 1,
                None => counts.push((kind, 1)),
            }
        }
        if !added.is_empty() {
            self.selected = added.clone();
            self.editors = vec![added[0]];
        }
        let what: Vec<String> = counts.iter().map(|(k, n)| format!("{n} {}", k.label())).collect();
        self.status = match (added.len(), skipped.len()) {
            (0, 0) => String::new(),
            (0, _) => format!("Formato non supportato: {}", skipped.join(", ")),
            (_, 0) => format!("Aggiunti {} layer: {}", added.len(), what.join(", ")),
            _ => format!("Aggiunti {} layer: {} · non supportati: {}", added.len(), what.join(", "), skipped.join(", ")),
        };
    }

    pub fn delete_selected(&mut self) {
        let sel = self.selected.clone();
        let t = self.project.track_mut();
        let before = t.layers.len();
        t.layers.retain(|l| !(sel.contains(&l.id) && !l.locked));
        let n = before - t.layers.len();
        self.editors.retain(|id| !sel.contains(id));
        self.selected.clear();
        if n > 0 {
            self.status = format!("Eliminati {n} layer");
        }
    }

    pub fn copy_selected(&mut self) {
        let t = self.project.track();
        self.clipboard = t.layers.iter().filter(|l| self.selected.contains(&l.id)).cloned().collect();
        self.status = format!("Copiati {} layer", self.clipboard.len());
    }

    pub fn paste(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        let min_start = self.clipboard.iter().map(|l| l.start).fold(f64::MAX, f64::min);
        let beat = self.beat;
        let mut new_sel = vec![];
        for l in self.clipboard.clone().into_iter().rev() {
            let id = self.project.new_id();
            let mut nl = l.clone();
            nl.id = id;
            nl.start = beat + (l.start - min_start);
            nl.name = self.project.track().unique_name(&l.name);
            self.project.track_mut().layers.insert(0, nl);
            new_sel.push(id);
        }
        self.selected = new_sel;
        self.status = "Incollato".into();
    }

    pub fn duplicate_selected(&mut self) {
        let sel = self.selected.clone();
        let mut new_sel = vec![];
        for id in sel {
            let Some(idx) = self.project.track().index_of(id) else { continue };
            let nid = self.project.new_id();
            let mut nl = self.project.track().layers[idx].clone();
            nl.id = nid;
            nl.name = self.project.track().unique_name(&nl.name);
            nl.locked = false;
            self.project.track_mut().layers.insert(idx, nl);
            new_sel.push(nid);
        }
        if !new_sel.is_empty() {
            self.selected = new_sel;
            self.status = "Duplicato".into();
        }
    }

    pub fn split_selected(&mut self) {
        let beat = self.beat;
        let sel = self.selected.clone();
        for id in sel {
            let Some(idx) = self.project.track().index_of(id) else { continue };
            let l = self.project.track().layers[idx].clone();
            if l.locked || l.anchored || beat <= l.start + 1e-6 || beat >= l.end() - 1e-6 {
                continue;
            }
            let nid = self.project.new_id();
            let off = beat - l.start;
            let mut second = l.clone();
            second.id = nid;
            second.start = beat;
            second.length = l.end() - beat;
            second.name = self.project.track().unique_name(&l.name);
            for seq in second.keys.values_mut() {
                for k in seq.keys.iter_mut() {
                    k.t -= off;
                }
            }
            let t = self.project.track_mut();
            t.layers[idx].length = off;
            t.layers.insert(idx, second);
        }
        self.status = "Diviso al cursore".into();
    }

    pub fn move_selected_by(&mut self, beats: f64) {
        let sel = self.selected.clone();
        for l in self.project.track_mut().layers.iter_mut() {
            if sel.contains(&l.id) && !l.locked && !l.anchored {
                l.start = (l.start + beats).max(0.0);
            }
        }
    }

    pub fn move_in_stack(&mut self, id: u64, to: MoveTo) {
        let t = self.project.track_mut();
        let Some(i) = t.index_of(id) else { return };
        if t.layers[i].locked {
            return;
        }
        let l = t.layers.remove(i);
        let n = t.layers.len();
        let j = match to {
            MoveTo::Up => i.saturating_sub(1),
            MoveTo::Down => (i + 1).min(n),
            MoveTo::Top => 0,
            MoveTo::Bottom => n,
        };
        t.layers.insert(j, l);
    }

    // ---------------- rendering ----------------

    fn render_canvases(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame, dt: f64) {
        let fc = FrameCtx {
            beat: self.beat,
            playing: self.playing,
            dt,
            wall: self.wall,
            jumped: self.jumped,
            master: self.project.master_brightness,
        };
        // every track that is playing or paused in the track list, and the one being edited, in
        // the list's order: the bottom of the list first, the top of the list on top
        let cur = self.project.current.min(self.project.tracks.len() - 1);
        let mut active: Vec<(Track, FrameCtx)> = vec![];
        let mut keys: Vec<usize> = self.bg.keys().copied().filter(|k| *k != cur && *k < self.project.tracks.len()).collect();
        keys.push(cur);
        keys.sort_by(|a, b| b.cmp(a));
        for k in keys {
            if k == cur {
                active.push((self.project.tracks[cur].clone(), fc.clone()));
                continue;
            }
            let p = self.bg[&k];
            let mut f = fc.clone();
            f.beat = p.beat;
            f.playing = p.playing;
            f.jumped = p.jumped;
            active.push((self.project.tracks[k].clone(), f));
        }
        for (t, f) in &active {
            self.engine.update(t, f);
        }
        for p in self.bg.values_mut() {
            p.jumped = false;
        }
        let refs: Vec<(&Track, &FrameCtx)> = active.iter().map(|(t, f)| (t, f)).collect();
        let screens = self.project.stage.screens.clone();
        self.engine.stage_screens = screens.clone();
        let projectors = self.project.stage.projectors.clone();
        let mut ids: Vec<u32> = screens.iter().map(|s| s.id).collect();
        ids.extend(projectors.iter().map(|p| p.source_key()));
        self.textures.retain(|k, _| ids.contains(k));
        self.tex_ids.retain(|k, _| ids.contains(k));

        // ---- on the graphics card (the processor path below is the fallback)
        if self.use_gpu && self.gpu.is_none() && !self.gpu_tried {
            self.gpu_tried = true;
            match frame.gl().cloned() {
                Some(gl) => match crate::gpu::Gpu::new(gl) {
                    Ok(g) => {
                        self.gpu = Some(g);
                        self.status = "Disegno sulla scheda video".into();
                    }
                    Err(e) => {
                        self.status = format!("Scheda video non utilizzabile, uso il processore: {e}");
                        self.gpu_error = Some(e);
                    }
                },
                None => self.gpu_error = Some("OpenGL non disponibile".into()),
            }
        }
        if let (true, Some(mut gpu)) = (self.use_gpu, self.gpu.take()) {
            // sources an NDI output needs on the processor
            let ndi_srcs: Vec<u32> = self.project.feeds.iter().filter(|f| f.ndi).flat_map(|f| f.regions.iter().map(|r| r.source)).collect();
            let any_proj = !projectors.is_empty();
            for s in &screens {
                let mut size = self.render_size_for(s.id);
                if s.is_projection() && any_proj {
                    size = size.max(480.0);
                }
                let (w, h) = canvas_size(s, size);
                gpu.render_screen(frame, &mut self.engine, &refs, s, w, h, fc.master);
                if let Some(id) = gpu.texture_id(s.id) {
                    self.tex_ids.insert(s.id, id);
                }
                if ndi_srcs.contains(&s.id) {
                    if let Some(b) = gpu.read_back(s.id) {
                        self.screen_bufs.insert(s.id, b);
                    }
                } else {
                    self.screen_bufs.remove(&s.id);
                }
            }
            let surfaces: Vec<&Screen> = screens.iter().filter(|s| s.is_projection()).collect();
            for p in &projectors {
                let key = p.source_key();
                let used_by_output = self.project.feeds.iter().any(|f| {
                    f.regions.iter().any(|r| r.source == key)
                        && (f.ndi || self.project.outputs.iter().any(|o| o.feed == f.id && self.active_outputs.contains(&o.device)))
                });
                let needed = self.view_mode == ViewMode::Outputs || self.ctx_obj == StageSel::Projector(p.id) || used_by_output;
                if !needed && self.tex_ids.contains_key(&key) {
                    continue;
                }
                let (w, h) = canvas_dims(p.resolution, self.render_size_for(key));
                gpu.render_projector(frame, p, &surfaces, w, h);
                self.proj_hits.insert(key, crate::render::projector_hits(p, &surfaces));
                if let Some(id) = gpu.texture_id(key) {
                    self.tex_ids.insert(key, id);
                }
                if ndi_srcs.contains(&key) {
                    if let Some(b) = gpu.read_back(key) {
                        self.screen_bufs.insert(key, b);
                    }
                }
            }
            gpu.retain(&ids);
            self.gpu = Some(gpu);
            self.screen_bufs.retain(|k, _| ids.contains(k));
            self.jumped = false;
            return;
        }
        let any_ndi = self.project.feeds.iter().any(|f| f.ndi);
        let any_proj = !projectors.is_empty();
        for s in &screens {
            let mut size = self.render_size_for(s.id);
            if s.is_projection() && any_proj {
                // projectors resample it, so keep some detail
                size = size.max(480.0);
            }
            let (w, h) = canvas_size(s, size);
            let buf = self.engine.render_multi(&refs, s, w, h, fc.master);
            self.upload(ctx, s.id, w, h, &buf);
            if any_ndi || (s.is_projection() && any_proj) {
                self.screen_bufs.insert(s.id, (w, h, buf));
            } else {
                self.screen_bufs.remove(&s.id);
            }
        }
        // each projector's own picture: what it throws onto the projection surfaces
        for p in &projectors {
            let key = p.source_key();
            // a projector's own picture is only seen in Feed, in its menu, or on an output / NDI
            // that uses it: otherwise keep the last one and save the work
            let used_by_output = self.project.feeds.iter().any(|f| {
                f.regions.iter().any(|r| r.source == key)
                    && (f.ndi || self.project.outputs.iter().any(|o| o.feed == f.id && self.active_outputs.contains(&o.device)))
            });
            let needed = self.view_mode == ViewMode::Outputs || self.ctx_obj == StageSel::Projector(p.id) || used_by_output;
            if !needed && self.textures.contains_key(&key) {
                continue;
            }
            let (w, h) = canvas_dims(p.resolution, self.render_size_for(key));
            let buf = {
                let surfaces: Vec<(&Screen, usize, usize, &[Px])> = screens
                    .iter()
                    .filter(|s| s.is_projection())
                    .filter_map(|s| self.screen_bufs.get(&s.id).map(|(bw, bh, b)| (s, *bw, *bh, b.as_slice())))
                    .collect();
                render_projector(p, &surfaces, w, h)
            };
            let (buf, hits) = buf;
            self.proj_hits.insert(key, hits);
            self.upload(ctx, key, w, h, &buf);
            self.screen_bufs.insert(key, (w, h, buf));
        }
        self.screen_bufs.retain(|k, _| ids.contains(k));
        self.jumped = false;
    }

    fn upload(&mut self, ctx: &egui::Context, key: u32, w: usize, h: usize, buf: &[Px]) {
        // straight to the picture the graphics card gets (one copy, not two)
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
        let pixels: Vec<Color32> = buf.iter().map(|p| Color32::from_rgb(c(p[0]), c(p[1]), c(p[2]))).collect();
        let img = egui::ColorImage { size: [w, h], pixels };
        match self.textures.get_mut(&key) {
            Some(t) => t.set(img, SCREEN_TEX),
            None => {
                let t = ctx.load_texture(format!("src{key}"), img, SCREEN_TEX);
                self.textures.insert(key, t);
            }
        }
        if let Some(t) = self.textures.get(&key) {
            self.tex_ids.insert(key, t.id());
        }
    }

    // ---------------- panels ----------------

    fn menu_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("Nuovo spettacolo").clicked() {
                        self.set_project(Project::blank());
                        self.path = None;
                        ui.close_menu();
                    }
                    if ui.button("Spettacolo di prova").clicked() {
                        self.set_project(Project::demo());
                        self.path = None;
                        ui.close_menu();
                    }
                    if ui.button("Apri…   Ctrl+O").clicked() {
                        ui.close_menu();
                        self.open();
                    }
                    if ui.button("Salva   Ctrl+S").clicked() {
                        ui.close_menu();
                        self.save(false);
                    }
                    if ui.button("Salva con nome…").clicked() {
                        ui.close_menu();
                        self.save(true);
                    }
                    ui.separator();
                    if ui.button("Esci").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button("Impostazioni", |ui| {
                    // what used to be the side bar: each item opens the Impostazioni window there
                    for (i, n) in SETTINGS_TABS.iter().enumerate() {
                        if ui.button(*n).clicked() {
                            self.show_side = true;
                            self.settings_tab = i;
                            ui.close_menu();
                        }
                    }
                });
                ui.menu_button("Modifica", |ui| {
                    if ui.add_enabled(!self.history.is_empty() || self.project != self.stable, egui::Button::new("Annulla   Ctrl+Z")).clicked() {
                        self.undo();
                        ui.close_menu();
                    }
                    if ui.add_enabled(!self.future.is_empty(), egui::Button::new("Ripeti   Ctrl+Y")).clicked() {
                        self.redo();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Copia layer   Ctrl+C").clicked() {
                        self.copy_selected();
                        ui.close_menu();
                    }
                    if ui.button("Incolla layer   Ctrl+V").clicked() {
                        self.paste();
                        ui.close_menu();
                    }
                    if ui.button("Duplica layer   Ctrl+D").clicked() {
                        self.duplicate_selected();
                        ui.close_menu();
                    }
                    if ui.button("Dividi al cursore").clicked() {
                        self.split_selected();
                        ui.close_menu();
                    }
                    if ui.button("Elimina layer   Canc").clicked() {
                        self.delete_selected();
                        ui.close_menu();
                    }
                });
                ui.menu_button("Layer", |ui| {
                    for k in ModuleKind::ALL {
                        if ui.button(format!("Nuovo layer {}", k.label())).clicked() {
                            self.add_layer(k);
                            ui.close_menu();
                        }
                    }
                    // the inputs found, ready to put on a layer: cards and cameras, then NDI
                    let devs = crate::live::devices(false);
                    for ndi in [false, true] {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(if ndi { "Ingressi NDI" } else { "Ingressi live" }).small().weak());
                            if ui.small_button("Aggiorna").on_hover_text("Cerca di nuovo gli ingressi").clicked() {
                                crate::live::devices(true);
                            }
                        });
                        let list: Vec<&String> = devs.iter().filter(|d| d.starts_with(crate::live::NDI_PREFIX) == ndi).collect();
                        if list.is_empty() {
                            let msg = if crate::live::searching() { "ricerca…" } else if ndi { "nessuna sorgente NDI in rete" } else { "nessuna scheda o telecamera" };
                            ui.label(egui::RichText::new(msg).small().weak());
                        }
                        for d in list {
                            if ui.button(crate::live::label(d)).clicked() {
                                let beat = self.beat;
                                self.add_live_layer(d, beat, 0);
                                ui.close_menu();
                            }
                        }
                    }
                });
                ui.menu_button("Vista", |ui| {
                    ui.radio_value(&mut self.view_mode, ViewMode::Stage, "Stage");
                    ui.radio_value(&mut self.view_mode, ViewMode::Outputs, "Feed");
                    ui.separator();
                    ui.label(egui::RichText::new("Qualità anteprime").strong());
                    for (i, (n, _)) in PREVIEW_QUALITY.iter().enumerate() {
                        ui.radio_value(&mut self.preview_q, i, *n);
                    }
                    ui.separator();
                    ui.checkbox(&mut self.floating, "Timeline mobile")
                        .on_hover_text("Acceso: la timeline è un pannello da spostare dove vuoi, che si aggancia agli altri. Spento (normale): fissa in basso su tutta la larghezza");
                    ui.checkbox(&mut self.show_side, "Impostazioni");
                    ui.separator();
                    let a = ui.checkbox(&mut self.show_fps, "Mostra fps").on_hover_text("Fotogrammi al secondo dell'uscita, in alto al centro");
                    let b = ui
                        .checkbox(&mut self.show_usage, "Mostra utilizzo GPU, CPU e RAM")
                        .on_hover_text("Quanto sono occupati scheda video, processore e memoria del computer, in percentuale");
                    if a.changed() || b.changed() {
                        crate::sysstats::store_view(self.show_fps, self.show_usage);
                    }
                    ui.separator();
                    ui.checkbox(&mut self.show_cues, "Lista cue   /");
                    if ui.button("Uscite video (scheda video)…").clicked() {
                        self.refresh_displays();
                        self.view_mode = ViewMode::Outputs;
                        self.map.tab = crate::outputs::OutTab::Displays;
                        ui.close_menu();
                    }
                    if ui.button("Ripristina camera").clicked() {
                        self.cam = Cam::default();
                        ui.close_menu();
                    }
                });
                ui.menu_button("Layout", |ui| self.layout_menu(ui));
                ui.menu_button("Aiuto", |ui| {
                    if ui.button("Chat con Claude…").on_hover_text("Scrivi a Claude cosa vuoi fare e lui lo fa in VideoPizza (serve Claude Code installato)").clicked() {
                        self.chat.open = true;
                        ui.close_menu();
                    }
                    if ui.button("Controllo da Claude (MCP)…").clicked() {
                        self.show_mcp = true;
                        ui.close_menu();
                    }
                    if ui.button("Scorciatoie   F1").clicked() {
                        self.show_help = true;
                        ui.close_menu();
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&self.status).color(Color32::from_gray(150)).small());
                });
            });
        });
    }

    /// The Impostazioni window (menu Impostazioni, or right-click on the empty stage): show,
    /// frame rate, timecode, MIDI and stage settings on tabs. A movable panel like the others.
    fn stage_panel(&mut self, ctx: &egui::Context) {
        if !self.show_side {
            return;
        }
        let id = egui::Id::new("side_window");
        let free = ctx.available_rect();
        let mut open = true;
        let w = egui::Window::new(egui::RichText::new("Impostazioni").strong().size(13.0))
            .id(id)
            .open(&mut open)
            .resizable(true)
            .default_rect(Rect::from_min_size(free.min + Vec2::new(8.0, 8.0), Vec2::new(380.0, (free.height() - 400.0).clamp(280.0, 620.0))))
            .min_width(320.0);
        let w = self.panels.place(id, w);
        if let Some(r) = w.show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, n) in SETTINGS_TABS.iter().enumerate() {
                    ui.selectable_value(&mut self.settings_tab, i, *n);
                }
            });
            ui.separator();
            self.side_body(ui);
        }) {
            self.panels.track(ctx, id, r.response.rect);
            self.panels.lock_button(ctx, id, r.response.rect, true);
        }
        if !open {
            self.show_side = false;
        }
    }

    /// One tab of the Impostazioni window.
    fn side_body(&mut self, ui: &mut egui::Ui) {
        let tab = self.settings_tab;
        {
            let mut sa = egui::ScrollArea::vertical();
            if let Some(off) = std::env::var("PALCO_SIDE_SCROLL").ok().and_then(|v| v.parse::<f32>().ok()) {
                // pictures for the guide: the lower part of the side bar
                sa = sa.vertical_scroll_offset(off);
            }
            sa.show(ui, |ui| {
                if tab == 0 {
                ui.heading("Spettacolo");
                ui.horizontal(|ui| {
                    ui.label("Nome");
                    ui.text_edit_singleline(&mut self.project.name);
                });
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Tracce").strong());
                let mut switch = None;
                for (i, t) in self.project.tracks.iter().enumerate() {
                    if ui.selectable_label(i == self.project.current, format!("🎞 {}", t.name)).clicked() {
                        switch = Some(i);
                    }
                }
                if let Some(i) = switch {
                    self.select_track(i);
                }
                ui.horizontal(|ui| {
                    if ui.button("+ Traccia").clicked() {
                        let n = self.project.tracks.len() + 1;
                        let mut t = Track::new(&format!("Traccia {n}"));
                        t.cues.push(Cue { beat: 0.0, note: "Inizio".into(), section: true, at_end: 0 });
                        self.project.tracks.push(t);
                        let last = self.project.tracks.len() - 1;
                        self.select_track(last);
                    }
                    if self.project.tracks.len() > 1 && ui.button("Elimina traccia").clicked() {
                        let c = self.project.current;
                        self.project.tracks.remove(c);
                        self.project.current = c.saturating_sub(1);
                        // track positions shifted: background players start over
                        self.bg.clear();
                        self.selected.clear();
                        self.editors.clear();
                        self.jump(0.0);
                        self.playing = false;
                    }
                    if ui.button("Lista tracce").clicked() {
                        self.show_tracks = true;
                    }
                });
                {
                    let fps = self.project.fps;
                    let t = self.project.track_mut();
                    egui::Grid::new("trackprops").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                        ui.label("Nome traccia");
                        ui.text_edit_singleline(&mut t.name);
                        ui.end_row();
                        ui.label("BPM");
                        ui.add(crate::fields::dv(&mut t.bpm).range(10.0..=400.0).speed(0.1));
                        ui.end_row();
                        ui.label("Lunghezza (battiti)");
                        ui.add(crate::fields::dv(&mut t.length_beats).range(4.0..=100000.0).speed(1.0));
                        ui.end_row();
                        ui.label("Lunghezza (secondi)");
                        let mut secs = t.length_beats * t.sec_per_beat();
                        let r = ui.add(crate::fields::dv(&mut secs).range(1.0..=86400.0).speed(0.5).max_decimals(2).suffix(" s"));
                        if r.changed() {
                            t.length_beats = (secs / t.sec_per_beat()).max(1.0);
                        }
                        ui.end_row();
                        ui.label("");
                        ui.label(egui::RichText::new(timecode(t.length_beats * t.sec_per_beat(), fps)).monospace().small().weak());
                        ui.end_row();
                        ui.label("Quantizza");
                        egui::ComboBox::from_id_salt("quant")
                            .selected_text(match t.quant {
                                0 => "Nessuna",
                                1 => "1 battito",
                                _ => "1 battuta (4)",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut t.quant, 0, "Nessuna");
                                ui.selectable_value(&mut t.quant, 1, "1 battito");
                                ui.selectable_value(&mut t.quant, 4, "1 battuta (4)");
                            });
                        ui.end_row();
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Luminosità generale");
                    ui.add(crate::fields::slider(&mut self.project.master_brightness, 0.0..=1.0).show_value(true));
                });
                }
                if tab == 1 {
                    self.fps_settings(ui);
                }
                if tab == 2 {
                    self.timecode_settings(ui);
                }
                if tab == 3 {
                    self.midi_settings(ui);
                }
                if tab != 4 {
                    return;
                }
                ui.heading("Palco");
                ui.label(egui::RichText::new("Pubblico in scena").strong());
                ui.horizontal(|ui| {
                    let st = &mut self.project.stage;
                    ui.add(crate::fields::slider(&mut st.people, 0..=500).suffix(" persone"));
                });
                ui.horizontal(|ui| {
                    for n in [0u32, 25, 60, 150, 300, 500] {
                        let label = if n == 0 { "Nessuno".to_string() } else { n.to_string() };
                        if ui.selectable_label(self.project.stage.people == n, label).clicked() {
                            self.project.stage.people = n;
                        }
                    }
                });
                ui.add_space(4.0);
                self.stage_objects(ui);
            });
        }
    }

    fn stage_objects(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Schermi LED").strong());
        let mut sel = self.stage_sel;
        for s in self.project.stage.screens.iter().filter(|s| !s.is_projection()) {
            let txt = format!("{}   {}×{}", s.name, s.resolution[0], s.resolution[1]);
            if ui.selectable_label(sel == StageSel::Screen(s.id), txt).clicked() {
                sel = if sel == StageSel::Screen(s.id) { StageSel::None } else { StageSel::Screen(s.id) };
            }
        }
        let add_led = ui.button("+ Schermo LED").clicked();
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Superfici di proiezione").strong());
        for s in self.project.stage.screens.iter().filter(|s| s.is_projection()) {
            let txt = format!("{}   {}×{}", s.name, s.resolution[0], s.resolution[1]);
            if ui.selectable_label(sel == StageSel::Screen(s.id), txt).clicked() {
                sel = if sel == StageSel::Screen(s.id) { StageSel::None } else { StageSel::Screen(s.id) };
            }
        }
        if ui.button("+ Superficie di proiezione").on_hover_text("Un telo o una superficie che mostra il contenuto solo dove la illumina un proiettore").clicked() {
            let id = self.project.new_screen_id();
            self.project.stage.screens.push(Screen {
                id,
                name: format!("Superficie {id}"),
                offset: [0.0, 4.0, -4.0],
                rotation: [0.0, 0.0, 0.0],
                size: [8.0, 4.5],
                resolution: [1920, 1080],
                alpha: 1.0,
                content: 0,
                master_fade: 1.0,
                kind: ScreenKind::Projection,
            });
            sel = StageSel::Screen(id);
        }
        if add_led {
            let id = self.project.new_screen_id();
            self.project.stage.screens.push(Screen {
                id,
                name: format!("Schermo {id}"),
                offset: [0.0, 2.0, 3.0],
                rotation: [0.0, 0.0, 0.0],
                size: [4.0, 2.25],
                resolution: [1280, 720],
                alpha: 1.0,
                content: 0,
                master_fade: 1.0,
                kind: ScreenKind::Led,
            });
            sel = StageSel::Screen(id);
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Proiettori").strong());
        for p in &self.project.stage.projectors {
            if ui.selectable_label(sel == StageSel::Projector(p.id), p.name.clone()).clicked() {
                sel = if sel == StageSel::Projector(p.id) { StageSel::None } else { StageSel::Projector(p.id) };
            }
        }
        if ui.button("+ Proiettore").clicked() {
            let id = self.project.new_projector_id();
            self.project.stage.projectors.push(Projector {
                id,
                name: format!("Proiettore {id}"),
                offset: [0.0, 8.0, 15.0],
                rotation: [-15.0, 0.0, 0.0],
                colour: [0.6, 1.0, 0.4],
                render_mode: 3,
                lumens: 15000.0,
                fov: 40.0,
                throw: 15.0,
                resolution: [1920, 1080],
            });
            sel = StageSel::Projector(id);
        }
        self.stage_sel = sel;

        ui.separator();
        match self.stage_sel {
            StageSel::Screen(id) => {
                let mut delete = false;
                if let Some(s) = self.project.stage.screens.iter_mut().find(|s| s.id == id) {
                    ui.label(egui::RichText::new(format!("Schermo: {}", s.name)).strong());
                    crate::stage_menu::screen_props(ui, s, "side");
                    delete = ui.button("Elimina schermo").clicked();
                }
                if delete {
                    self.project.stage.screens.retain(|s| s.id != id);
                    self.stage_sel = StageSel::None;
                }
            }
            StageSel::Projector(id) => {
                let mut delete = false;
                if let Some(p) = self.project.stage.projectors.iter_mut().find(|s| s.id == id) {
                    ui.label(egui::RichText::new(format!("Proiettore: {}", p.name)).strong());
                    crate::stage_menu::projector_props(ui, p, "side");
                    delete = ui.button("Elimina proiettore").clicked();
                }
                if delete {
                    self.project.stage.projectors.retain(|s| s.id != id);
                    self.stage_sel = StageSel::None;
                }
            }
            StageSel::None => {
                let st = &mut self.project.stage;
                egui::Grid::new("stageprops").num_columns(2).spacing([6.0, 3.0]).show(ui, |ui| {
                    ui.label("Pavimento (m)");
                    ui.horizontal(|ui| {
                        ui.add(crate::fields::dv(&mut st.floor_size[0]).speed(0.2).range(2.0..=500.0));
                        ui.add(crate::fields::dv(&mut st.floor_size[1]).speed(0.2).range(2.0..=500.0));
                    });
                    ui.end_row();
                });
                ui.label(egui::RichText::new("Seleziona uno schermo o un proiettore per modificarlo.").small().weak());
            }
        }
    }

    fn central(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::from_rgb(18, 19, 22))).show(ctx, |ui| {
            let full = ui.max_rect();
            match self.view_mode {
                ViewMode::Stage => self.stage_view(ui, full),
                ViewMode::Outputs => self.outputs_page(ui, full),
            }
        });
    }

    /// Stage / Feed and the output frame rate, centred on the menu line.
    fn view_switch(&mut self, ctx: &egui::Context) {
        let top = ctx.screen_rect();
        egui::Area::new(egui::Id::new("view_switch"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(top.center().x, top.top() + 1.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.view_mode, ViewMode::Stage, egui::RichText::new("  Stage  ").strong());
                    ui.selectable_value(&mut self.view_mode, ViewMode::Outputs, egui::RichText::new("  Feed  ").strong());
                    ui.separator();
                    let on = self.show.is_some();
                    let label = if on {
                        egui::RichText::new(" ● SHOW MODE ").strong().color(Color32::WHITE).background_color(Color32::from_rgb(200, 40, 40))
                    } else {
                        egui::RichText::new(" Show mode ").strong()
                    };
                    let tip = match &self.show {
                        Some(s) => format!(
                            "Show mode attivo: finestra bloccata a tutto schermo, tasti di Windows fermati, priorità massima a VideoPizza. Notifiche di Windows: {}. Clicca per uscire.",
                            s.notifications()
                        ),
                        None => "Blocca VideoPizza a tutto schermo per lo spettacolo: niente tasto Windows, Alt+Tab o notifiche, il computer non va in standby e VideoPizza ha la precedenza su tutte le risorse".to_string(),
                    };
                    if ui.selectable_label(on, label).on_hover_text(tip).clicked() {
                        self.set_show_mode(ctx, !on);
                    }
                    if self.show_fps || self.show_usage {
                        ui.separator();
                    }
                    if self.show_fps {
                        let fps = self.fps_shown;
                        let col = if fps >= 50.0 {
                            Color32::from_rgb(120, 220, 120)
                        } else if fps >= 25.0 {
                            Color32::from_rgb(230, 200, 90)
                        } else {
                            Color32::from_rgb(240, 110, 100)
                        };
                        ui.label(egui::RichText::new(format!("uscita {:>3.0} fps", fps)).monospace().color(col))
                            .on_hover_text("Fotogrammi al secondo con cui l'immagine viene aggiornata sugli schermi e sulle uscite");
                    }
                    if self.show_usage {
                        let s = crate::sysstats::get();
                        let part = |ui: &mut egui::Ui, name: &str, v: Option<f32>, tip: &str| {
                            let (txt, col) = match v {
                                Some(p) => (
                                    format!("{name} {:>3.0}%", p),
                                    if p >= 90.0 {
                                        Color32::from_rgb(240, 110, 100)
                                    } else if p >= 70.0 {
                                        Color32::from_rgb(230, 200, 90)
                                    } else {
                                        Color32::from_gray(190)
                                    },
                                ),
                                None => (format!("{name}  --%"), Color32::from_gray(120)),
                            };
                            ui.add_space(14.0);
                            ui.label(egui::RichText::new(txt).monospace().color(col)).on_hover_text(tip);
                        };
                        part(ui, "GPU", s.gpu, "Quanto è occupata la scheda video, in percentuale");
                        part(ui, "CPU", s.cpu, "Quanto è occupato il processore (tutto il computer), in percentuale");
                        part(ui, "RAM", s.ram, "Quanta memoria del computer è in uso, in percentuale");
                    }
                });
            });
    }

    /// The Layout menu: save the panels' arrangement under a name, bring one back, delete
    /// one, or go back to the standard arrangement.
    fn layout_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(260.0);
        ui.label(egui::RichText::new("Salva la disposizione attuale").strong());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.layout_name).hint_text("nome del layout").desired_width(150.0));
            let name = self.layout_name.trim().to_string();
            if ui.add_enabled(!name.is_empty(), egui::Button::new("Salva")).clicked() {
                let l = self.capture_layout(&name);
                self.layouts.retain(|x| x.name != name);
                self.layouts.push(l);
                self.status = match crate::panels::store_layouts(&self.layouts) {
                    Ok(()) => format!("Layout «{name}» salvato"),
                    Err(e) => format!("Layout non salvato: {e}"),
                };
                ui.close_menu();
            }
        });
        ui.separator();
        if self.layouts.is_empty() {
            ui.label(egui::RichText::new("Nessun layout salvato").weak());
        }
        let mut load = None;
        let mut delete = None;
        for (i, l) in self.layouts.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.button(format!("▶ {}", l.name)).on_hover_text("Ripristina questo layout").clicked() {
                    load = Some(i);
                    ui.close_menu();
                }
                if ui.small_button("🗑").on_hover_text("Elimina questo layout").clicked() {
                    delete = Some(i);
                }
            });
        }
        if let Some(i) = load {
            self.layout_to_apply = Some(self.layouts[i].clone());
            self.status = format!("Layout «{}»", self.layouts[i].name);
        }
        if let Some(i) = delete {
            let n = self.layouts.remove(i).name;
            let _ = crate::panels::store_layouts(&self.layouts);
            self.status = format!("Layout «{n}» eliminato");
        }
        ui.separator();
        if ui.button("↺ Layout predefinito").on_hover_text("Timeline mobile in basso, finestre chiuse, nessun lucchetto").clicked() {
            self.layout_to_apply = Some(crate::panels::Layout { name: "predefinito".into(), floating: false, ..Default::default() });
            self.status = "Layout predefinito".into();
            ui.close_menu();
        }
        let n = self.panels.locked.len();
        if n > 0 && ui.button(format!("🔓 Sblocca tutte le finestre ({n})")).clicked() {
            self.panels.locked.clear();
            ui.close_menu();
        }
    }

    /// The panels as they are now.
    fn capture_layout(&self, name: &str) -> crate::panels::Layout {
        let mut rects = vec![];
        for key in crate::panels::PANEL_KEYS {
            if let Some(r) = self.panels.rect_of(egui::Id::new(*key)) {
                rects.push((key.to_string(), [r.left(), r.top(), r.width(), r.height()]));
            }
        }
        let locked = crate::panels::PANEL_KEYS.iter().filter(|k| self.panels.is_locked(egui::Id::new(**k))).map(|k| k.to_string()).collect();
        crate::panels::Layout {
            name: name.to_string(),
            floating: self.floating,
            show_side: self.show_side,
            show_cues: self.show_cues,
            show_tracks: self.show_tracks,
            rects,
            locked,
            tl_size: self.tl_size.map(|s| [s.x, s.y]),
        }
    }

    /// Put the panels where a layout says (at the start of a frame).
    fn apply_layout(&mut self, ctx: &egui::Context, l: &crate::panels::Layout) {
        self.floating = l.floating;
        self.show_side = l.show_side;
        self.show_cues = l.show_cues;
        self.show_tracks = l.show_tracks;
        self.tl_size = l.tl_size.map(|s| Vec2::new(s[0], s[1]));
        let rects = l.rects.iter().map(|(k, r)| (egui::Id::new(k.as_str()), Rect::from_min_size(Pos2::new(r[0], r[1]), Vec2::new(r[2], r[3])))).collect();
        let locked = l.locked.iter().map(|k| egui::Id::new(k.as_str())).collect();
        self.panels.set_preset(rects, locked);
        // forget where the windows were, so they open at the layout's places
        ctx.memory_mut(|m| {
            m.reset_areas();
            m.data.clear();
        });
    }

    /// Turn show mode on or off.
    pub fn set_show_mode(&mut self, ctx: &egui::Context, on: bool) {
        if on && self.show.is_none() {
            self.show = Some(crate::showmode::ShowMode::enter());
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        } else if !on && self.show.is_some() {
            self.show = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }

    /// In show mode, put the window back to full screen if anything took it away.
    fn keep_show_mode(&mut self, ctx: &egui::Context) {
        if self.show.is_none() {
            return;
        }
        let (fs, min) = ctx.input(|i| (i.viewport().fullscreen.unwrap_or(true), i.viewport().minimized.unwrap_or(false)));
        if min {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if !fs && self.frames_drawn % 30 == 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }
    }

    /// Tell the sound output which audio layers should be heard now, in every playing track,
    /// and where in their file (with their volume and fades).
    fn audio_frame(&mut self) {
        if self.screenshot.is_some() {
            return;
        }
        let has_audio = self.project.tracks.iter().any(|t| t.layers.iter().any(|l| l.kind == ModuleKind::Audio));
        if !has_audio && self.audio.is_none() {
            return;
        }
        let mut playing_tracks: Vec<(usize, f64)> = vec![];
        if self.playing {
            playing_tracks.push((self.project.current.min(self.project.tracks.len() - 1), self.beat));
        }
        for (ti, p) in &self.bg {
            if p.playing && *ti != self.project.current && *ti < self.project.tracks.len() {
                playing_tracks.push((*ti, p.beat));
            }
        }
        let mut wanted: Vec<(u64, String, f64, f32)> = vec![];
        for (ti, beat) in &playing_tracks {
            let t = &self.project.tracks[*ti];
            let iso = t.any_isolated();
            let spb = t.sec_per_beat();
            for l in &t.layers {
                if l.kind != ModuleKind::Audio || !l.enabled || !l.render || (iso && !l.isolated) || !l.active_at(*beat) {
                    continue;
                }
                let local = beat - l.start;
                let path = l.value("audio", local).s().to_string();
                if path.is_empty() {
                    continue;
                }
                let sec = local * spb;
                let len = l.length * spb;
                let (fi, fo) = (l.value("fade_in", local).f() as f64, l.value("fade_out", local).f() as f64);
                let mut g = l.value("volume", local).f().max(0.0);
                if fi > 0.0 {
                    g *= (sec / fi).clamp(0.0, 1.0) as f32;
                }
                if fo > 0.0 {
                    g *= ((len - sec) / fo).clamp(0.0, 1.0) as f32;
                }
                wanted.push((l.id, path, sec, g));
            }
        }
        let audio = self.audio.get_or_insert_with(crate::audio::Audio::new);
        if let Some(e) = audio.error.take() {
            self.status = e;
        }
        audio.sync(&wanted, !playing_tracks.is_empty());
        if let Some(e) = audio.take_error() {
            self.status = e;
        }
    }

    /// Rate to draw at: the project's output frame rate when set, otherwise the fastest
    /// display with an active output, else the main display.
    pub fn target_hz(&self) -> f64 {
        if let Ok(v) = std::env::var("PALCO_HZ") {
            if let Ok(v) = v.parse::<f64>() {
                return v.clamp(10.0, 1000.0);
            }
        }
        match self.project.output_fps {
            f if f > 0.0 => return f.clamp(10.0, 1000.0),
            f if f < 0.0 => return self.project.fps.clamp(10.0, 1000.0),
            _ => {}
        }
        let outs = self.displays.iter().filter(|d| self.active_outputs.contains(&d.device)).map(|d| d.hz).max();
        let main = self.displays.iter().filter(|d| d.primary).map(|d| d.hz).max();
        let hz = outs.or(main).unwrap_or(60);
        (hz as f64).clamp(24.0, 240.0)
    }

    /// The frame-rate settings in the side bar: the project's and every output's.
    fn fps_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Frame rate").strong());
        egui::Grid::new("fps_grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label("FPS del progetto");
            let cur = PROJECT_FPS.iter().find(|(v, _)| (v - self.project.fps).abs() < 1e-3).map(|(_, n)| n.to_string()).unwrap_or_else(|| format!("{:.3}", self.project.fps));
            egui::ComboBox::from_id_salt("project_fps").selected_text(cur).width(150.0).show_ui(ui, |ui| {
                for (v, n) in PROJECT_FPS {
                    ui.selectable_value(&mut self.project.fps, *v, *n);
                }
            })
            .response
            .on_hover_text("Il timecode dello spettacolo e il frame rate dichiarato in NDI");
            ui.end_row();
            ui.label("FPS delle uscite");
            let cur = OUTPUT_FPS.iter().find(|(v, _)| (v - self.project.output_fps).abs() < 1e-3).map(|(_, n)| n.to_string()).unwrap_or_else(|| format!("{:.0}", self.project.output_fps));
            let before = self.project.output_fps;
            egui::ComboBox::from_id_salt("output_fps").selected_text(cur).width(150.0).show_ui(ui, |ui| {
                for (v, n) in OUTPUT_FPS {
                    ui.selectable_value(&mut self.project.output_fps, *v, *n);
                }
            })
            .response
            .on_hover_text("Quante immagini al secondo vengono disegnate per gli schermi, i display di uscita e l'NDI (tutte le uscite insieme)");
            ui.end_row();
            if before != self.project.output_fps {
                // NDI sends at the same rate as the outputs
                let rate = self.target_hz().round().clamp(1.0, 240.0) as u32;
                for f in self.project.feeds.iter_mut() {
                    f.ndi_fps = rate;
                }
            }
            ui.label("");
            ui.label(egui::RichText::new(format!("ora: {:.2} immagini/s", self.target_hz())).small().weak());
            ui.end_row();
        });
    }

    /// Start frames at a steady rhythm (one per refresh of the display), sleeping the rest of
    /// each frame. With PALCO_VBLANK, frames instead start just after the desktop's refresh as
    /// Windows reports it (DwmGetCompositionTimingInfo).
    fn pace_frame(&mut self) {
        let target = self.target_hz();
        let iv = std::time::Duration::from_secs_f64(1.0 / target);
        #[cfg(windows)]
        {
            let main = self.displays.iter().find(|d| d.primary).map(|d| d.hz as f64).unwrap_or(60.0);
            // measured on the RTX laptop: the steady rhythm below misses fewer refreshes than
            // locking to the desktop's refresh, so locking is only a test switch (PALCO_VBLANK)
            if (main - target).abs() < 2.0 && std::env::var("PALCO_VBLANK").is_ok() {
                if let Some((wait, period, index)) = crate::displays::until_next_refresh(self.last_refresh) {
                    std::thread::sleep(wait);
                    self.last_refresh = Some(index);
                    self.refresh_period = period;
                    self.frame_next = None;
                    return;
                }
            }
        }
        self.refresh_period = 0.0;
        let now = std::time::Instant::now();
        self.frame_next = Some(match self.frame_next {
            Some(n) if n > now => {
                std::thread::sleep(n - now);
                n + iv
            }
            // a little late: keep the rhythm; very late: start again from now
            Some(n) if now - n < iv => n + iv,
            _ => now + iv,
        });
    }

    /// Smoothed frame rate, refreshed four times a second so it stays readable.
    fn measure_fps(&mut self, ctx: &egui::Context) {
        let dt = ctx.input(|i| i.unstable_dt).max(1e-4);
        let inst = 1.0 / dt;
        self.fps_avg = if self.fps_avg <= 0.0 { inst } else { self.fps_avg * 0.9 + inst * 0.1 };
        if self.wall - self.fps_last >= 0.25 {
            self.fps_shown = self.fps_avg;
            self.fps_last = self.wall;
        }
    }

    fn stage_view(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let resp = ui.interact(rect, ui.id().with("stage3d"), Sense::click_and_drag());
        if resp.dragged_by(egui::PointerButton::Primary) {
            let d = resp.drag_delta();
            self.cam.yaw -= d.x * 0.008;
            self.cam.pitch = (self.cam.pitch + d.y * 0.006).clamp(-0.05, 1.5);
        }
        if resp.dragged_by(egui::PointerButton::Secondary) || resp.dragged_by(egui::PointerButton::Middle) {
            let d = resp.drag_delta();
            let v = self.cam.view(rect);
            let k = self.cam.dist * 0.0018;
            self.cam.target = add(self.cam.target, add(mul(v.r, -d.x * k), mul(v.u, d.y * k)));
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.cam.dist = (self.cam.dist * (-scroll * 0.0015).exp()).clamp(2.0, 200.0);
            }
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(14, 15, 18));
        let v = self.cam.view(rect);
        let st = &self.project.stage;
        // outlines on screen of every object, to find what the mouse is on
        let mut picks: Vec<(StageSel, Vec<Pos2>, f32)> = vec![];

        // floor
        let (fw, fd) = (st.floor_size[0] * 0.5, st.floor_size[1] * 0.5);
        let n = 12;
        let mut floor = egui::Mesh::default();
        for i in 0..n {
            for j in 0..n {
                let x0 = -fw + 2.0 * fw * i as f32 / n as f32;
                let x1 = -fw + 2.0 * fw * (i + 1) as f32 / n as f32;
                let z0 = -fd + 2.0 * fd * j as f32 / n as f32;
                let z1 = -fd + 2.0 * fd * (j + 1) as f32 / n as f32;
                let pts = [[x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1]];
                let pr: Vec<_> = pts.iter().filter_map(|p| v.project(*p)).collect();
                if pr.len() == 4 {
                    let b = floor.vertices.len() as u32;
                    for (p, _) in &pr {
                        floor.colored_vertex(*p, Color32::from_rgb(34, 37, 43));
                    }
                    floor.add_triangle(b, b + 1, b + 2);
                    floor.add_triangle(b, b + 2, b + 3);
                }
            }
        }
        painter.add(egui::Shape::mesh(floor));
        let gs = Stroke::new(1.0_f32, Color32::from_rgb(52, 56, 64));
        let mut x = -fw.floor();
        while x <= fw {
            if let Some(s) = v.segment([x, 0.0, -fd], [x, 0.0, fd]) {
                painter.line_segment(s, gs);
            }
            x += 1.0;
        }
        let mut z = -fd.floor();
        while z <= fd {
            if let Some(s) = v.segment([-fw, 0.0, z], [fw, 0.0, z]) {
                painter.line_segment(s, gs);
            }
            z += 1.0;
        }

        // collect drawables sorted far to near
        let mut items: Vec<(f32, Vec<egui::Shape>)> = vec![];

        for (k, s) in st.screens.iter().enumerate() {
            let centre = s.offset;
            let ax = rotate([1.0, 0.0, 0.0], s.rotation);
            let ay = rotate([0.0, 1.0, 0.0], s.rotation);
            let nrm = rotate([0.0, 0.0, 1.0], s.rotation);
            let (hw, hh) = (s.size[0] * 0.5, s.size[1] * 0.5);
            let corner = |u: f32, w: f32| add(centre, add(mul(ax, (u - 0.5) * 2.0 * hw), mul(ay, (0.5 - w) * 2.0 * hh)));
            let facing_front = dot(nrm, sub(v.eye, centre)) > 0.0;
            let show = match s.content {
                1 => facing_front,
                2 => !facing_front,
                _ => true,
            };
            let depth = v.cam(centre)[2];
            let mut shapes = vec![];
            let proj = s.is_projection();
            let seg = if proj { 28 } else { 10 };
            let tex = self.tex_ids.get(&s.id).copied();
            // projected points of the grid; None if any is behind the camera
            let mut pts: Vec<(Pos2, V3, f32, f32)> = Vec::with_capacity((seg + 1) * (seg + 1));
            let mut ok = true;
            for j in 0..=seg {
                for i in 0..=seg {
                    let u = i as f32 / seg as f32;
                    let w = j as f32 / seg as f32;
                    let wp = corner(u, w);
                    match v.project(wp) {
                        Some((p, _)) => pts.push((p, wp, u, w)),
                        None => ok = false,
                    }
                }
            }
            let grid = |colour: &dyn Fn(V3) -> Color32, tex: Option<egui::TextureId>| -> egui::Mesh {
                let mut mesh = match tex {
                    Some(id) => egui::Mesh::with_texture(id),
                    None => egui::Mesh::default(),
                };
                for (p, wp, u, w) in &pts {
                    mesh.vertices.push(egui::epaint::Vertex { pos: *p, uv: Pos2::new(*u, *w), color: colour(*wp) });
                }
                let row = (seg + 1) as u32;
                for j in 0..seg as u32 {
                    for i in 0..seg as u32 {
                        let a = j * row + i;
                        mesh.add_triangle(a, a + 1, a + row + 1);
                        mesh.add_triangle(a, a + row + 1, a + row);
                    }
                }
                mesh
            };
            if ok {
                if proj {
                    // matte projection surface, then the content only where projectors light it
                    let a = (s.alpha * 255.0) as u8;
                    shapes.push(egui::Shape::mesh(grid(&|_| Color32::from_rgba_unmultiplied(112, 114, 120, a), None)));
                    if let (true, Some(id)) = (show, tex) {
                        let lit = |wp: V3| -> Color32 {
                            let l: f32 = st.projectors.iter().map(|p| p.light_at(wp, nrm)).sum();
                            Color32::WHITE.gamma_multiply((l.min(1.0) * s.alpha).clamp(0.0, 1.0))
                        };
                        shapes.push(egui::Shape::mesh(grid(&lit, Some(id))));
                    }
                } else {
                    let tint = if show && tex.is_some() {
                        Color32::WHITE.gamma_multiply(s.alpha)
                    } else {
                        Color32::from_rgba_unmultiplied(20, 21, 24, (s.alpha * 255.0) as u8)
                    };
                    let t = if show { tex } else { None };
                    shapes.push(egui::Shape::mesh(grid(&|_| tint, t)));
                }
            }
            let selected = self.stage_sel == StageSel::Screen(s.id);
            let frame_col = if selected { Color32::from_rgb(255, 160, 40) } else { Color32::from_rgb(70, 74, 82) };
            let cs = [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)];
            let poly: Vec<Pos2> = cs.iter().filter_map(|c| v.project(*c).map(|p| p.0)).collect();
            if poly.len() == 4 {
                picks.push((StageSel::Screen(s.id), poly, depth));
            }
            for e in 0..4 {
                if let Some(sg) = v.segment(cs[e], cs[(e + 1) % 4]) {
                    shapes.push(egui::Shape::line_segment(sg, Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, frame_col)));
                }
            }
            // feet to the floor
            for c in [cs[2], cs[3]] {
                if c[1] > 0.05 {
                    if let Some(sg) = v.segment(c, [c[0], 0.0, c[2]]) {
                        shapes.push(egui::Shape::line_segment(sg, Stroke::new(1.0_f32, Color32::from_rgb(60, 63, 70))));
                    }
                }
            }
            if let Some((p, _)) = v.project(add(corner(0.5, 0.0), [0.0, 0.25, 0.0])) {
                shapes.push(ui.fonts(|f| {
                    egui::Shape::text(
                        f,
                        p,
                        egui::Align2::CENTER_BOTTOM,
                        &s.name,
                        egui::FontId::proportional(11.0),
                        if selected { frame_col } else { Color32::from_gray(150) },
                    )
                }));
            }
            let _ = k;
            items.push((depth, shapes));
        }

        for p in &st.projectors {
            let selected = self.stage_sel == StageSel::Projector(p.id);
            let c = p.colour;
            let mut shapes = vec![];
            let mut beams = vec![];
            let half = (p.fov.to_radians() * 0.5).tan();
            let aspect = p.aspect();
            let dirs = [[-half, half / aspect, -1.0], [half, half / aspect, -1.0], [half, -half / aspect, -1.0], [-half, -half / aspect, -1.0]];
            let far: Vec<V3> = dirs.iter().map(|d| add(p.offset, mul(rotate(*d, p.rotation), p.throw))).collect();
            if p.render_mode == 1 || p.render_mode == 3 {
                let a = v.project(p.offset);
                for e in 0..4 {
                    if let (Some((pa, _)), Some((pb, _)), Some((pc, _))) = (a, v.project(far[e]), v.project(far[(e + 1) % 4])) {
                        beams.push(egui::Shape::convex_polygon(vec![pa, pb, pc], col(c, 0.03), Stroke::NONE));
                    }
                }
            }
            if p.render_mode >= 2 {
                let st = Stroke::new(if selected { 1.8_f32 } else { 1.0_f32 }, col(c, 0.85));
                for e in 0..4 {
                    if let Some(sg) = v.segment(p.offset, far[e]) {
                        shapes.push(egui::Shape::line_segment(sg, st));
                    }
                    if let Some(sg) = v.segment(far[e], far[(e + 1) % 4]) {
                        shapes.push(egui::Shape::line_segment(sg, st));
                    }
                }
            }
            if let Some((pp, z)) = v.project(p.offset) {
                let r = (60.0 / z).clamp(3.0, 14.0);
                let hit = Rect::from_center_size(pp, Vec2::new(r * 1.6 + 12.0, r + 12.0));
                picks.push((StageSel::Projector(p.id), vec![hit.left_top(), hit.right_top(), hit.right_bottom(), hit.left_bottom()], z - 0.5));
                shapes.push(egui::Shape::rect_filled(
                    Rect::from_center_size(pp, Vec2::new(r * 1.6, r)),
                    egui::CornerRadius::same(2),
                    if selected { Color32::from_rgb(255, 160, 40) } else { col(c, 1.0) },
                ));
                shapes.push(ui.fonts(|f| {
                    egui::Shape::text(
                        f,
                        pp + Vec2::new(0.0, -r),
                        egui::Align2::CENTER_BOTTOM,
                        &p.name,
                        egui::FontId::proportional(10.0),
                        Color32::from_gray(160),
                    )
                }));
            }
            items.push((f32::MAX, beams));
            items.push((v.cam(p.offset)[2], shapes));
        }

        // people in the audience area
        for i in 0..st.people {
            let hx = crate::render::rnd(i, 1);
            let hz = crate::render::rnd(i, 2);
            let x = (hx - 0.5) * fw * 1.6;
            let z = 4.0 + hz * (fd - 5.0).max(1.0);
            let hgt = 1.6 + crate::render::rnd(i, 3) * 0.25;
            let foot = [x, 0.0, z];
            let head = [x, hgt, z];
            if let (Some((pf, _)), Some((ph, d))) = (v.project(foot), v.project(head)) {
                let w = (0.32 * v.focal / d).max(1.0);
                let colr = Color32::from_rgb(46, 50, 58);
                let body = egui::Shape::line_segment([pf, ph + (pf - ph) * 0.12], Stroke::new(w, colr));
                let headc = egui::Shape::circle_filled(ph, w * 0.55, colr);
                items.push((d, vec![body, headc]));
            }
        }

        items.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        for (_, shapes) in items {
            painter.extend(shapes);
        }

        // ---- clicks on objects: left selects, right opens the details menu
        let hit = |p: Pos2| -> StageSel {
            picks
                .iter()
                .filter(|(_, poly, _)| point_in_poly(p, poly))
                .min_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
                .map(|x| x.0)
                .unwrap_or(StageSel::None)
        };
        if let Some(hp) = resp.hover_pos() {
            if hit(hp) != StageSel::None && !resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.stage_sel = hit(p);
            }
        }
        if resp.secondary_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let h = hit(p);
                self.ctx_floor = v.floor_point(p);
                if h != StageSel::None {
                    // right-click on an object: its properties window, on the right of the screen
                    if self.ctx_obj != h {
                        self.obj_win_new = true;
                    }
                    self.ctx_obj = h;
                    self.stage_sel = h;
                } else {
                    // right-click on empty space: show (or hide) the side panel
                    self.show_side = !self.show_side;
                }
            }
        }

        // HUD
        let hud = format!(
            "{}  ·  {}   ·   clic: seleziona   ·   tasto destro su un oggetto: dettagli   ·   tasto destro sul vuoto: impostazioni   ·   trascina: ruota   ·   destro trascinato: sposta   ·   rotella: zoom",
            self.project.track().name,
            self.project.track().section_name(self.beat)
        );
        let hud_y = match self.tl_win_rect {
            Some(t) if t.top() < rect.bottom() && t.top() > rect.top() + 80.0 && t.left() < rect.left() + 300.0 => t.top() - 6.0,
            _ => rect.bottom() - 8.0,
        };
        painter.text(
            Pos2::new(rect.left() + 10.0, hud_y),
            egui::Align2::LEFT_BOTTOM,
            hud,
            egui::FontId::proportional(11.0),
            Color32::from_gray(110),
        );

        // preview quality, bottom right just above the timeline
        // (with a floating timeline over the bottom of the stage: just above it)
        let bottom = match self.tl_win_rect {
            Some(t) if t.top() < rect.bottom() && t.top() > rect.top() + 80.0 && t.right() > rect.right() - 260.0 && t.left() < rect.right() => t.top() - 2.0,
            _ => rect.bottom() - 6.0,
        };
        let qr = Rect::from_min_max(Pos2::new(rect.right() - 250.0, bottom - 28.0), Pos2::new(rect.right() - 10.0, bottom));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(qr).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            let names = ["Bassa", "Media", "Alta", "Piena"];
            let cur = names[self.preview_q.min(names.len() - 1)];
            egui::ComboBox::from_id_salt("stage_preview_q")
                .selected_text(egui::RichText::new(cur).strong())
                .width(90.0)
                .show_ui(ui, |ui| {
                    for (i, n) in names.iter().enumerate().take(3) {
                        ui.selectable_value(&mut self.preview_q, i, *n).on_hover_text(PREVIEW_QUALITY[i].0);
                    }
                })
                .response
                .on_hover_text("Qualità della preview: Bassa 480 px, Media 960 px, Alta 1920 px (Piena si sceglie in Feed › Gestione uscite)");
            ui.label(egui::RichText::new("Qualità preview").color(Color32::from_gray(170)));
        });
    }

    /// How to connect Claude (or another MCP client) to VideoPizza.
    fn mcp_window(&mut self, ctx: &egui::Context) {
        if !self.show_mcp {
            return;
        }
        let mut open = true;
        let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("videopizza-mcp.exe"))).unwrap_or_default();
        let have = exe.is_file();
        let cmd = format!("claude mcp add videopizza \"{}\"", exe.display());
        let desktop = format!("\"videopizza\": {{ \"command\": \"{}\" }}", exe.display().to_string().replace('\\', "\\\\"));
        egui::Window::new("Controllo da Claude (MCP)").open(&mut open).default_width(560.0).show(ctx, |ui| {
            ui.label("Claude e gli altri assistenti con MCP possono controllare tutto VideoPizza: riproduzione e posizione, tracce e cue, layer con valori e keyframe, creare e modificare schermi e proiettori, mappatura dei layer sugli schermi, uscite virtuali e regioni, display, NDI, impostazioni, annulla, screenshot.");
            ui.add_space(4.0);
            match &self.remote {
                Some(r) => ui.label(egui::RichText::new(format!("In ascolto solo su questo computer (127.0.0.1:{}) · richieste ricevute: {}{}", r.port, r.count, if r.last.is_empty() { String::new() } else { format!(" · ultima: {}", r.last) })).color(Color32::from_rgb(120, 220, 120))),
                None => ui.label(egui::RichText::new("Controllo locale non attivo (porta occupata?)").color(Color32::from_rgb(240, 110, 100))),
            };
            if self.show.is_some() {
                ui.label(egui::RichText::new("Show mode attivo: l'MCP può solo leggere (stato, elenchi, screenshot); ogni modifica viene rifiutata.").color(Color32::from_rgb(255, 170, 70)));
            } else {
                ui.label(egui::RichText::new("In Show mode l'MCP diventa di sola lettura.").weak());
            }
            ui.separator();
            if !have {
                ui.label(egui::RichText::new(format!("Non trovo {}", exe.display())).color(Color32::from_rgb(240, 110, 100)));
            }
            ui.label(egui::RichText::new("Claude Code: in un terminale").strong());
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut cmd.clone()).desired_width(440.0).font(egui::TextStyle::Monospace));
                if ui.button("Copia").clicked() {
                    ui.ctx().copy_text(cmd.clone());
                }
            });
            ui.label(egui::RichText::new("Claude Desktop: in claude_desktop_config.json, dentro \"mcpServers\"").strong());
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut desktop.clone()).desired_width(440.0).font(egui::TextStyle::Monospace));
                if ui.button("Copia").clicked() {
                    ui.ctx().copy_text(desktop.clone());
                }
            });
            ui.label(egui::RichText::new("VideoPizza deve essere aperto mentre lo si usa.").small().weak());
        });
        self.show_mcp = open;
    }

    fn help_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_help;
        egui::Window::new("Scorciatoie").open(&mut open).resizable(false).show(ctx, |ui| {
            egui::Grid::new("help").num_columns(2).striped(true).show(ui, |ui| {
                for (k, d) in [
                    ("Spazio", "Play / Stop"),
                    ("Home", "Torna all'inizio"),
                    ("PagSu / PagGiù", "Sezione precedente / successiva"),
                    ("Clic su un layer", "Apre / chiude il suo editor"),
                    ("Maiusc + clic", "Aggiunge alla selezione"),
                    ("M / I / D + clic", "Mute / Isola / Disabilita il layer"),
                    ("Trascina un layer", "Sposta (bordi: ridimensiona)"),
                    ("Trascina area vuota", "Selezione multipla"),
                    ("Ctrl+Alt+← / →", "Sposta i layer di una battuta"),
                    ("Canc", "Elimina i layer selezionati"),
                    ("Ctrl+C / Ctrl+V / Ctrl+D", "Copia / Incolla / Duplica"),
                    ("Ctrl+Z / Ctrl+Y", "Annulla / Ripeti"),
                    ("Ctrl+rotella, + / -", "Zoom della timeline"),
                    ("/", "Lista cue"),
                    ("Ctrl+S / Ctrl+O", "Salva / Apri"),
                    ("F11", "Schermo intero (senza barra del titolo)"),
                ] {
                    ui.label(egui::RichText::new(k).strong());
                    ui.label(d);
                    ui.end_row();
                }
            });
        });
        self.show_help = open;
    }

    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        self.frame += 1;
        let at: u64 = std::env::var("PALCO_SHOT_FRAME").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
        // chat test: wait for Claude's answer (the picture is taken once it has finished)
        let chat_waiting = std::env::var("PALCO_CHAT").map(|v| v.len() > 1).unwrap_or(false) && (self.chat_test.is_some() || self.chat.busy());
        if self.frame >= at && !self.shot_requested && !chat_waiting {
            self.shot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let img = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = img {
            let [w, h] = img.size;
            let mut bytes = Vec::with_capacity(w * h * 4);
            for p in &img.pixels {
                bytes.extend_from_slice(&[p.r(), p.g(), p.b(), 255]);
            }
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buf.save(&path);
            }
            if std::env::var("PALCO_CHAT").is_ok() {
                // the chat transcript beside the picture
                let msgs = self.chat.shared.lock().map(|s| s.msgs.clone()).unwrap_or_default();
                let txt: String = msgs
                    .iter()
                    .map(|m| {
                        let who = match m.who {
                            crate::chat::Who::You => "TU",
                            crate::chat::Who::Claude => "CLAUDE",
                            crate::chat::Who::Tool => "STRUMENTO",
                            crate::chat::Who::Error => "ERRORE",
                        };
                        format!("{who}: {}\n", m.text)
                    })
                    .collect();
                let _ = std::fs::write(path.with_extension("txt"), txt);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.frame > at.max(900) + 300 && !(chat_waiting && self.frame < 60_000) {
            // Safety net: never hang in screenshot mode.
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[derive(Clone, Copy)]
pub enum MoveTo {
    Up,
    Down,
    Top,
    Bottom,
}

fn point_in_poly(p: Pos2, poly: &[Pos2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

#[allow(dead_code)]
fn vec3(ui: &mut egui::Ui, v: &mut [f32; 3], speed: f64) {
    ui.horizontal(|ui| {
        for c in v.iter_mut() {
            ui.add(crate::fields::dv(c).speed(speed).max_decimals(2));
        }
    });
}

pub(crate) fn load(p: &std::path::Path) -> Result<Project, String> {
    let s = std::fs::read_to_string(p).map_err(|e| format!("Impossibile leggere il file: {e}"))?;
    let pr: Project = serde_json::from_str(&s).map_err(|e| format!("File non valido: {e}"))?;
    if pr.tracks.is_empty() {
        return Err("Il file non contiene tracce".into());
    }
    Ok(pr)
}

fn style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::from_rgb(30, 31, 35);
    v.window_fill = Color32::from_rgb(36, 38, 43);
    v.extreme_bg_color = Color32::from_rgb(20, 21, 24);
    v.faint_bg_color = Color32::from_rgb(38, 40, 45);
    v.selection.bg_fill = Color32::from_rgb(196, 112, 24);
    v.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(255, 190, 110));
    v.hyperlink_color = Color32::from_rgb(255, 170, 70);
    v.widgets.hovered.bg_fill = Color32::from_rgb(70, 64, 56);
    v.window_corner_radius = egui::CornerRadius::same(4);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(6.0, 4.0);
        s.spacing.button_padding = Vec2::new(6.0, 2.0);
    });
}

/// Where the mouse is in the main window, read from the system. While files are dragged in from
/// Explorer the window gets no mouse moves, so this is how a drop finds its place.
pub fn os_cursor_pos(ctx: &egui::Context) -> Option<Pos2> {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Pt {
            x: i32,
            y: i32,
        }
        #[link(name = "user32")]
        extern "system" {
            fn GetCursorPos(p: *mut Pt) -> i32;
        }
        let mut p = Pt { x: 0, y: 0 };
        if unsafe { GetCursorPos(&mut p) } == 0 {
            return None;
        }
        let ppp = ctx.pixels_per_point();
        let inner = ctx.input(|i| i.viewport().inner_rect)?;
        Some(Pos2::new(p.x as f32 / ppp - inner.min.x, p.y as f32 / ppp - inner.min.y))
    }
    #[cfg(not(windows))]
    {
        ctx.input(|i| i.pointer.hover_pos())
    }
}

/// The tabs of the Impostazioni window.
pub const SETTINGS_TABS: &[&str] = &["Spettacolo e tracce", "Frame rate", "Timecode SMPTE", "Controllo MIDI", "Palco"];

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.pace_frame();
        let t_update = std::time::Instant::now();
        let raw = self.last_frame_at.map(|p| t_update.duration_since(p).as_secs_f64());
        if let Some(r) = raw {
            if self.stress.as_ref().map(|s| s.1.is_some()).unwrap_or(false) {
                self.intervals.push(r as f32);
            }
        }
        self.last_frame_at = Some(t_update);
        self.engine.drop_idle_videos();
        // Time moves by the refresh period, measured over many frames, instead of each frame's
        // slightly uneven length: video frames then follow each other one per refresh without
        // repeats or skips. A really late frame still counts its real length.
        let raw = raw.unwrap_or(1.0 / 60.0).clamp(0.0, 0.1);
        let nominal = if self.refresh_period > 0.0 { self.refresh_period } else { 1.0 / self.target_hz() };
        if self.refresh_period > 0.0 || self.avg_period <= 0.0 || (self.avg_period - nominal).abs() > nominal * 0.2 {
            self.avg_period = nominal;
        }
        if (raw - self.avg_period).abs() < self.avg_period * 0.25 {
            self.avg_period += (raw - self.avg_period) * 0.01;
        }
        let dt = if (raw - self.avg_period).abs() < self.avg_period * 0.15 { self.avg_period } else { raw };
        self.wall += dt;
        self.shortcuts(ctx);
        if let Ok(dev) = std::env::var("PALCO_TEST_LIVE") {
            // self-test: a Live input layer on top showing a device; "ndi" = our own NDI output
            if self.wall > 0.2 && self.wall - dt <= 0.2 {
                self.playing = false;
                if dev == "ndi" {
                    for f in self.project.feeds.iter_mut() {
                        f.ndi = true;
                    }
                }
                let len = self.project.track().length_beats;
                let kind = if dev == "ndi" || dev.starts_with(crate::live::NDI_PREFIX) { ModuleKind::NdiInput } else { ModuleKind::LiveInput };
                self.add_layer_at(kind, 0.0, 0);
                if let Some(id) = self.selected.first().copied() {
                    if let Some(l) = self.project.track_mut().find_mut(id) {
                        l.length = len;
                        l.params.insert("size".into(), crate::fields::FieldValue::F(0.6));
                        if dev != "ndi" {
                            l.params.insert("device".into(), crate::fields::FieldValue::S(dev.clone()));
                        }
                    }
                }
                self.editors.clear();
            }
            if dev == "ndi" && self.wall > 3.0 && self.wall - dt <= 3.0 {
                crate::live::devices(true);
            }
            if dev == "ndi" && self.wall > 6.0 && self.wall - dt <= 6.0 {
                let found: Vec<String> = crate::live::devices(false).into_iter().filter(|d| d.starts_with(crate::live::NDI_PREFIX) && !d.contains("Webcam")).collect();
                let _ = std::fs::write(std::env::temp_dir().join("vp-ndi-sources.txt"), found.join("\n"));
                if let (Some(src), Some(id)) = (found.first().cloned(), self.selected.first().copied()) {
                    if let Some(l) = self.project.track_mut().find_mut(id) {
                        l.params.insert("device".into(), crate::fields::FieldValue::S(src));
                    }
                }
            }
        }
        if std::env::var("PALCO_SHOW_ON").is_ok() && self.wall > 1.0 && self.wall - dt <= 1.0 {
            // self-test: show mode on and left on
            self.set_show_mode(ctx, true);
        }
        if let Ok(r) = std::env::var("PALCO_MIDI_TEST") {
            // self-test: learn CC 7 → master, CC 8 → a layer's opacity, note 60 → play/stop
            if self.wall > 0.5 && self.wall - dt <= 0.5 {
                let layer = self.project.track().layers[0].id;
                let lname = self.project.track().layers[0].name.clone();
                self.playing = false;
                self.control.learn = Some(MidiTarget::Master);
                self.midi_control(false, 1, 7, 10);
                self.midi_control(false, 1, 7, 64);
                self.control.learn = Some(MidiTarget::LayerField(layer, "opacity".into()));
                self.midi_control(false, 1, 8, 0);
                self.midi_control(false, 1, 8, 32);
                self.control.learn = Some(MidiTarget::PlayStop);
                self.midi_control(true, 1, 60, 100);
                self.midi_control(true, 1, 60, 100);
                let op = self.project.track().layers[0].value("opacity", 0.0).f();
                let maps: Vec<String> = self.project.midi_maps.iter().map(|m| format!("{} {} ch{} → {}", if m.note { "Nota" } else { "CC" }, m.number, m.channel, self.target_name_pub(&m.target))).collect();
                let txt = format!(
                    "collegamenti:\n{}\nluminosità generale dopo CC7=64: {:.3}\nopacità di «{lname}» dopo CC8=32: {:.3}\nin play dopo la nota 60: {}\n",
                    maps.join("\n"),
                    self.project.master_brightness,
                    op,
                    self.playing
                );
                let _ = std::fs::write(&r, txt);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if let Ok(r) = std::env::var("PALCO_TC_TEST") {
            // self-test: timecode from 01:00:05:00 running for 3 s, then silent; the open track
            // starts at 01:00:00:00 and follows it
            if self.wall < 0.05 {
                self.project.tc_source = crate::midi::TcSource::Ltc;
                self.project.track_mut().tc_follow = true;
                self.project.track_mut().tc_start = 3600.0;
                self.playing = false;
            }
            if self.wall >= 1.0 && self.wall < 4.0 {
                self.control.tc.feed_position(3605.0 + (self.wall - 1.0), 25.0);
            }
            let spb = self.project.track().sec_per_beat();
            let line = |a: &App, label: &str| format!("{label}: traccia a {:.2} s ({}), in play: {}\n", a.beat * spb, crate::midi::tc_text(3600.0 + a.beat * spb, 25.0), a.playing);
            if self.wall >= 3.9 && self.wall - dt < 3.9 {
                self.control.last_msg = line(self, "con timecode a 01:00:07:22");
            }
            if self.wall >= 5.0 && self.wall - dt < 5.0 {
                let txt = format!("{}{}", self.control.last_msg, line(self, "1 s dopo che il timecode si è fermato"));
                let _ = std::fs::write(&r, txt);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        self.control_frame();
        self.remote_frame(ctx);
        self.advance(dt);
        self.advance_bg(dt);
        let t_render = std::time::Instant::now();
        self.render_canvases(ctx, frame, dt);
        self.prof[1] += t_render.elapsed().as_secs_f64();
        self.audio_frame();
        self.keep_show_mode(ctx);
        if self.view_mode != ViewMode::Stage {
            // the timeline isn't drawn: nothing can be dropped onto it
            self.tl.geom = None;
        }
        self.dropped_files(ctx);
        if let Some(e) = self.engine.last_error.take() {
            self.status = e;
        }

        if let Some(l) = self.layout_to_apply.take() {
            self.apply_layout(ctx, &l);
        }
        self.menu_bar(ctx);
        self.panels.begin_frame(ctx.available_rect());
        self.measure_fps(ctx);
        self.view_switch(ctx);
        self.stage_panel(ctx);
        // the timeline only in Stage; Feed uses the whole window for mapping and outputs
        self.tl_win_rect = None;
        if self.view_mode == ViewMode::Stage {
            if self.floating {
                // a panel of its own, anywhere over the stage, snapping to the others
                let id = egui::Id::new("timeline_window");
                let free = ctx.available_rect();
                let w = egui::Window::new(egui::RichText::new("Timeline").strong().size(13.0))
                    .id(id)
                    .resizable(false)
                    .collapsible(true)
                    .default_pos(Pos2::new(free.left(), free.bottom() - 380.0))
                    .frame(egui::Frame::window(&ctx.style()).fill(Color32::from_rgb(26, 27, 31)).inner_margin(egui::Margin::same(6)));
                let w = self.panels.place(id, w);
                let size = *self.tl_size.get_or_insert(Vec2::new(free.width() - 16.0, 330.0));
                let max = (free.size() - Vec2::new(16.0, 40.0)).max(Vec2::new(520.0, 150.0));
                let tl_locked = self.panels.is_locked(id);
                if let Some(r) = w.show(ctx, |ui| {
                    // exactly the size chosen with the corner grip, so the content never pushes
                    // the panel bigger
                    let inner = Rect::from_min_size(ui.available_rect_before_wrap().min, size);
                    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                        ui.set_clip_rect(inner.expand(2.0));
                        self.timeline_ui(ui);
                    });
                    ui.allocate_rect(inner, Sense::hover());
                    // corner grip: drag to resize (not while the panel is locked)
                    if tl_locked {
                        return;
                    }
                    let grip = Rect::from_min_max(inner.right_bottom() - Vec2::splat(16.0), inner.right_bottom() + Vec2::splat(4.0));
                    let g = ui.interact(grip, ui.id().with("tl_grip"), Sense::drag());
                    let c = if g.hovered() || g.dragged() { Color32::from_rgb(255, 170, 70) } else { Color32::from_gray(120) };
                    for k in 0..3 {
                        let o = 4.0 + k as f32 * 4.0;
                        ui.painter().line_segment([inner.right_bottom() + Vec2::new(-o, 2.0), inner.right_bottom() + Vec2::new(2.0, -o)], Stroke::new(1.5_f32, c));
                    }
                    if g.hovered() || g.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                    }
                    if g.dragged() {
                        let s = self.tl_size.get_or_insert(size);
                        *s = (*s + g.drag_delta()).clamp(Vec2::new(520.0, 150.0), max);
                    }
                }) {
                    self.panels.track(ctx, id, r.response.rect);
                    self.panels.lock_button(ctx, id, r.response.rect, false);
                    self.tl_win_rect = Some(r.response.rect);
                }
            } else {
                egui::TopBottomPanel::bottom("timeline")
                    .resizable(true)
                    .default_height(330.0)
                    .min_height(160.0)
                    .frame(egui::Frame::NONE.fill(Color32::from_rgb(26, 27, 31)).inner_margin(egui::Margin::same(6)))
                    .show(ctx, |ui| self.timeline_ui(ui));
            }
        }
        self.central(ctx);
        if self.view_mode == ViewMode::Stage {
            // layer windows belong with the timeline: hidden in Feed, back in Stage
            self.editor_windows(ctx);
            self.object_window(ctx);
        }
        self.cue_window(ctx);
        self.track_window(ctx);
        self.help_window(ctx);
        self.mcp_window(ctx);
        if self.frame > 30 {
            if let Some(t) = self.chat_test.take() {
                self.chat.send(t, self.show.is_some(), ctx.clone());
            }
        }
        self.chat_window(ctx);
        self.panels.paint_guides(ctx);
        self.output_viewports(ctx);
        self.ndi_step();
        self.frames_drawn += 1;
        if std::env::var("PALCO_LAYOUT_TEST").is_ok() && self.wall > 1.0 && self.wall - dt <= 1.0 {
            // self-test: lock the timeline, save a layout, then bring it back
            self.panels.locked.insert(egui::Id::new("timeline_window"));
            self.show_cues = true;
            let l = self.capture_layout("prova");
            self.layouts = vec![l.clone()];
            let _ = crate::panels::store_layouts(&self.layouts);
            self.layout_to_apply = crate::panels::load_layouts().into_iter().next();
        }
        if let Ok(r) = std::env::var("PALCO_SHOW_TEST") {
            // self-test: show mode on for a few seconds, then report and close
            if self.wall > 0.5 && self.wall - dt <= 0.5 {
                self.set_show_mode(ctx, true);
            }
            if self.wall > 4.0 && self.wall - dt <= 4.0 {
                let (fs, top) = ctx.input(|i| (i.viewport().fullscreen, i.viewport().inner_rect));
                let note = self.show.as_ref().map(|s| s.notifications()).unwrap_or("-");
                let _ = std::fs::write(&r, format!("show mode: {}\ntutto schermo: {:?}\nfinestra: {:?}\nnotifiche: {note}\n", self.show.is_some(), fs, top));
                self.set_show_mode(ctx, false);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if let Ok(r) = std::env::var("PALCO_AUDIO_REPORT") {
            if self.wall > 3.0 && self.wall - dt <= 3.0 {
                let txt = self.audio.as_ref().map(|a| a.report()).unwrap_or_else(|| "nessuna uscita audio aperta".into());
                let _ = std::fs::write(&r, format!("tempo spettacolo {:.2} s\n{txt}", self.beat * self.project.track().sec_per_beat()));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        self.prof[0] += t_update.elapsed().as_secs_f64();
        if let Some((report, mark)) = self.stress.clone() {
            let uploads = self.gpu.as_ref().map(|g| g.uploads).unwrap_or(0);
            match mark {
                None if self.wall > 5.0 => {
                    for v in self.engine.videos.values() {
                        v.asked.store(0, std::sync::atomic::Ordering::Relaxed);
                        v.ready.store(0, std::sync::atomic::Ordering::Relaxed);
                    }
                    self.prof = [0.0; 2];
                    if let Some(g) = self.gpu.as_mut() {
                        g.upload_secs = 0.0;
                    }
                    self.stress = Some((report, Some((std::time::Instant::now(), self.frames_drawn, uploads))))
                }
                Some((t0, f0, u0)) if t0.elapsed().as_secs_f64() > 10.0 => {
                    let s = t0.elapsed().as_secs_f64();
                    let nf = (self.frames_drawn - f0).max(1) as f64;
                    let up = self.gpu.as_ref().map(|g| g.upload_secs).unwrap_or(0.0);
                    let timing = format!(
                        "ms per fotogramma: totale {:.1}, update {:.1}, disegno schermi {:.1}, caricamento video {:.1}\n",
                        s / nf * 1000.0,
                        self.prof[0] / nf * 1000.0,
                        self.prof[1] / nf * 1000.0,
                        up / nf * 1000.0
                    );
                    let period = 1.0 / self.target_hz() as f32;
                    let long = self.intervals.iter().filter(|&&i| i > period * 1.5).count();
                    let mean = self.intervals.iter().sum::<f32>() / self.intervals.len().max(1) as f32;
                    let sd = (self.intervals.iter().map(|i| (i - mean) * (i - mean)).sum::<f32>() / self.intervals.len().max(1) as f32).sqrt();
                    let (asked, ready) = self.engine.videos.values().fold((0u64, 0u64), |a, v| (a.0 + v.asked.load(std::sync::atomic::Ordering::Relaxed), a.1 + v.ready.load(std::sync::atomic::Ordering::Relaxed)));
                    let timing = format!(
                        "{timing}fotogrammi lunghi (>1,5 refresh): {long} su {}\nintervallo medio {:.2} ms, scarto {:.2} ms\nfotogrammi video pronti in tempo: {ready} su {asked}\n",
                        self.intervals.len(),
                        mean * 1000.0,
                        sd * 1000.0
                    );
                    let _ = std::fs::write(format!("{report}.tempi"), timing);
                    let vids: Vec<String> = self.engine.videos.keys().map(|k| format!("{k}: {}", crate::video::decoder_for(k.split_once('|').map(|x| x.1).unwrap_or(k)))).collect();
                    let txt = format!(
                        "disegno: {}\nritmo voluto: {:.0} Hz\nfps medi: {:.1}\nfotogrammi video caricati al secondo (tutti i layer): {:.1}\nuscite accese: {:?}\nvideo: {:#?}\n",
                        if self.gpu.is_some() { "scheda video" } else { "processore" },
                        self.target_hz(),
                        (self.frames_drawn - f0) as f64 / s,
                        (uploads - u0) as f64 / s,
                        self.active_outputs,
                        vids
                    );
                    let _ = std::fs::write(&report, txt);
                    self.stress = None;
                    self.active_outputs.clear();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }
        if let (Ok(dev), Ok(path)) = (std::env::var("PALCO_OUTPUT_TEST"), std::env::var("PALCO_OUTPUT_REPORT")) {
            if self.wall > 5.0 {
                let r = self.out_report.get(&dev).cloned().unwrap_or_else(|| "nessuna finestra di uscita".into());
                let _ = std::fs::write(&path, r);
                self.active_outputs.clear();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.screenshot.is_some() {
            if let Ok(v) = std::env::var("PALCO_MENU_TEST") {
                self.ctx_obj = match v.strip_prefix("projector") {
                    Some(n) => StageSel::Projector(n.parse().unwrap_or(1)),
                    None => StageSel::Screen(1),
                };
                self.stage_sel = self.ctx_obj;
                // the properties window is drawn by object_window, as after a right-click
            }
            // pictures for the guide: the timeline's new-layer menu and the Layout menu, open
            if let Ok(v) = std::env::var("PALCO_GUIDE_MENU") {
                let at = self.tl.geom.map(|g| g.0.min + egui::vec2(520.0, 120.0)).unwrap_or(egui::pos2(600.0, 500.0));
                egui::Area::new(egui::Id::new("guide_menu"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(if v == "layout" { egui::pos2(185.0, 26.0) } else { at })
                    .show(ctx, |ui| {
                        egui::Frame::menu(ui.style()).show(ui, |ui| {
                            if v == "layout" {
                                if self.layouts.is_empty() {
                                    self.layouts.push(crate::panels::Layout { name: "Concerto".into(), floating: true, ..Default::default() });
                                    self.layouts.push(crate::panels::Layout { name: "Teatro".into(), floating: true, ..Default::default() });
                                }
                                self.layout_menu(ui)
                            } else {
                                self.tl.ctx_place = Some((8.0, 2));
                                self.new_layer_menu_pub(ui)
                            }
                        });
                    });
            }
        }
        if let Some(p) = self.ndi_test.clone() {
            if self.wall > 4.0 {
                self.ndi_test = None;
                let found = crate::ndi::find_sources(3000);
                let active: Vec<String> = self.ndi.values().map(|o| format!("{} ({} ricevitori)", o.name, o.connections())).collect();
                let txt = format!("sorgenti trovate in rete: {:?}\nsorgenti attive in VideoPizza: {:?}\nerrore: {:?}\n", found, active, self.ndi_error);
                let _ = std::fs::write(&p, txt);
                // also save the frames NDI sends, as pictures next to the report
                let fades: HashMap<u32, f32> = HashMap::new();
                for f in &self.project.feeds {
                    let (w, h) = ((f.resolution[0] / 2) as usize, (f.resolution[1] / 2) as usize);
                    let mut px = crate::outputs::compose_bgra(f, w, h, &self.screen_bufs, &fades);
                    for c in px.chunks_exact_mut(4) {
                        c.swap(0, 2);
                    }
                    if let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, px) {
                        let _ = img.save(p.with_file_name(format!("ndi-frame-{}.png", f.id)));
                    }
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }


        self.commit_if_idle(ctx);
        self.screenshot_step(ctx);
        ctx.request_repaint();
    }
}
