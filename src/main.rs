#![windows_subsystem = "windows"]

mod app;
mod audio;
mod chat;
mod control;
mod midi;
mod media;
mod icon;
mod displays;
mod outputs;
mod panels;
mod preview;
mod editors;
mod fields;
mod gpu;
mod hap;
mod live;
mod model;
mod ndi;
mod remote;
mod remote_edit;
mod remote_files;
mod render;
mod showmode;
mod stage_menu;
mod sysstats;
mod timeline;
mod tracks;
mod video;
mod view3d;
mod warp;

use std::path::PathBuf;

/// Ask the NVIDIA driver to run this program on the NVIDIA card on laptops with two graphics
/// chips (Optimus); exported from the program through gpu-exports.def.
#[no_mangle]
#[used]
pub static NvOptimusEnablement: u32 = 1;
/// The same for AMD switchable graphics.
#[no_mangle]
#[used]
pub static AmdPowerXpressRequestHighPerformance: u32 = 1;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<PathBuf> = None;
    let mut open: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--save-icon" && i + 1 < args.len() {
            // write the app icon (a .ico with every Windows size, or a 256 px PNG) and stop
            let out = &args[i + 1];
            if out.to_lowercase().ends_with(".ico") {
                if let Err(e) = std::fs::write(out, icon::pizza_ico()) {
                    eprintln!("icona non salvata: {e}");
                }
            } else if let Some(img) = image::RgbaImage::from_raw(256, 256, icon::pizza_rgba(256)) {
                let _ = img.save(out);
            }
            return Ok(());
        }
        if args[i] == "--save-demo" && i + 1 < args.len() {
            // write the example show (built-in pictures only, no files needed) and stop
            if let Ok(s) = serde_json::to_string_pretty(&model::Project::demo()) {
                let _ = std::fs::write(&args[i + 1], s);
            }
            return Ok(());
        }
        if args[i] == "--screenshot" && i + 1 < args.len() {
            screenshot = Some(PathBuf::from(&args[i + 1]));
            i += 2;
            continue;
        }
        if !args[i].starts_with("--") {
            open = Some(PathBuf::from(&args[i]));
        }
        i += 1;
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1600.0, 940.0])
        .with_min_inner_size([960.0, 600.0])
        .with_title("VideoPizza")
        .with_icon(std::sync::Arc::new(icon::window_icon()));
    if screenshot.is_none() && std::env::var("PALCO_NDI_TEST").is_err() {
        // always open as a window filling the whole screen area (F11: full screen)
        viewport = viewport.with_maximized(true);
    }
    if screenshot.is_some() || std::env::var("PALCO_NDI_TEST").is_ok() {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    #[allow(unused_mut)]
    // No waiting for each window's refresh: with the outputs as extra windows, every one would
    // wait for its own display in turn and the frame rate would halve with each output. The app
    // paces itself to the fastest display it shows on instead (App::pace_frame).
    let mut options = eframe::NativeOptions { viewport, run_and_return: false, vsync: false, ..Default::default() };

    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }

    eframe::run_native(
        "VideoPizza",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, screenshot, open)))),
    )
}

use eframe::egui;
