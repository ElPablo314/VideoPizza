//! The app icon, drawn in code: a pizza diavola (tomato, mozzarella, spicy salami and a few
//! chilli slices) seen from above, with one slice missing.

use eframe::egui;

fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(374761393) ^ b.wrapping_mul(668265263);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

/// Colour of the pizza at (x, y) in -1..1 (y down), or None outside it.
fn pizza_at(x: f32, y: f32) -> Option<[f32; 4]> {
    let r = (x * x + y * y).sqrt();
    if r > 0.96 {
        return None;
    }
    // the missing slice: a 45° wedge pointing to the upper right, with a little gap
    let ang = (-y).atan2(x).to_degrees(); // 0 = right, 90 = up
    if (10.0..55.0).contains(&ang) && r > 0.04 {
        return None;
    }
    // slice cuts (thin darker lines every 45°)
    let cut = {
        let a = (ang + 360.0 + 10.0) % 45.0;
        a.min(45.0 - a) < 0.9 && r > 0.1 && r < 0.84
    };
    // crust
    if r > 0.82 {
        let t = (r - 0.82) / 0.14;
        let base = [0.80, 0.52, 0.22];
        let k = 1.0 - 0.35 * t + 0.08 * (hash((x * 60.0) as i32 as u32, (y * 60.0) as i32 as u32) - 0.5);
        return Some([base[0] * k, base[1] * k, base[2] * k, 1.0]);
    }
    let mut c = [0.78, 0.16, 0.08]; // tomato
    // mozzarella patches
    let blob = ((x * 7.0).sin() * (y * 6.0).cos() + (x * 3.0 + y * 4.0).sin() * 0.7) * 0.5 + 0.5;
    if blob > 0.55 {
        let k = ((blob - 0.55) / 0.15).min(1.0);
        for (i, w) in [0.98, 0.90, 0.62].iter().enumerate() {
            c[i] += (w - c[i]) * k;
        }
    }
    // spicy salami rounds
    let salami: [(f32, f32); 9] = [(-0.45, -0.35), (-0.05, -0.62), (-0.6, 0.15), (-0.25, 0.05), (0.15, 0.35), (-0.3, 0.55), (0.45, 0.45), (0.55, 0.05), (0.08, -0.25)];
    for (sx, sy) in salami {
        let d = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
        if d < 0.17 {
            let edge = d > 0.145;
            c = if edge { [0.45, 0.06, 0.06] } else { [0.70, 0.10, 0.10] };
            // fat specks
            if !edge && hash(((x - sx) * 40.0 + 100.0) as u32, ((y - sy) * 40.0 + 100.0) as u32) > 0.86 {
                c = [0.93, 0.72, 0.65];
            }
        }
    }
    // chilli slices (green rings)
    let chilli: [(f32, f32); 4] = [(-0.62, -0.05), (0.32, 0.12), (-0.12, 0.42), (-0.25, -0.5)];
    for (sx, sy) in chilli {
        let d = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
        if (0.035..0.06).contains(&d) {
            c = [0.18, 0.55, 0.15];
        }
    }
    // oregano flecks
    if hash((x * 90.0 + 200.0) as u32, (y * 90.0 + 200.0) as u32) > 0.985 {
        c = [0.22, 0.30, 0.12];
    }
    if cut {
        for v in c.iter_mut() {
            *v *= 0.7;
        }
    }
    Some([c[0], c[1], c[2], 1.0])
}

/// RGBA pixels of the icon at `size`×`size`, smoothed by 4×4 supersampling.
pub fn pizza_rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let n = 4;
    for py in 0..size {
        for px in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..n {
                for sx in 0..n {
                    let x = ((px as f32 + (sx as f32 + 0.5) / n as f32) / size as f32) * 2.0 - 1.0;
                    let y = ((py as f32 + (sy as f32 + 0.5) / n as f32) / size as f32) * 2.0 - 1.0;
                    if let Some(c) = pizza_at(x, y) {
                        for k in 0..3 {
                            acc[k] += c[k];
                        }
                        acc[3] += 1.0;
                    }
                }
            }
            let cov = acc[3] / (n * n) as f32;
            if acc[3] > 0.0 {
                for k in 0..3 {
                    out.push(((acc[k] / acc[3]).clamp(0.0, 1.0) * 255.0) as u8);
                }
            } else {
                out.extend_from_slice(&[0, 0, 0]);
            }
            out.push((cov * 255.0) as u8);
        }
    }
    out
}

/// The pizza as a Windows icon file (.ico): 16 to 256 px, each size stored as a PNG.
/// assets/videopizza.ico is made with `videopizza --save-icon assets/videopizza.ico` and is
/// put inside VideoPizza.exe when it is built (build.rs), so Explorer shows it too.
pub fn pizza_ico() -> Vec<u8> {
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let pngs: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&s| {
            let mut buf = Vec::new();
            if let Some(img) = image::RgbaImage::from_raw(s, s, pizza_rgba(s)) {
                let _ = img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png);
            }
            buf
        })
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, png) in sizes.iter().zip(&pngs) {
        let d = if *s >= 256 { 0 } else { *s as u8 };
        out.extend_from_slice(&[d, d, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for png in &pngs {
        out.extend_from_slice(png);
    }
    out
}

pub fn window_icon() -> egui::IconData {
    let size = 128;
    egui::IconData { rgba: pizza_rgba(size), width: size, height: size }
}
