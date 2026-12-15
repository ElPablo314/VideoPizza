//! Output geometry of a region: keystone (perspective of four corners), warp (grid of
//! control points) and point correction (local pushes), all in virtual-output pixels.
//! The same mesh draws the region on screen and in the NDI / processor composition.

use crate::model::{Deform, Region};

/// Perspective map of the unit square onto the quad `q` (top-left, top-right, bottom-right, bottom-left).
pub fn quad_map(q: &[[f32; 2]; 4], u: f32, v: f32) -> [f32; 2] {
    let [x0, y0] = q[0];
    let [x1, y1] = q[1];
    let [x2, y2] = q[2];
    let [x3, y3] = q[3];
    let (dx1, dx2, dx3) = (x1 - x2, x3 - x2, x0 - x1 + x2 - x3);
    let (dy1, dy2, dy3) = (y1 - y2, y3 - y2, y0 - y1 + y2 - y3);
    let (a, b, c, d, e, f, g, h);
    if dx3.abs() < 1e-6 && dy3.abs() < 1e-6 {
        a = x1 - x0;
        b = x3 - x0;
        c = x0;
        d = y1 - y0;
        e = y3 - y0;
        f = y0;
        g = 0.0;
        h = 0.0;
    } else {
        let det = dx1 * dy2 - dx2 * dy1;
        if det.abs() < 1e-9 {
            // degenerate quad: fall back to bilinear
            let top = [x0 + (x1 - x0) * u, y0 + (y1 - y0) * u];
            let bot = [x3 + (x2 - x3) * u, y3 + (y2 - y3) * u];
            return [top[0] + (bot[0] - top[0]) * v, top[1] + (bot[1] - top[1]) * v];
        }
        g = (dx3 * dy2 - dx2 * dy3) / det;
        h = (dx1 * dy3 - dx3 * dy1) / det;
        a = x1 - x0 + g * x1;
        b = x3 - x0 + h * x3;
        c = x0;
        d = y1 - y0 + g * y1;
        e = y3 - y0 + h * y3;
        f = y0;
    }
    let w = (g * u + h * v + 1.0).max(1e-6);
    [(a * u + b * v + c) / w, (d * u + e * v + f) / w]
}

/// The four corners of the region on the output, keystone included.
pub fn corners(r: &Region) -> [[f32; 2]; 4] {
    let o = r.output;
    let mut q = [[o[0], o[1]], [o[0] + o[2], o[1]], [o[0] + o[2], o[1] + o[3]], [o[0], o[1] + o[3]]];
    if r.deform.keystone {
        for (i, c) in q.iter_mut().enumerate() {
            c[0] += r.deform.corners[i][0];
            c[1] += r.deform.corners[i][1];
        }
    }
    q
}

/// Warp displacement at (a, b): bilinear between the grid's control points.
fn warp_offset(d: &Deform, a: f32, b: f32) -> [f32; 2] {
    if !d.warp || d.cols < 2 || d.rows < 2 || d.grid.len() != d.cols * d.rows {
        return [0.0, 0.0];
    }
    let fx = (a.clamp(0.0, 1.0)) * (d.cols - 1) as f32;
    let fy = (b.clamp(0.0, 1.0)) * (d.rows - 1) as f32;
    let i = (fx.floor() as usize).min(d.cols - 2);
    let j = (fy.floor() as usize).min(d.rows - 2);
    let (tx, ty) = (fx - i as f32, fy - j as f32);
    let n = |ii: usize, jj: usize| d.grid[jj * d.cols + ii];
    let (p00, p10, p01, p11) = (n(i, j), n(i + 1, j), n(i, j + 1), n(i + 1, j + 1));
    let mut out = [0.0; 2];
    for k in 0..2 {
        let top = p00[k] + (p10[k] - p00[k]) * tx;
        let bot = p01[k] + (p11[k] - p01[k]) * tx;
        out[k] = top + (bot - top) * ty;
    }
    out
}

/// Point-correction displacement at (a, b).
fn points_offset(r: &Region, a: f32, b: f32) -> [f32; 2] {
    let d = &r.deform;
    if !d.points_on {
        return [0.0, 0.0];
    }
    let (w, h) = (r.output[2].abs().max(1.0), r.output[3].abs().max(1.0));
    let big = w.max(h);
    let mut out = [0.0; 2];
    for p in &d.points {
        let dx = (a - p.at[0]) * w;
        let dy = (b - p.at[1]) * h;
        let rad = (p.radius * big).max(1.0);
        let t = (dx * dx + dy * dy).sqrt() / rad;
        if t < 1.0 {
            let k = (1.0 - t * t) * (1.0 - t * t);
            out[0] += p.offset[0] * k;
            out[1] += p.offset[1] * k;
        }
    }
    out
}

/// Where the point (a, b) of the region (0..1 each) lands on the virtual output, in pixels.
pub fn deform_point(r: &Region, a: f32, b: f32) -> [f32; 2] {
    let q = corners(r);
    let mut p = quad_map(&q, a, b);
    let w = warp_offset(&r.deform, a, b);
    let pc = points_offset(r, a, b);
    p[0] += w[0] + pc[0];
    p[1] += w[1] + pc[1];
    p
}

/// Where the warp control point (i, j) sits on the output (keystone and its own offset included).
pub fn warp_node(r: &Region, i: usize, j: usize) -> [f32; 2] {
    let d = &r.deform;
    let a = i as f32 / (d.cols.max(2) - 1) as f32;
    let b = j as f32 / (d.rows.max(2) - 1) as f32;
    let mut p = quad_map(&corners(r), a, b);
    if let Some(o) = d.grid.get(j * d.cols + i) {
        p[0] += o[0];
        p[1] += o[1];
    }
    p
}

/// The texture coordinate shown at (a, b) of the region: input crop, rotation and mirroring.
pub fn region_uv(r: &Region, a: f32, b: f32) -> [f32; 2] {
    let (mut su, mut sv) = match r.rotation % 4 {
        1 => (b, 1.0 - a),
        2 => (1.0 - a, 1.0 - b),
        3 => (1.0 - b, a),
        _ => (a, b),
    };
    if r.flip_h {
        su = 1.0 - su;
    }
    if r.flip_v {
        sv = 1.0 - sv;
    }
    [r.input[0] + su * r.input[2], r.input[1] + sv * r.input[3]]
}

/// A grid mesh of the region: (n+1)² vertices row by row, each (output position, texture uv).
pub fn region_mesh(r: &Region) -> (usize, Vec<([f32; 2], [f32; 2])>) {
    let n = if r.deform.any() { 24 } else { 1 };
    let mut v = Vec::with_capacity((n + 1) * (n + 1));
    for j in 0..=n {
        for i in 0..=n {
            let a = i as f32 / n as f32;
            let b = j as f32 / n as f32;
            v.push((deform_point(r, a, b), region_uv(r, a, b)));
        }
    }
    (n, v)
}

/// The outline of the region on the output (after all corrections), as a closed polyline.
pub fn region_outline(r: &Region) -> Vec<[f32; 2]> {
    let n = if r.deform.any() { 24 } else { 1 };
    let mut pts = vec![];
    for i in 0..n {
        pts.push(deform_point(r, i as f32 / n as f32, 0.0));
    }
    for j in 0..n {
        pts.push(deform_point(r, 1.0, j as f32 / n as f32));
    }
    for i in (1..=n).rev() {
        pts.push(deform_point(r, i as f32 / n as f32, 1.0));
    }
    for j in (1..=n).rev() {
        pts.push(deform_point(r, 0.0, j as f32 / n as f32));
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Region;

    fn region() -> Region {
        Region::from_source(1, [1000, 500], 100.0, 50.0)
    }

    #[test]
    fn no_correction_is_the_plain_rectangle() {
        let r = region();
        assert_eq!(deform_point(&r, 0.0, 0.0), [100.0, 50.0]);
        let p = deform_point(&r, 1.0, 1.0);
        assert!((p[0] - 1100.0).abs() < 1e-3 && (p[1] - 550.0).abs() < 1e-3);
    }

    #[test]
    fn keystone_moves_the_corner_and_keeps_the_others() {
        let mut r = region();
        r.deform.keystone = true;
        r.deform.corners[1] = [-200.0, 40.0];
        let tr = deform_point(&r, 1.0, 0.0);
        assert!((tr[0] - 900.0).abs() < 1e-2 && (tr[1] - 90.0).abs() < 1e-2);
        let bl = deform_point(&r, 0.0, 1.0);
        assert!((bl[0] - 100.0).abs() < 1e-2 && (bl[1] - 550.0).abs() < 1e-2);
    }

    #[test]
    fn warp_node_moves_its_spot_only() {
        let mut r = region();
        r.deform.warp = true;
        r.deform.set_grid(3, 3);
        r.deform.grid[4] = [30.0, -20.0]; // centre node
        let c = deform_point(&r, 0.5, 0.5);
        assert!((c[0] - 630.0).abs() < 1e-2 && (c[1] - 280.0).abs() < 1e-2);
        assert_eq!(deform_point(&r, 0.0, 0.0), [100.0, 50.0]);
    }

    #[test]
    fn point_correction_fades_with_distance() {
        let mut r = region();
        r.deform.points_on = true;
        r.deform.points.push(PointFix { at: [0.5, 0.5], offset: [10.0, 0.0], radius: 0.1 });
        let at = deform_point(&r, 0.5, 0.5);
        assert!((at[0] - 610.0).abs() < 1e-2);
        let far = deform_point(&r, 0.9, 0.5);
        assert!((far[0] - 1000.0).abs() < 1e-2);
    }

    use crate::model::PointFix;
}
