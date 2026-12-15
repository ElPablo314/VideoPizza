//! A simple perspective camera and helpers to draw the stage with egui shapes.

use eframe::egui::{Color32, Pos2, Rect};

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-9);
    mul(a, 1.0 / l)
}

/// Rotate by Euler angles in degrees (roll z, then pitch x, then yaw y).
pub fn rotate(v: V3, deg: [f32; 3]) -> V3 {
    let (sx, cx) = deg[0].to_radians().sin_cos();
    let (sy, cy) = deg[1].to_radians().sin_cos();
    let (sz, cz) = deg[2].to_radians().sin_cos();
    let v = [v[0] * cz - v[1] * sz, v[0] * sz + v[1] * cz, v[2]];
    let v = [v[0], v[1] * cx - v[2] * sx, v[1] * sx + v[2] * cx];
    [v[0] * cy + v[2] * sy, v[1], -v[0] * sy + v[2] * cy]
}

#[derive(Clone, Copy)]
pub struct Cam {
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    pub target: V3,
    pub fov: f32,
}

impl Default for Cam {
    fn default() -> Self {
        Cam { yaw: -0.22, pitch: 0.2, dist: 25.0, target: [0.0, 3.0, -1.0], fov: 50.0 }
    }
}

pub const NEAR: f32 = 0.1;

pub struct View {
    pub eye: V3,
    pub r: V3,
    pub u: V3,
    pub f: V3,
    pub focal: f32,
    pub c: Pos2,
}

impl Cam {
    pub fn view(&self, rect: Rect) -> View {
        let eye = add(
            self.target,
            mul([self.pitch.cos() * self.yaw.sin(), self.pitch.sin(), self.pitch.cos() * self.yaw.cos()], self.dist),
        );
        let f = norm(sub(self.target, eye));
        let r = norm(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(r, f);
        let focal = rect.height() * 0.5 / (self.fov.to_radians() * 0.5).tan();
        View { eye, r, u, f, focal, c: rect.center() }
    }
}

impl View {
    /// World point to camera space (x right, y up, z forward).
    pub fn cam(&self, p: V3) -> V3 {
        let d = sub(p, self.eye);
        [dot(d, self.r), dot(d, self.u), dot(d, self.f)]
    }
    pub fn screen(&self, c: V3) -> Pos2 {
        Pos2::new(self.c.x + c[0] / c[2] * self.focal, self.c.y - c[1] / c[2] * self.focal)
    }
    pub fn project(&self, p: V3) -> Option<(Pos2, f32)> {
        let c = self.cam(p);
        if c[2] < NEAR {
            None
        } else {
            Some((self.screen(c), c[2]))
        }
    }
    /// The point on the floor (y = 0) seen at a screen position, if the floor is there.
    pub fn floor_point(&self, p: Pos2) -> Option<V3> {
        let dx = (p.x - self.c.x) / self.focal;
        let dy = -(p.y - self.c.y) / self.focal;
        let dir = norm(add(self.f, add(mul(self.r, dx), mul(self.u, dy))));
        if dir[1] >= -1e-4 {
            return None;
        }
        let t = -self.eye[1] / dir[1];
        Some(add(self.eye, mul(dir, t)))
    }

    /// A world-space segment clipped to the near plane, in screen space.
    pub fn segment(&self, a: V3, b: V3) -> Option<[Pos2; 2]> {
        let mut ca = self.cam(a);
        let mut cb = self.cam(b);
        if ca[2] < NEAR && cb[2] < NEAR {
            return None;
        }
        if ca[2] < NEAR {
            let t = (NEAR - ca[2]) / (cb[2] - ca[2]);
            ca = add(ca, mul(sub(cb, ca), t));
        } else if cb[2] < NEAR {
            let t = (NEAR - cb[2]) / (ca[2] - cb[2]);
            cb = add(cb, mul(sub(ca, cb), t));
        }
        Some([self.screen(ca), self.screen(cb)])
    }
}

pub fn col(c: [f32; 3], a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (c[0].clamp(0.0, 1.0) * 255.0) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0) as u8,
        (a.clamp(0.0, 1.0) * 255.0) as u8,
    )
}
