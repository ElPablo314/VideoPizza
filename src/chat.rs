//! "Chat con Claude": a window inside VideoPizza that talks to Claude Code. Each message runs
//! Claude Code in the background (`claude -p`, no window), connected only to VideoPizza's own
//! MCP server (videopizza-mcp.exe) and with no other tools, so it can drive the show, browse
//! the computer's folders and load media files (list_files, add_files), but can't change or
//! delete files or run commands. The conversation continues with `--resume`.

use crate::app::App;
use eframe::egui;
use egui::{Color32, RichText};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Clone, PartialEq)]
pub enum Who {
    You,
    Claude,
    Tool,
    Error,
}

#[derive(Clone)]
pub struct Msg {
    pub who: Who,
    pub text: String,
}

#[derive(Default)]
pub struct Shared {
    pub msgs: Vec<Msg>,
    pub busy: bool,
    pub session: Option<String>,
    child: Option<Child>,
}

#[derive(Default)]
pub struct Chat {
    pub open: bool,
    pub input: String,
    pub shared: Arc<Mutex<Shared>>,
}

/// Where Claude Code is installed (native installer, PATH, or npm).
pub fn find_claude() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("VIDEOPIZZA_CLAUDE").map(std::path::PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let mut c: Vec<std::path::PathBuf> = vec![];
    if let Some(h) = std::env::var_os("USERPROFILE") {
        c.push(std::path::PathBuf::from(&h).join(".local").join("bin").join("claude.exe"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            c.push(d.join("claude.exe"));
            c.push(d.join("claude.cmd"));
        }
    }
    if let Some(a) = std::env::var_os("APPDATA") {
        c.push(std::path::PathBuf::from(a).join("npm").join("claude.cmd"));
    }
    c.into_iter().find(|p| p.is_file())
}

fn short(v: &Value, n: usize) -> String {
    let s = v.to_string();
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>())
    } else {
        s
    }
}

const GUIDE: &str = "Sei l'assistente dentro VideoPizza, un media server per spettacoli video dal vivo: \
palco 3D con schermi LED, superfici di proiezione e proiettori; tracce con layer su una timeline a battiti; \
uscite virtuali con regioni (mappatura) mandate ai display o in NDI. Chi ti scrive non programma: rispondi in \
italiano, breve e semplice, senza gergo tecnico, in testo semplice (niente markdown, titoli o tabelle; \
al massimo **grassetto** per i nomi). Agisci su VideoPizza solo con gli strumenti mcp__videopizza__* \
(non hai altri strumenti). Prima di cambiare qualcosa leggi lo stato che ti serve (videopizza_status, list_screens, \
list_layers...). Dopo modifiche visive puoi fare uno screenshot per controllare. Se una richiesta è ambigua scegli \
la soluzione più ragionevole e dì cosa hai fatto. Ogni modifica si può annullare con undo. \
Puoi vedere i file del computer con list_files (senza cartella: Desktop, Video, Download... e i dischi; poi le \
sottocartelle e i file video, immagine e audio, anche cercando per nome con recursive e filter) e caricarli con \
add_files (più file o una cartella intera, un layer per file; layout sequence per metterli uno dopo l'altro) o \
add_layer (un file). Se ti dicono solo il nome di una cartella (es. \"la cartella Concerto sul desktop\") cercala \
tu con list_files invece di chiedere il percorso.";

impl Chat {
    pub fn push(&self, who: Who, text: impl Into<String>) {
        if let Ok(mut s) = self.shared.lock() {
            s.msgs.push(Msg { who, text: text.into() });
        }
    }

    pub fn busy(&self) -> bool {
        self.shared.lock().map(|s| s.busy).unwrap_or(false)
    }

    pub fn stop(&self) {
        if let Ok(mut s) = self.shared.lock() {
            if let Some(mut c) = s.child.take() {
                let _ = c.kill();
            }
            s.busy = false;
            s.msgs.push(Msg { who: Who::Error, text: "Fermato.".into() });
        }
    }

    pub fn reset(&self) {
        self.stop();
        if let Ok(mut s) = self.shared.lock() {
            s.msgs.clear();
            s.session = None;
        }
    }

    /// Send one message: Claude Code runs in the background and its answer arrives in `shared`.
    pub fn send(&self, text: String, show_mode: bool, ctx: egui::Context) {
        let text = text.trim().to_string();
        if text.is_empty() || self.busy() {
            return;
        }
        self.push(Who::You, text.clone());
        let Some(claude) = find_claude() else {
            self.push(Who::Error, "Claude Code non è installato su questo computer. Installalo da claude.com/code, fai l'accesso una volta da un terminale (comando: claude), poi riprova.");
            return;
        };
        let dir = match std::env::var_os("APPDATA") {
            Some(a) => std::path::PathBuf::from(a).join("VideoPizza").join("chat"),
            None => std::env::temp_dir().join("videopizza-chat"),
        };
        let _ = std::fs::create_dir_all(&dir);
        let mcp_exe = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("videopizza-mcp.exe"))).filter(|p| p.is_file());
        let Some(mcp_exe) = mcp_exe else {
            self.push(Who::Error, "Manca videopizza-mcp.exe accanto a VideoPizza.exe: rimettilo nella stessa cartella.");
            return;
        };
        let cfg = dir.join("mcp.json");
        let guide = dir.join("guida.txt");
        let mut g = GUIDE.to_string();
        if show_mode {
            g.push_str(" ADESSO VideoPizza è in Show mode: puoi solo leggere (stato, elenchi, screenshot); ogni modifica viene rifiutata, quindi spiega che per cambiare qualcosa bisogna uscire dallo Show mode.");
        }
        let ok = std::fs::write(&cfg, json!({ "mcpServers": { "videopizza": { "command": mcp_exe.to_string_lossy(), "args": [] } } }).to_string()).is_ok()
            && std::fs::write(&guide, g).is_ok();
        if !ok {
            self.push(Who::Error, "Non riesco a preparare i file della chat nella cartella dei dati.");
            return;
        }
        let session = self.shared.lock().ok().and_then(|s| s.session.clone());
        let mut cmd = Command::new(&claude);
        cmd.arg("-p")
            .args(["--output-format", "stream-json", "--verbose"])
            .arg("--mcp-config")
            .arg(&cfg)
            .arg("--strict-mcp-config")
            .args(["--tools", ""])
            .args(["--allowedTools", "mcp__videopizza"])
            .arg("--append-system-prompt-file")
            .arg(&guide)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(s) = &session {
            cmd.args(["--resume", s]);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // no console window
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.push(Who::Error, format!("Claude Code non parte: {e}"));
                return;
            }
        };
        if let Some(mut si) = child.stdin.take() {
            let _ = si.write_all(text.as_bytes());
        }
        let out = child.stdout.take();
        let err = child.stderr.take();
        if let Ok(mut s) = self.shared.lock() {
            s.busy = true;
            s.child = Some(child);
        }
        let shared = self.shared.clone();
        let errs = Arc::new(Mutex::new(String::new()));
        if let Some(e) = err {
            let errs = errs.clone();
            std::thread::spawn(move || {
                for l in BufReader::new(e).lines().map_while(Result::ok) {
                    if let Ok(mut s) = errs.lock() {
                        s.push_str(&l);
                        s.push('\n');
                    }
                }
            });
        }
        std::thread::Builder::new()
            .name("chat".into())
            .spawn(move || {
                let mut got_result = false;
                let log = std::env::var_os("PALCO_CHAT").map(|_| dir.join("transcript.txt"));
                let add = |who: Who, t: String| {
                    if let Some(l) = &log {
                        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(l) {
                            let _ = writeln!(f, "{}: {t}", match who { Who::You => "TU", Who::Claude => "CLAUDE", Who::Tool => "STRUMENTO", Who::Error => "ERRORE" });
                        }
                    }
                    if let Ok(mut s) = shared.lock() {
                        s.msgs.push(Msg { who, text: t });
                    }
                    ctx.request_repaint();
                };
                if let Some(o) = out {
                    for line in BufReader::new(o).lines().map_while(Result::ok) {
                        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                        if let Some(id) = v.get("session_id").and_then(|s| s.as_str()) {
                            if let Ok(mut s) = shared.lock() {
                                s.session = Some(id.to_string());
                            }
                        }
                        match v.get("type").and_then(|t| t.as_str()) {
                            Some("system") if v.get("subtype").and_then(|s| s.as_str()) == Some("init") => {
                                let vp = v.get("mcp_servers").and_then(|m| m.as_array()).and_then(|a| a.iter().find(|s| s["name"] == "videopizza")).and_then(|s| s["status"].as_str()).unwrap_or("");
                                if vp != "connected" && !vp.is_empty() {
                                    add(Who::Error, format!("Collegamento a VideoPizza non riuscito ({vp})."));
                                }
                            }
                            Some("assistant") => {
                                for c in v["message"]["content"].as_array().cloned().unwrap_or_default() {
                                    match c["type"].as_str() {
                                        Some("text") => {
                                            let t = c["text"].as_str().unwrap_or("").trim().to_string();
                                            if !t.is_empty() {
                                                add(Who::Claude, t);
                                            }
                                        }
                                        Some("tool_use") => {
                                            let name = c["name"].as_str().unwrap_or("?").trim_start_matches("mcp__videopizza__").to_string();
                                            let input = if c["input"].as_object().map(|m| m.is_empty()).unwrap_or(true) { String::new() } else { format!(" {}", short(&c["input"], 120)) };
                                            add(Who::Tool, format!("{name}{input}"));
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            Some("user") => {
                                for c in v["message"]["content"].as_array().cloned().unwrap_or_default() {
                                    if c["type"] == "tool_result" && c["is_error"].as_bool() == Some(true) {
                                        let t = match &c["content"] {
                                            Value::String(s) => s.clone(),
                                            Value::Array(a) => a.iter().filter_map(|x| x["text"].as_str()).collect::<Vec<_>>().join(" "),
                                            x => x.to_string(),
                                        };
                                        add(Who::Tool, format!("  ↳ rifiutato: {}", t.chars().take(160).collect::<String>()));
                                    }
                                }
                            }
                            Some("result") => {
                                got_result = true;
                                if v["is_error"].as_bool() == Some(true) {
                                    let t = v["result"].as_str().map(|s| s.to_string()).unwrap_or_else(|| v["subtype"].to_string());
                                    // the same text may already have arrived as Claude's message: show it once, as an error
                                    if let Ok(mut s) = shared.lock() {
                                        if s.msgs.last().is_some_and(|m| m.who == Who::Claude && m.text.trim() == t.trim()) {
                                            s.msgs.pop();
                                        }
                                    }
                                    let hint = if t.to_lowercase().contains("limit") { "  (limite di utilizzo di Claude raggiunto: riprova dopo l'orario indicato)" } else { "" };
                                    add(Who::Error, format!("{t}{hint}"));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                let child = shared.lock().ok().and_then(|mut s| s.child.take());
                let code = child.and_then(|mut c| c.wait().ok()).map(|s| s.code());
                if let Some(l) = &log {
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(l) {
                        let _ = writeln!(f, "FINE: codice {code:?}, risultato {got_result}\nSTDERR: {}", errs.lock().map(|e| e.clone()).unwrap_or_default());
                    }
                }
                if let Ok(mut s) = shared.lock() {
                    s.child = None;
                    if s.busy && !got_result {
                        let e = errs.lock().map(|e| e.trim().to_string()).unwrap_or_default();
                        let hint = if e.to_lowercase().contains("login") || e.to_lowercase().contains("auth") {
                            " Apri un terminale, scrivi claude e fai l'accesso, poi riprova."
                        } else {
                            ""
                        };
                        let tail: String = e.chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect();
                        s.msgs.push(Msg {
                            who: Who::Error,
                            text: if tail.is_empty() { format!("Claude Code si è chiuso senza rispondere ({code:?}).{hint}") } else { format!("Claude Code: {tail}{hint}") },
                        });
                    }
                    s.busy = false;
                }
                ctx.request_repaint();
            })
            .ok();
    }
}

/// Tallest the typing box gets (about 4 lines); longer messages scroll inside it.
const INPUT_MAX_H: f32 = 78.0;

/// Claude's text with **bold** shown highlighted (and no asterisks or backticks).
fn rich(text: &str, ui: &egui::Ui) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let clean = text.replace('`', "");
    for (i, part) in clean.split("**").enumerate() {
        let bold = i % 2 == 1;
        let colour = if bold { Color32::from_rgb(255, 205, 140) } else { Color32::from_gray(225) };
        job.append(part, 0.0, egui::TextFormat::simple(font.clone(), colour));
    }
    job
}

impl App {
    /// Aiuto › Chat con Claude: a movable, lockable window.
    pub fn chat_window(&mut self, ctx: &egui::Context) {
        if !self.chat.open {
            return;
        }
        let wid = egui::Id::new("chat_window");
        let free = ctx.available_rect();
        let mut open = true;
        let w = egui::Window::new(RichText::new("Chat con Claude").strong().size(12.0))
            .id(wid)
            .open(&mut open)
            .default_pos(egui::pos2(free.left() + 12.0, free.top() + 60.0))
            .default_size(egui::vec2(420.0, 460.0))
            .min_width(300.0)
            .min_height(220.0)
            .max_height((free.height() - 40.0).max(260.0))
            .resizable(true);
        let w = self.panels.place(wid, w);
        let show_mode = self.show.is_some();
        let mut send: Option<String> = None;
        if let Some(r) = w.show(ctx, |ui| {
            let (msgs, busy) = self.chat.shared.lock().map(|s| (s.msgs.clone(), s.busy)).unwrap_or_default();
            // room kept under the messages: separator, Show mode line, the input box at its
            // tallest and the buttons, so the window never grows with what is typed
            let bottom_h = INPUT_MAX_H + 48.0 + if show_mode { 20.0 } else { 0.0 };
            let msgs_h = (ui.available_height() - bottom_h).max(60.0);
            egui::ScrollArea::vertical()
                .id_salt("chat_scroll")
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .min_scrolled_height(msgs_h)
                .max_height(msgs_h)
                .show(ui, |ui| {
                    if msgs.is_empty() {
                        ui.label(RichText::new("Scrivi cosa vuoi fare in VideoPizza: Claude lo fa per te usando i comandi del programma. Esempi:").weak());
                        for ex in ["Crea uno schermo LED a destra del LED centrale", "Metti il layer Chevron solo sugli schermi laterali", "Crea un'uscita virtuale con tutti gli schermi LED", "Aggiungi una sezione «Finale» alla battuta 13"] {
                            if ui.small_button(ex).clicked() {
                                send = Some(ex.to_string());
                            }
                        }
                    }
                    for m in &msgs {
                        match m.who {
                            Who::You => {
                                ui.add_space(4.0);
                                egui::Frame::NONE.fill(Color32::from_rgb(70, 52, 30)).corner_radius(6.0).inner_margin(6.0).show(ui, |ui| {
                                    ui.add(egui::Label::new(RichText::new(&m.text).color(Color32::from_rgb(255, 225, 190))).wrap().selectable(true));
                                });
                            }
                            Who::Claude => {
                                ui.add_space(2.0);
                                ui.add(egui::Label::new(rich(&m.text, ui)).wrap().selectable(true));
                            }
                            Who::Tool => {
                                ui.add(egui::Label::new(RichText::new(format!("⚙ {}", m.text)).small().color(Color32::from_gray(120))).wrap());
                            }
                            Who::Error => {
                                ui.add(egui::Label::new(RichText::new(&m.text).color(Color32::from_rgb(240, 120, 100))).wrap().selectable(true));
                            }
                        }
                    }
                    if busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Claude sta lavorando…").weak());
                        });
                    }
                });
            ui.separator();
            if show_mode {
                ui.label(RichText::new("Show mode: Claude può solo leggere, non cambiare.").small().color(Color32::from_rgb(255, 170, 70)));
            }
            // a long message scrolls inside its box instead of making the window taller
            let te = egui::ScrollArea::vertical()
                .id_salt("chat_input_scroll")
                .max_height(INPUT_MAX_H)
                .stick_to_bottom(true)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add_enabled(
                        !busy,
                        egui::TextEdit::multiline(&mut self.chat.input).hint_text("Scrivi a Claude…  (Invio per mandare, Maiusc+Invio per andare a capo)").desired_rows(2).desired_width(f32::INFINITY),
                    )
                })
                .inner;
            let enter = te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
            ui.horizontal(|ui| {
                if busy {
                    if ui.button("■ Ferma").clicked() {
                        self.chat.stop();
                    }
                } else if ui.add_enabled(!self.chat.input.trim().is_empty(), egui::Button::new("Invia")).clicked() || enter {
                    send = Some(std::mem::take(&mut self.chat.input));
                }
                if ui.button("Nuova chat").on_hover_text("Ricomincia da capo: Claude dimentica la conversazione").clicked() {
                    self.chat.reset();
                }
                ui.label(RichText::new("usa il tuo Claude Code").small().weak());
            });
        }) {
            self.panels.track(ctx, wid, r.response.rect);
            self.panels.lock_button(ctx, wid, r.response.rect, true);
        }
        if let Some(t) = send {
            self.chat.send(t.trim_end_matches('\n').to_string(), show_mode, ctx.clone());
        }
        if !open {
            self.chat.open = false;
        }
    }
}
