//! "Chat with Claude": a window inside VideoPizza that talks to Claude Code. Each message runs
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

const GUIDE: &str = "You are the assistant inside VideoPizza, a media server for live video shows: \
a 3D stage with LED screens, projection surfaces and projectors; tracks with layers on a beat-based timeline; \
virtual outputs made of regions (mapping) sent to displays or over NDI. The person writing to you doesn't code: \
answer in the language they write in, short and simple, without technical jargon, in plain text (no markdown, \
headings or tables; at most **bold** for names). Act on VideoPizza only with the mcp__videopizza__* tools \
(you have no other tools). Before changing something, read the state you need (videopizza_status, list_screens, \
list_layers...). After visual changes you can take a screenshot to check. If a request is ambiguous, choose \
the most reasonable solution and say what you did. Every change can be undone with undo. \
You can see the computer's files with list_files (with no folder: Desktop, Videos, Downloads... and the drives; then \
the subfolders and the video, picture and sound files, also searching by name with recursive and filter) and load \
them with add_files (several files or a whole folder, one layer per file; layout sequence puts them one after \
another) or add_layer (one file). If you're only told a folder's name (e.g. \"the Concert folder on the desktop\") \
look for it yourself with list_files instead of asking for the path.";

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
            s.msgs.push(Msg { who: Who::Error, text: "Stopped.".into() });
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
            self.push(Who::Error, "Claude Code isn't installed on this computer. Install it from claude.com/code, sign in once from a terminal (command: claude), then try again.");
            return;
        };
        let dir = match std::env::var_os("APPDATA") {
            Some(a) => std::path::PathBuf::from(a).join("VideoPizza").join("chat"),
            None => std::env::temp_dir().join("videopizza-chat"),
        };
        let _ = std::fs::create_dir_all(&dir);
        let mcp_exe = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("videopizza-mcp.exe"))).filter(|p| p.is_file());
        let Some(mcp_exe) = mcp_exe else {
            self.push(Who::Error, "videopizza-mcp.exe is missing beside VideoPizza.exe: put it back in the same folder.");
            return;
        };
        let cfg = dir.join("mcp.json");
        let guide = dir.join("guide.txt");
        let mut g = GUIDE.to_string();
        if show_mode {
            g.push_str(" RIGHT NOW VideoPizza is in Show mode: you can only read (status, lists, screenshots); every change is refused, so explain that to change something Show mode must be turned off.");
        }
        let ok = std::fs::write(&cfg, json!({ "mcpServers": { "videopizza": { "command": mcp_exe.to_string_lossy(), "args": [] } } }).to_string()).is_ok()
            && std::fs::write(&guide, g).is_ok();
        if !ok {
            self.push(Who::Error, "Can't prepare the chat files in the data folder.");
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
                self.push(Who::Error, format!("Claude Code doesn't start: {e}"));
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
                            let _ = writeln!(f, "{}: {t}", match who { Who::You => "YOU", Who::Claude => "CLAUDE", Who::Tool => "TOOL", Who::Error => "ERROR" });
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
                                    add(Who::Error, format!("Couldn't connect to VideoPizza ({vp})."));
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
                                        add(Who::Tool, format!("  ↳ refused: {}", t.chars().take(160).collect::<String>()));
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
                                    let hint = if t.to_lowercase().contains("limit") { "  (Claude usage limit reached: try again after the time shown)" } else { "" };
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
                        let _ = writeln!(f, "END: code {code:?}, result {got_result}\nSTDERR: {}", errs.lock().map(|e| e.clone()).unwrap_or_default());
                    }
                }
                if let Ok(mut s) = shared.lock() {
                    s.child = None;
                    if s.busy && !got_result {
                        let e = errs.lock().map(|e| e.trim().to_string()).unwrap_or_default();
                        let hint = if e.to_lowercase().contains("login") || e.to_lowercase().contains("auth") {
                            " Open a terminal, type claude and sign in, then try again."
                        } else {
                            ""
                        };
                        let tail: String = e.chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect();
                        s.msgs.push(Msg {
                            who: Who::Error,
                            text: if tail.is_empty() { format!("Claude Code closed without answering ({code:?}).{hint}") } else { format!("Claude Code: {tail}{hint}") },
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
    /// Help › Chat with Claude: a movable, lockable window.
    pub fn chat_window(&mut self, ctx: &egui::Context) {
        if !self.chat.open {
            return;
        }
        let wid = egui::Id::new("chat_window");
        let free = ctx.available_rect();
        let mut open = true;
        let w = egui::Window::new(RichText::new("Chat with Claude").strong().size(12.0))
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
                        ui.label(RichText::new("Write what you want to do in VideoPizza: Claude does it for you with the program's commands. Examples:").weak());
                        for ex in ["Make an LED screen to the right of the centre LED", "Put the Chevron layer on the side screens only", "Make a virtual output with all the LED screens", "Add a “Finale” section at bar 13"] {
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
                            ui.label(RichText::new("Claude is working…").weak());
                        });
                    }
                });
            ui.separator();
            if show_mode {
                ui.label(RichText::new("Show mode: Claude can only read, not change.").small().color(Color32::from_rgb(255, 170, 70)));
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
                        egui::TextEdit::multiline(&mut self.chat.input).hint_text("Write to Claude…  (Enter to send, Shift+Enter for a new line)").desired_rows(2).desired_width(f32::INFINITY),
                    )
                })
                .inner;
            let enter = te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
            ui.horizontal(|ui| {
                if busy {
                    if ui.button("■ Stop").clicked() {
                        self.chat.stop();
                    }
                } else if ui.add_enabled(!self.chat.input.trim().is_empty(), egui::Button::new("Send")).clicked() || enter {
                    send = Some(std::mem::take(&mut self.chat.input));
                }
                if ui.button("New chat").on_hover_text("Start over: Claude forgets the conversation").clicked() {
                    self.chat.reset();
                }
                ui.label(RichText::new("uses your Claude Code").small().weak());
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
