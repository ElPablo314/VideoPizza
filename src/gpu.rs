//! Drawing on the graphics card (OpenGL): every screen's picture is built layer by layer
//! with small shader programs, the same math as the processor compositor in render.rs
//! (which stays as the fallback). Projector outputs are traced on the card too.
//! Pictures stay on the card and are shown by egui directly; they are read back to the
//! processor only for NDI.

use crate::model::*;
use crate::render::{Engine, FrameCtx, Px, Src, CLIPS};
use eframe::glow::{self, HasContext};
use std::collections::HashMap;
use std::sync::Arc;

const VERT: &str = r#"#version 330 core
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

/// Video frames arrive as NV12 (brightness plane + half-size colour plane): turned into RGB here.
const YUV_FRAG: &str = r#"#version 330 core
out vec4 o;
uniform sampler2D u_y;
uniform sampler2D u_uv;
uniform vec2 u_size;
uniform int u_709;
uniform int u_mode; // 0 NV12, 1 RGB texture (HAP), 2 scaled YCoCg (HAP Q)
void main() {
    vec2 t = gl_FragCoord.xy / u_size;
    if (u_mode == 1) { o = vec4(texture(u_y, t).rgb, 1.0); return; }
    if (u_mode == 2) {
        vec4 c = texture(u_y, t);
        float scale = c.z * (255.0 / 8.0) + 1.0;
        float co = (c.x - 0.5 * 256.0 / 255.0) / scale;
        float cg = (c.y - 0.5 * 256.0 / 255.0) / scale;
        o = vec4(clamp(vec3(c.w + co - cg, c.w + cg, c.w - co - cg), 0.0, 1.0), 1.0);
        return;
    }
    float y = (texture(u_y, t).r * 255.0 - 16.0) / 219.0;
    vec2 c = (texture(u_uv, t).rg * 255.0 - 128.0) / 224.0;
    vec3 rgb = u_709 == 1
        ? vec3(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y, y + 1.8556 * c.x)
        : vec3(y + 1.402 * c.y, y - 0.344136 * c.x - 0.714136 * c.y, y + 1.772 * c.x);
    o = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}
"#;

/// One shader for every module type: kind picks the module, blend the blend mode.
const LAYER_FRAG: &str = r#"#version 330 core
out vec4 o;
uniform sampler2D u_dst;
uniform sampler2D u_media;
uniform sampler2D u_media2;
uniform sampler2D u_logo;
uniform vec2 u_size;
uniform int u_kind;
uniform int u_blend;
uniform float u_bright;
uniform vec4 u_tint;
uniform float u_opacity;
uniform vec4 u_span;
uniform float u_span_aspect;
uniform float u_p[16];
uniform vec4 u_c1;
uniform vec4 u_c2;
uniform float u_level;
uniform vec2 u_res;
uniform int u_mkind;
uniform int u_clip;
uniform float u_ct;
uniform float u_prog;
uniform int u_mkind2;
uniform int u_clip2;
uniform float u_ct2;
uniform float u_prog2;
uniform float u_tmix;
uniform float u_ma;
uniform vec2 u_cwh;
uniform vec2 u_pos;
uniform vec2 u_sxy;
uniform float u_rot;
uniform vec4 u_crop;
uniform float u_soft;
uniform float u_frame;
uniform float u_master;

const float TAU = 6.28318530718;

vec3 hsv(float h, float s, float v) {
    h = fract(h) * 6.0;
    float i = floor(h);
    float f = h - i;
    float p = v * (1.0 - s);
    float q = v * (1.0 - s * f);
    float t = v * (1.0 - s * (1.0 - f));
    int k = int(i);
    if (k == 0) return vec3(v, t, p);
    if (k == 1) return vec3(q, v, p);
    if (k == 2) return vec3(p, v, t);
    if (k == 3) return vec3(p, q, v);
    if (k == 4) return vec3(t, p, v);
    return vec3(v, p, q);
}
float luma(vec3 c) { return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b; }
float hash(uint x, uint y, uint z) {
    uint h = (x * 374761393u) ^ (y * 668265263u) ^ (z * 2147483647u);
    h = (h ^ (h >> 13u)) * 1274126177u;
    h ^= h >> 16u;
    return float(h & 0xffffffu) / 16777216.0;
}
float rem1(float x) { return x - floor(x); }

vec4 clip_sample(int clip, float u, float v, float t, float aspect) {
    float x = (u - 0.5) * aspect;
    float y = v - 0.5;
    vec3 c;
    if (clip == 1) {
        float i = floor(rem1(u + t * 0.08) * 8.0);
        c = hsv(i / 8.0 + 0.02, 0.85, 1.0) * (0.75 + 0.25 * sin(v * 3.14159));
    } else if (clip == 2) {
        float d = sqrt(x * x + y * y);
        float r = 0.5 + 0.5 * sin(d * 40.0 - t * 6.0);
        c = mix(vec3(0.25, 0.05, 0.45), vec3(1.0, 0.55, 0.1), r);
    } else if (clip == 3) {
        float w = sin(u * 12.0 + t * 2.0) * 0.08 + sin(u * 5.0 - t * 1.3) * 0.05;
        float dist = abs(y - w);
        float line = 1.0 - smoothstep(0.0, 0.03, dist);
        float glow = 1.0 - smoothstep(0.0, 0.25, dist);
        c = vec3(0.02 + 0.3 * line, 0.08 + 0.5 * glow + 0.4 * line, 0.25 + 0.5 * glow + 0.3 * line);
    } else if (clip == 4) {
        float progress = clamp(t / 10.0, 0.0, 1.0);
        float ang = rem1(atan(x, -y) / TAU);
        float d = sqrt(x * x + y * y);
        bool inside = d < 0.4;
        bool ring = abs(d - 0.4) < 0.012;
        bool tick = (fract(ang * 10.0) < 0.01) && d > 0.34 && d < 0.4;
        if (ring || tick || d < 0.02) c = vec3(0.95);
        else if (inside && ang < progress) c = vec3(0.05, 0.45, 0.5);
        else if (inside) c = vec3(0.06, 0.08, 0.1);
        else c = vec3(0.02, 0.02, 0.03);
    } else {
        float px = x * 4.0;
        float py = y * 4.0;
        float s = sin(px + t) + sin(py * 1.3 - t * 1.2) + sin((px + py) * 0.7 + t * 0.8) + sin(sqrt(px * px + py * py) * 1.5 - t);
        c = hsv(s / 8.0 + t * 0.05, 0.8, 0.9);
    }
    return vec4(c, 1.0);
}

vec4 media(int kind, int clip, float t, float prog, sampler2D tex, float u, float v) {
    if (kind == 0) return clip_sample(clip, u, v, t, u_ma);
    if (kind == 1) return texture(tex, vec2(u, v));
    if (kind == 2) {
        if (v >= 0.46 && v < 0.54 && u >= 0.1 && u < 0.9) {
            return (u - 0.1) / 0.8 <= prog ? vec4(0.95, 0.6, 0.2, 1.0) : vec4(0.25, 0.25, 0.28, 1.0);
        }
        return vec4(0.06, 0.06, 0.08, 1.0);
    }
    if (kind == 3) {
        float c = ((int(u * 16.0) + int(v * 9.0)) & 1) == 0 ? 0.4 : 0.15;
        return vec4(c, 0.0, c, 1.0);
    }
    return vec4(0.0);
}

float sep(int m, float d, float s) {
    if (m == 8) return 1.0 - (1.0 - d) * (1.0 - s);
    if (m == 9) return d < 0.5 ? 2.0 * d * s : 1.0 - 2.0 * (1.0 - d) * (1.0 - s);
    if (m == 10) return s < 0.5 ? 2.0 * d * s : 1.0 - 2.0 * (1.0 - d) * (1.0 - s);
    if (m == 11) return (1.0 - 2.0 * s) * d * d + 2.0 * s * d;
    if (m == 12) return s <= 0.0 ? 0.0 : 1.0 - min((1.0 - d) / s, 1.0);
    if (m == 13) return min(d, s);
    if (m == 14) return max(d, s);
    if (m == 15) return abs(d - s);
    if (m == 16) return d + s - 2.0 * d * s;
    if (m == 17) return s >= 1.0 ? 1.0 : min(d / (1.0 - s), 1.0);
    return d + s >= 1.0 ? 1.0 : 0.0;
}

vec4 blend(int m, vec4 dst, vec4 src, float b) {
    float a = clamp(src.a, 0.0, 1.0);
    vec3 s = src.rgb;
    vec3 d = dst.rgb;
    vec3 r = d;
    if (m == 0) r = mix(d, s * b, a);
    else if (m == 1) r = mix(d, s, a * b);
    else if (m == 2) r = d + s * a * b;
    else if (m == 3) r = d * s * b;
    else if (m == 4) r = mix(d, d * (luma(s) * a), b);
    else if (m == 5) r = d * mix(vec3(1.0), s, a * b);
    else if (m == 6) r = d * mix(vec3(1.0), s * b, a);
    else if (m == 7) r = s * b + d * (1.0 - a * b);
    else if (m >= 8 && m <= 18) r = mix(d, vec3(sep(m, d.r, s.r), sep(m, d.g, s.g), sep(m, d.b, s.b)), a * b);
    else if (m == 19) r = mix(d, s * b, a * b);
    else if (m == 20) r = mix(d, s, luma(s) * a * b);
    else if (m == 21) r = mix(d, s, (1.0 - luma(s)) * a * b);
    return vec4(clamp(r, 0.0, 1.0), 1.0);
}

vec4 gen(float u, float v) {
    float aspect = u_size.x / u_size.y;
    float px = (u - 0.5) * aspect;
    float py = v - 0.5;
    if (u_kind == 1) return vec4(1.0);
    if (u_kind == 3) return vec4(vec3(u_level), 1.0);
    if (u_kind == 2) {
        float qx = (px - u_p[1] * aspect) / u_p[6];
        float qy = (py + u_p[2]) / u_p[7];
        float g;
        if (u_p[0] < 0.5) g = (qx * u_p[11] + qy * u_p[10]) / u_p[3] + 0.5;
        else g = (sqrt(qx * qx + qy * qy) - u_p[5]) / max(u_p[3] * 0.5 - u_p[5], 1e-3);
        g = clamp(g, 0.0, 1.0);
        if (abs(u_p[8] - 1.0) > 1e-4) g = pow(g, u_p[8]);
        if (u_p[9] > 0.5) g = g * g * (3.0 - 2.0 * g);
        return mix(u_c1, u_c2, g);
    }
    if (u_kind == 6) {
        float rx = px * u_p[7] - py * u_p[6];
        float ry = px * u_p[6] + py * u_p[7];
        float along = rx * u_p[9] + ry * u_p[8];
        float across = -rx * u_p[8] + ry * u_p[9];
        float ph = rem1((along + abs(across)) / u_p[3] - u_p[1]);
        float on = ph < u_p[4] ? u_p[0] : 0.0;
        return vec4(vec3(on), 1.0);
    }
    if (u_kind == 5) {
        vec3 c = hsv(u * 0.8 + 0.55, 0.35, 0.22 + 0.1 * (1.0 - v));
        float rx = u * u_res.x;
        float ry = v * u_res.y;
        float cp = u_res.x / u_size.x;
        if (u_p[3] > 0.5) {
            float sg = u_p[5];
            if (sg > 0.0) {
                float mx = mod(rx, sg), my = mod(ry, sg);
                if (mx < cp * 0.9 || sg - mx < cp * 0.1 || my < cp * 0.9 || sg - my < cp * 0.1) c = vec3(0.35, 0.35, 0.38);
            }
            float gg = u_p[4];
            if (gg > 0.0) {
                float mx = mod(rx, gg), my = mod(ry, gg);
                if (mx < cp * 0.9 || gg - mx < cp * 0.1 || my < cp * 0.9 || gg - my < cp * 0.1) c = vec3(0.85);
            }
        }
        float thick = 1.2 / u_size.y;
        if (abs(v - u) < thick * aspect || abs(v - (1.0 - u)) < thick * aspect) c = vec3(0.9, 0.9, 0.2);
        if (u_p[0] > 0.5) {
            float d = sqrt(px * px + py * py);
            if (abs(d - u_p[1] * 0.5) < thick * 1.5) c = vec3(1.0);
        }
        if (u_p[6] > 0.5) {
            // the VideoPizza logo in the middle (same size as render::LOGO_SIZE)
            vec2 q = vec2(px / 0.34 + 0.5, py / 0.34 + 0.5);
            if (q.x >= 0.0 && q.x < 1.0 && q.y >= 0.0 && q.y < 1.0) {
                vec4 lg = texture(u_logo, q);
                c = mix(c, lg.rgb, lg.a);
            }
        }
        if (u < 0.004 || u > 0.996 || v < 0.006 || v > 0.994) c = vec3(1.0, 0.2, 0.2);
        return vec4(c, 1.0);
    }
    return vec4(0.0);
}

void main() {
    ivec2 ip = ivec2(gl_FragCoord.xy);
    float u = gl_FragCoord.x / u_size.x;
    float v = gl_FragCoord.y / u_size.y;
    vec4 dst = texelFetch(u_dst, ip, 0);
    if (u_kind == 100) {
        o = vec4(dst.rgb * u_master, 1.0);
        return;
    }
    if (u_kind == 101) {
        // a see-through track over what was below it
        vec3 below = texelFetch(u_media, ip, 0).rgb;
        o = vec4(mix(below, dst.rgb, u_opacity), 1.0);
        return;
    }
    if (u_kind == 4) {
        bool rel = u_p[0] > 0.5;
        bool colour = u_p[1] > 0.5;
        float strength = u_p[2];
        uint fr = uint(u_frame);
        vec3 r;
        for (int c = 0; c < 3; c++) {
            float n = hash(uint(ip.x), uint(ip.y), fr * 3u + (colour ? uint(c) : 0u)) - 0.5;
            r[c] = rel ? dst[c] * (1.0 + n * strength * 2.0) : dst[c] + n * strength;
        }
        o = vec4(clamp(mix(dst.rgb, r, u_bright * u_opacity), 0.0, 1.0), 1.0);
        return;
    }
    if (u_kind == 7) {
        float aspect = u_size.x / u_size.y;
        float px = (u - 0.5) * aspect;
        float py = v - 0.5;
        float reps = max(u_p[0], 1.0);
        float r = sqrt(px * px + py * py) / max(u_p[1], 0.01);
        float seg = TAU / reps;
        float a = mod(atan(py, px) - u_p[2], seg);
        if (a > seg * 0.5) a = seg - a;
        a += u_p[3];
        float qx = r * cos(a) / aspect + 0.5;
        float qy = r * sin(a) + 0.5;
        ivec2 sp = ivec2(min(rem1(qx) * u_size.x, u_size.x - 1.0), min(rem1(qy) * u_size.y, u_size.y - 1.0));
        vec4 s = texelFetch(u_dst, sp, 0);
        o = vec4(mix(dst.rgb, s.rgb, u_bright * u_opacity), 1.0);
        return;
    }
    vec4 s;
    if (u_kind == 0) {
        // u_span: the part of one bigger picture this screen shows (spread across screens)
        float aspect = u_span_aspect;
        float su = mix(u_span.x, u_span.z, u);
        float sv = mix(u_span.y, u_span.w, v);
        float px = (su - 0.5) * aspect - u_pos.x * aspect;
        float py = sv - 0.5 + u_pos.y;
        float cr = cos(u_rot), sr = sin(u_rot);
        float qx = (px * cr + py * sr) / u_sxy.x;
        float qy = (-px * sr + py * cr) / u_sxy.y;
        float mu = qx / u_cwh.x + 0.5;
        float mv = qy / u_cwh.y + 0.5;
        if (mu < 0.0 || mu >= 1.0 || mv < 0.0 || mv >= 1.0) { o = dst; return; }
        float edge = min(min(mu - u_crop.x, 1.0 - u_crop.y - mu), min(mv - u_crop.z, 1.0 - u_crop.w - mv));
        if (edge < 0.0) { o = dst; return; }
        s = media(u_mkind, u_clip, u_ct, u_prog, u_media, mu, mv);
        if (u_tmix < 1.0) s = mix(media(u_mkind2, u_clip2, u_ct2, u_prog2, u_media2, mu, mv), s, u_tmix);
        if (u_soft > 0.0) s.a *= smoothstep(0.0, u_soft * 0.5, edge);
        s *= u_tint;
    } else {
        s = gen(u, v);
        if (u_kind != 2) s *= u_tint;
    }
    o = mix(dst, blend(u_blend, dst, s, u_bright), u_opacity);
}
"#;

/// A projector's picture, one projection surface per pass (the nearest wins by depth).
const PROJ_FRAG: &str = r#"#version 330 core
out vec4 o;
uniform sampler2D u_surf;
uniform vec2 u_size;
uniform vec3 u_o;
uniform vec3 u_fwd;
uniform vec3 u_right;
uniform vec3 u_up;
uniform float u_half;
uniform float u_aspect;
uniform vec3 u_c;
uniform vec3 u_ax;
uniform vec3 u_ay;
uniform vec3 u_n;
uniform vec2 u_ssize;
uniform int u_content;
uniform float u_far;
uniform int u_srgb;
vec3 gamma_from_linear(vec3 c) {
    bvec3 cut = lessThan(c, vec3(0.0031308));
    vec3 lo = c * 12.92;
    vec3 hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return mix(hi, lo, vec3(cut));
}
void main() {
    float u = gl_FragCoord.x / u_size.x;
    float v = gl_FragCoord.y / u_size.y;
    vec3 d = normalize(u_fwd + u_right * ((u * 2.0 - 1.0) * u_half) + u_up * ((1.0 - v * 2.0) * u_half / u_aspect));
    float denom = dot(d, u_n);
    if (abs(denom) < 1e-6) discard;
    bool front = denom < 0.0;
    if ((u_content == 1 && !front) || (u_content == 2 && front)) discard;
    float t = dot(u_c - u_o, u_n) / denom;
    if (t <= 0.0) discard;
    vec3 rel = u_o + d * t - u_c;
    float lu = dot(rel, u_ax) / u_ssize.x + 0.5;
    float lv = 0.5 - dot(rel, u_ay) / u_ssize.y;
    if (lu < 0.0 || lu >= 1.0 || lv < 0.0 || lv >= 1.0) discard;
    vec4 c = textureLod(u_surf, vec2(lu, lv), 0.0);
    if (u_srgb == 1) c.rgb = gamma_from_linear(c.rgb);
    o = vec4(c.rgb, 1.0);
    gl_FragDepth = clamp(t / u_far, 0.0, 1.0);
}
"#;

/// Final pictures are stored as sRGB so egui (which expects sRGB textures) shows the colours
/// exactly as the processor compositor makes them.
const FINAL_SRGB: bool = true;

#[derive(Clone, Copy)]
struct Target {
    tex: glow::Texture,
    fbo: glow::Framebuffer,
}

struct Canvas {
    t: Target,
    depth: Option<glow::Renderbuffer>,
    w: i32,
    h: i32,
    id: eframe::egui::TextureId,
}

pub struct Gpu {
    gl: Arc<glow::Context>,
    layer: glow::Program,
    proj: glow::Program,
    vao: glow::VertexArray,
    locs: HashMap<(u8, &'static str), Option<glow::UniformLocation>>,
    scratch: HashMap<(i32, i32), [Target; 2]>,
    /// What was below a see-through track, by size.
    below: HashMap<(i32, i32), Target>,
    canvases: HashMap<u32, Canvas>,
    /// Uploaded pictures: key → (texture, identity of the data last uploaded).
    media: HashMap<String, (glow::Texture, usize)>,
    /// Video frames: key → planes uploaded and the RGB picture made from them.
    vids: HashMap<String, VidTex>,
    yuv: glow::Program,
    blank: glow::Texture,
    logo: glow::Texture,
    /// Video frames uploaded so far (for the load test).
    pub uploads: u64,
    pub upload_secs: f64,
}

/// The textures of one playing video.
struct VidTex {
    y: glow::Texture,
    uv: glow::Texture,
    rgb: Target,
    /// Staging buffer: frames are copied into it by several threads, then the card fetches them
    /// on its own while the program goes on.
    pbo: Option<glow::Buffer>,
    w: i32,
    h: i32,
    fmt: crate::video::PixFmt,
    ident: usize,
    used: std::time::Instant,
}

/// The OpenGL compressed format of a HAP texture.
fn hap_gl_format(t: crate::hap::Tex) -> u32 {
    use crate::hap::Tex;
    match t {
        Tex::Dxt1 => 0x83F0,                // COMPRESSED_RGB_S3TC_DXT1_EXT
        Tex::Dxt5 | Tex::YCoCg => 0x83F3,   // COMPRESSED_RGBA_S3TC_DXT5_EXT
        Tex::Bc7 => 0x8E8C,                 // COMPRESSED_RGBA_BPTC_UNORM
    }
}

/// Copy a frame into mapped card memory with several threads at once.
unsafe fn par_copy(src: &[u8], dst: *mut u8) {
    use rayon::prelude::*;
    const CHUNK: usize = 1 << 20;
    let dst = dst as usize;
    src.par_chunks(CHUNK).enumerate().for_each(|(i, c)| {
        std::ptr::copy_nonoverlapping(c.as_ptr(), (dst as *mut u8).add(i * CHUNK), c.len());
    });
}

unsafe fn plain_tex(gl: &glow::Context) -> glow::Texture {
    let t = gl.create_texture().expect("texture");
    gl.bind_texture(glow::TEXTURE_2D, Some(t));
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    t
}

unsafe fn compile(gl: &glow::Context, vs: &str, fs: &str) -> Result<glow::Program, String> {
    let prog = gl.create_program()?;
    let mut shaders = vec![];
    for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
        let sh = gl.create_shader(kind)?;
        gl.shader_source(sh, src);
        gl.compile_shader(sh);
        if !gl.get_shader_compile_status(sh) {
            return Err(gl.get_shader_info_log(sh));
        }
        gl.attach_shader(prog, sh);
        shaders.push(sh);
    }
    gl.link_program(prog);
    if !gl.get_program_link_status(prog) {
        return Err(gl.get_program_info_log(prog));
    }
    for sh in shaders {
        gl.detach_shader(prog, sh);
        gl.delete_shader(sh);
    }
    Ok(prog)
}

unsafe fn new_tex(gl: &glow::Context, w: i32, h: i32, srgb: bool, mip: bool) -> glow::Texture {
    let t = gl.create_texture().expect("texture");
    gl.bind_texture(glow::TEXTURE_2D, Some(t));
    alloc_tex(gl, w, h, srgb);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, if mip { glow::LINEAR_MIPMAP_LINEAR } else { glow::LINEAR } as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    t
}

unsafe fn alloc_tex(gl: &glow::Context, w: i32, h: i32, srgb: bool) {
    let fmt = if srgb { glow::SRGB8_ALPHA8 } else { glow::RGBA8 };
    gl.tex_image_2d(glow::TEXTURE_2D, 0, fmt as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
}

unsafe fn new_target(gl: &glow::Context, w: i32, h: i32, srgb: bool, mip: bool) -> Target {
    let tex = new_tex(gl, w, h, srgb, mip);
    let fbo = gl.create_framebuffer().expect("framebuffer");
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
    Target { tex, fbo }
}

impl Gpu {
    /// Set up the shaders; an error means the card can't run them (the processor is used then).
    pub fn new(gl: Arc<glow::Context>) -> Result<Gpu, String> {
        unsafe {
            let layer = compile(&gl, VERT, LAYER_FRAG).map_err(|e| format!("layer shader: {e}"))?;
            let proj = compile(&gl, VERT, PROJ_FRAG).map_err(|e| format!("projector shader: {e}"))?;
            let yuv = compile(&gl, VERT, YUV_FRAG).map_err(|e| format!("video shader: {e}"))?;
            let vao = gl.create_vertex_array()?;
            let blank = new_tex(&gl, 1, 1, false, false);
            // the VideoPizza logo for the test pattern
            let logo = new_tex(&gl, 1, 1, false, true);
            gl.bind_texture(glow::TEXTURE_2D, Some(logo));
            let n = crate::render::LOGO_PX as i32;
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, n, n, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(crate::render::logo_rgba())));
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            Ok(Gpu { gl, layer, proj, vao, locs: HashMap::new(), scratch: HashMap::new(), below: HashMap::new(), canvases: HashMap::new(), media: HashMap::new(), vids: HashMap::new(), yuv, blank, logo, uploads: 0, upload_secs: 0.0 })
        }
    }

    fn loc(&mut self, prog: u8, name: &'static str) -> Option<glow::UniformLocation> {
        let p = match prog {
            0 => self.layer,
            1 => self.proj,
            _ => self.yuv,
        };
        let gl = &self.gl;
        self.locs.entry((prog, name)).or_insert_with(|| unsafe { gl.get_uniform_location(p, name) }).clone()
    }
    fn u1f(&mut self, prog: u8, n: &'static str, v: f32) {
        let l = self.loc(prog, n);
        unsafe { self.gl.uniform_1_f32(l.as_ref(), v) }
    }
    fn u1i(&mut self, prog: u8, n: &'static str, v: i32) {
        let l = self.loc(prog, n);
        unsafe { self.gl.uniform_1_i32(l.as_ref(), v) }
    }
    fn u2f(&mut self, prog: u8, n: &'static str, a: f32, b: f32) {
        let l = self.loc(prog, n);
        unsafe { self.gl.uniform_2_f32(l.as_ref(), a, b) }
    }
    fn u3f(&mut self, prog: u8, n: &'static str, v: [f32; 3]) {
        let l = self.loc(prog, n);
        unsafe { self.gl.uniform_3_f32(l.as_ref(), v[0], v[1], v[2]) }
    }
    fn u4f(&mut self, prog: u8, n: &'static str, v: [f32; 4]) {
        let l = self.loc(prog, n);
        unsafe { self.gl.uniform_4_f32(l.as_ref(), v[0], v[1], v[2], v[3]) }
    }

    /// The final picture of a source (screen id or projector key), created / resized as needed.
    fn canvas(&mut self, frame: &mut eframe::Frame, key: u32, w: i32, h: i32, depth: bool) -> &Canvas {
        let gl = self.gl.clone();
        let needs_new = !self.canvases.contains_key(&key);
        if needs_new {
            unsafe {
                let t = new_target(&gl, w, h, FINAL_SRGB, true);
                let id = frame.register_native_glow_texture(t.tex);
                self.canvases.insert(key, Canvas { t, depth: None, w, h, id });
            }
        }
        let c = self.canvases.get_mut(&key).unwrap();
        unsafe {
            if c.w != w || c.h != h {
                gl.bind_texture(glow::TEXTURE_2D, Some(c.t.tex));
                alloc_tex(&gl, w, h, FINAL_SRGB);
                c.w = w;
                c.h = h;
                if let Some(rb) = c.depth.take() {
                    gl.delete_renderbuffer(rb);
                }
            }
            if depth && c.depth.is_none() {
                let rb = gl.create_renderbuffer().expect("renderbuffer");
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(rb));
                gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, w, h);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(c.t.fbo));
                gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::RENDERBUFFER, Some(rb));
                c.depth = Some(rb);
            }
        }
        self.canvases.get(&key).unwrap()
    }

    pub fn texture_id(&self, key: u32) -> Option<eframe::egui::TextureId> {
        self.canvases.get(&key).map(|c| c.id)
    }

    /// Drop the pictures of sources that no longer exist.
    pub fn retain(&mut self, keys: &[u32]) {
        let gone: Vec<u32> = self.canvases.keys().copied().filter(|k| !keys.contains(k)).collect();
        for k in gone {
            if let Some(c) = self.canvases.remove(&k) {
                unsafe {
                    self.gl.delete_framebuffer(c.t.fbo);
                    // the texture stays registered with egui; keep it alive but tiny
                    self.gl.bind_texture(glow::TEXTURE_2D, Some(c.t.tex));
                    alloc_tex(&self.gl, 1, 1, FINAL_SRGB);
                    if let Some(rb) = c.depth {
                        self.gl.delete_renderbuffer(rb);
                    }
                }
            }
        }
    }

    /// Upload a picture (image or video frame) once per change of its data.
    fn media_tex(&mut self, key: String, ident: usize, w: usize, h: usize, rgba: impl FnOnce() -> Vec<u8>) -> glow::Texture {
        let gl = self.gl.clone();
        let entry = self.media.get(&key).copied();
        unsafe {
            let tex = match entry {
                Some((t, id)) if id == ident => return t,
                Some((t, _)) => t,
                None => new_tex(&gl, 1, 1, false, false),
            };
            let data = rgba();
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&data)));
            self.media.insert(key, (tex, ident));
            tex
        }
    }

    /// A video frame as an RGB texture: uploaded in its own format once per new frame and,
    /// for NV12, converted on the card. Leaves the layer program in use.
    fn video_tex(&mut self, key: String, f: &Arc<crate::video::VFrame>) -> glow::Texture {
        use crate::video::PixFmt;
        let gl = self.gl.clone();
        let ident = Arc::as_ptr(f) as usize;
        let (w, h) = (f.w as i32, f.h as i32);
        let (cw, ch) = ((w + 1) / 2, (h + 1) / 2);
        unsafe {
            if let Some(v) = self.vids.get_mut(&key) {
                v.used = std::time::Instant::now();
                if v.ident == ident {
                    return v.rgb.tex;
                }
            }
            // free the textures of videos nobody has shown for a while
            let old: Vec<String> = self.vids.iter().filter(|(_, v)| v.used.elapsed().as_secs() >= 5).map(|(k, _)| k.clone()).collect();
            for k in old {
                if let Some(v) = self.vids.remove(&k) {
                    if let Some(b) = v.pbo {
                        gl.delete_buffer(b);
                    }
                    gl.delete_texture(v.y);
                    gl.delete_texture(v.uv);
                    gl.delete_texture(v.rgb.tex);
                    gl.delete_framebuffer(v.rgb.fbo);
                }
            }
            let t0 = std::time::Instant::now();
            let fresh = self.vids.get(&key).map(|v| v.w != w || v.h != h || v.fmt != f.fmt).unwrap_or(true);
            if fresh {
                if let Some(old) = self.vids.remove(&key) {
                    if let Some(b) = old.pbo {
                        gl.delete_buffer(b);
                    }
                    gl.delete_texture(old.y);
                    gl.delete_texture(old.uv);
                    gl.delete_texture(old.rgb.tex);
                    gl.delete_framebuffer(old.rgb.fbo);
                }
                let y = plain_tex(&gl);
                let uv = plain_tex(&gl);
                match f.fmt {
                    PixFmt::Nv12 => {
                        gl.bind_texture(glow::TEXTURE_2D, Some(y));
                        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::R8 as i32, w, h, 0, glow::RED, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                        gl.bind_texture(glow::TEXTURE_2D, Some(uv));
                        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RG8 as i32, cw, ch, 0, glow::RG, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                    }
                    PixFmt::Hap(t) => {
                        // a compressed texture the HAP frames go into as they are
                        let zero = vec![0u8; t.frame_bytes(f.w, f.h)];
                        gl.bind_texture(glow::TEXTURE_2D, Some(y));
                        gl.compressed_tex_image_2d(glow::TEXTURE_2D, 0, hap_gl_format(t) as i32, w, h, 0, zero.len() as i32, &zero);
                    }
                    PixFmt::Rgba | PixFmt::Bgra => {}
                }
                let rgb = new_target(&gl, w, h, false, true);
                let pbo = gl.create_buffer().ok();
                self.vids.insert(key.clone(), VidTex { y, uv, rgb, pbo, w, h, fmt: f.fmt, ident: 0, used: std::time::Instant::now() });
            }
            let v = self.vids.get_mut(&key).unwrap();
            v.ident = ident;
            self.uploads += 1;
            let (y, uv, rgb, pbo) = (v.y, v.uv, v.rgb, v.pbo);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let (ys, uvs) = match f.fmt {
                PixFmt::Nv12 => ((w * h) as usize, (cw * ch * 2) as usize),
                PixFmt::Rgba | PixFmt::Bgra => ((w * h * 4) as usize, 0),
                PixFmt::Hap(t) => (t.frame_bytes(f.w, f.h), 0),
            };
            if f.data.len() < ys + uvs {
                return rgb.tex;
            }
            // the frame into the staging buffer (fresh memory each time, so no waiting for the
            // card to finish with the previous one); straight from memory if that isn't possible
            let mut staged = false;
            if let Some(b) = pbo {
                gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, Some(b));
                gl.buffer_data_size(glow::PIXEL_UNPACK_BUFFER, (ys + uvs) as i32, glow::STREAM_DRAW);
                let ptr = gl.map_buffer_range(glow::PIXEL_UNPACK_BUFFER, 0, (ys + uvs) as i32, glow::MAP_WRITE_BIT | glow::MAP_INVALIDATE_BUFFER_BIT);
                if !ptr.is_null() {
                    par_copy(&f.data[..ys + uvs], ptr);
                    gl.unmap_buffer(glow::PIXEL_UNPACK_BUFFER);
                    staged = true;
                }
                if !staged {
                    gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
                }
            }
            let part = |from: usize, to: usize| if staged { glow::PixelUnpackData::BufferOffset(from as u32) } else { glow::PixelUnpackData::Slice(Some(&f.data[from..to])) };
            match f.fmt {
                PixFmt::Rgba | PixFmt::Bgra => {
                    let src = if f.fmt == PixFmt::Bgra { glow::BGRA } else { glow::RGBA };
                    gl.bind_texture(glow::TEXTURE_2D, Some(rgb.tex));
                    gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w, h, src, glow::UNSIGNED_BYTE, part(0, ys));
                    gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
                }
                PixFmt::Nv12 => {
                    gl.bind_texture(glow::TEXTURE_2D, Some(y));
                    gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w, h, glow::RED, glow::UNSIGNED_BYTE, part(0, ys));
                    gl.bind_texture(glow::TEXTURE_2D, Some(uv));
                    gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, cw, ch, glow::RG, glow::UNSIGNED_BYTE, part(ys, ys + uvs));
                    gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
                    self.convert(y, uv, rgb, w, h, 0, f.bt709);
                }
                PixFmt::Hap(t) => {
                    let data = if staged { glow::CompressedPixelUnpackData::BufferRange(0..ys as u32) } else { glow::CompressedPixelUnpackData::Slice(&f.data[..ys]) };
                    gl.bind_texture(glow::TEXTURE_2D, Some(y));
                    gl.compressed_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w, h, hap_gl_format(t), data);
                    gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
                    self.convert(y, uv, rgb, w, h, if t == crate::hap::Tex::YCoCg { 2 } else { 1 }, false);
                }
            }
            gl.bind_texture(glow::TEXTURE_2D, Some(rgb.tex));
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.use_program(Some(self.layer));
            self.upload_secs += t0.elapsed().as_secs_f64();
            rgb.tex
        }
    }

    /// Draw a video frame's planes into its RGB picture (mode 0 NV12, 1 RGB, 2 YCoCg), then
    /// put the drawing state back.
    #[allow(clippy::too_many_arguments)]
    unsafe fn convert(&mut self, y: glow::Texture, uv: glow::Texture, rgb: Target, w: i32, h: i32, mode: i32, bt709: bool) {
        let gl = self.gl.clone();
        let mut vp = [0i32; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut vp);
        let prev_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(rgb.fbo));
        gl.viewport(0, 0, w, h);
        gl.use_program(Some(self.yuv));
        self.u1i(2, "u_y", 0);
        self.u1i(2, "u_uv", 1);
        self.u2f(2, "u_size", w as f32, h as f32);
        self.u1i(2, "u_709", bt709 as i32);
        self.u1i(2, "u_mode", mode);
        gl.bind_vertex_array(Some(self.vao));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(y));
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(uv));
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_framebuffer(glow::FRAMEBUFFER, prev_fbo);
        gl.viewport(vp[0], vp[1], vp[2], vp[3]);
    }

    /// The texture (if any) and shader parameters for one media source.
    fn bind_src(&mut self, src: &Src, key: String) -> (i32, i32, f32, f32, glow::Texture) {
        match src {
            Src::Clip(name, t) => {
                let ci = CLIPS.iter().position(|c| *c == crate::render::clip_name(name)).unwrap_or(0) as i32;
                (0, ci, *t, 0.0, self.blank)
            }
            Src::Img(img) => {
                let img = img.clone();
                let ident = Arc::as_ptr(&img) as usize;
                let tex = self.media_tex(key, ident, img.w, img.h, || {
                    let mut v = Vec::with_capacity(img.w * img.h * 4);
                    for p in &img.px {
                        for c in p {
                            v.push((c.clamp(0.0, 1.0) * 255.0) as u8);
                        }
                    }
                    v
                });
                (1, 0, 0.0, 0.0, tex)
            }
            Src::Frame(f) => {
                let tex = self.video_tex(key, f);
                (1, 0, 0.0, 0.0, tex)
            }
            Src::Loading(p) => (2, 0, 0.0, *p, self.blank),
            Src::Missing => (3, 0, 0.0, 0.0, self.blank),
            Src::Empty => (4, 0, 0.0, 0.0, self.blank),
        }
    }

    unsafe fn begin(&self, w: i32, h: i32) {
        let gl = &self.gl;
        gl.disable(glow::BLEND);
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::FRAMEBUFFER_SRGB);
        gl.color_mask(true, true, true, true);
        gl.viewport(0, 0, w, h);
        gl.bind_vertex_array(Some(self.vao));
    }

    unsafe fn end(&self) {
        let gl = &self.gl;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.use_program(None);
        gl.bind_vertex_array(None);
        for i in 0..4 {
            gl.active_texture(glow::TEXTURE0 + i);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        gl.active_texture(glow::TEXTURE0);
        gl.disable(glow::DEPTH_TEST);
        gl.depth_mask(true);
    }

    /// Build one screen's picture from the given tracks (later ones on top), like
    /// render::Engine::render_multi, and leave it in the screen's texture.
    #[allow(clippy::too_many_arguments)]
    pub fn render_screen(&mut self, frame: &mut eframe::Frame, engine: &mut Engine, tracks: &[(&Track, &FrameCtx)], screen: &Screen, w: usize, h: usize, master: f32) {
        let (wi, hi) = (w as i32, h as i32);
        let gl = self.gl.clone();
        unsafe {
            if !self.scratch.contains_key(&(wi, hi)) {
                let a = new_target(&gl, wi, hi, false, false);
                let b = new_target(&gl, wi, hi, false, false);
                self.scratch.insert((wi, hi), [a, b]);
            }
            self.begin(wi, hi);
            let (fa, fb, ta, tb) = {
                let s = &self.scratch[&(wi, hi)];
                (s[0].fbo, s[1].fbo, s[0].tex, s[1].tex)
            };
            let mut cur = 0usize; // which scratch holds the picture so far
            let fbos = [fa, fb];
            let texs = [ta, tb];
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbos[0]));
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.use_program(Some(self.layer));
            self.u1i(0, "u_dst", 0);
            self.u1i(0, "u_media", 1);
            self.u1i(0, "u_media2", 2);
            self.u1i(0, "u_logo", 3);
            gl.active_texture(glow::TEXTURE3);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.logo));
            gl.active_texture(glow::TEXTURE0);
            self.u2f(0, "u_size", w as f32, h as f32);
            self.u2f(0, "u_res", screen.resolution[0] as f32, screen.resolution[1] as f32);
            for (track, fc) in tracks {
                let iso = track.any_isolated();
                let spb = track.sec_per_beat();
                let op = track.opacity.clamp(0.0, 1.0);
                if op <= 0.0 {
                    continue;
                }
                // a see-through track: keep what is below, draw the track, then fade it in
                let below = if op < 0.999 {
                    if !self.below.contains_key(&(wi, hi)) {
                        let t = new_target(&gl, wi, hi, false, false);
                        self.below.insert((wi, hi), t);
                    }
                    let b = self.below[&(wi, hi)];
                    self.u1i(0, "u_kind", 100);
                    self.u1f(0, "u_master", 1.0);
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(b.fbo));
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(texs[cur]));
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                    Some(b)
                } else {
                    None
                };
                for layer in track.layers.iter().rev() {
                    if !layer.enabled || !layer.render || (iso && !layer.isolated) || layer.kind == ModuleKind::Audio {
                        continue;
                    }
                    if !layer.active_at(fc.beat) || !layer.maps_to(screen.id) {
                        continue;
                    }
                    self.layer_uniforms(engine, layer, screen, w, h, fc, spb);
                    let next = 1 - cur;
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbos[next]));
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(texs[cur]));
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                    cur = next;
                }
                if let Some(b) = below {
                    gl.use_program(Some(self.layer));
                    self.u1i(0, "u_kind", 101);
                    self.u1f(0, "u_opacity", op);
                    let next = 1 - cur;
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbos[next]));
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, Some(b.tex));
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(texs[cur]));
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                    cur = next;
                }
            }
            // final: general brightness × screen master fade, into the screen's own texture
            let target = self.canvas(frame, screen.id, wi, hi, false).t.fbo;
            let ttex = self.canvases[&screen.id].t.tex;
            gl.use_program(Some(self.layer));
            gl.bind_vertex_array(Some(self.vao));
            gl.viewport(0, 0, wi, hi);
            self.u1i(0, "u_kind", 100);
            self.u1f(0, "u_master", master * screen.master_fade.clamp(0.0, 1.0));
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texs[cur]));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_texture(glow::TEXTURE_2D, Some(ttex));
            gl.generate_mipmap(glow::TEXTURE_2D);
            self.end();
        }
    }

    /// Set the shader's parameters for one layer (same values as the processor compositor).
    #[allow(clippy::too_many_arguments)]
    unsafe fn layer_uniforms(&mut self, engine: &mut Engine, layer: &Layer, screen: &Screen, w: usize, h: usize, fc: &FrameCtx, spb: f64) {
        let lb = fc.beat - layer.start;
        let ls = (lb * spb) as f32;
        let val = |k: &str| layer.value(k, lb);
        let kind = match layer.kind {
            ModuleKind::Video | ModuleKind::LiveInput | ModuleKind::NdiInput => 0,
            ModuleKind::Colour => 1,
            ModuleKind::Gradient => 2,
            ModuleKind::Strobe => 3,
            ModuleKind::Noise => 4,
            ModuleKind::TestPattern => 5,
            ModuleKind::Chevron => 6,
            ModuleKind::Kaleidoscope => 7,
            // audio draws nothing (never reaches here: skipped in render_screen)
            ModuleKind::Audio => 4,
        };
        self.u1i(0, "u_kind", kind);
        self.u1i(0, "u_blend", val("blendMode").i() as i32);
        self.u1f(0, "u_bright", val("brightness").f().clamp(0.0, 1.0));
        self.u4f(0, "u_tint", val("tint").c());
        self.u1f(0, "u_opacity", val("opacity").f().clamp(0.0, 1.0));
        let mut p = [0.0f32; 16];
        match layer.kind {
            ModuleKind::Noise => {
                p[0] = if val("mode").i() == 0 { 1.0 } else { 0.0 };
                p[1] = if val("colour").i() == 1 { 1.0 } else { 0.0 };
                p[2] = val("strength").f();
                self.u1f(0, "u_frame", (fc.wall * 30.0).floor() as f32);
            }
            ModuleKind::Kaleidoscope => {
                p[0] = val("repeats").f().round().max(1.0);
                p[1] = val("zoom").f().max(0.01);
                p[2] = (val("rotation_offset").f() + val("rotation_speed").f() * ls).to_radians();
                p[3] = (val("source_rotation_offset").f() + val("source_rotation_speed").f() * ls).to_radians();
            }
            ModuleKind::Video | ModuleKind::LiveInput | ModuleKind::NdiInput => {
                let aspect = w as f32 / h as f32;
                let at_end = val("at_end_point").i();
                let size = val("size").f();
                let scale = val("scale").v2();
                let pos = val("pos").v2();
                let trans = val("transition_time").f().max(0.0) as f64;
                let media = crate::render::layer_media(layer, lb);
                let (frame, prev, pframe, tmix) = match engine.vstate.get(&layer.id) {
                    Some(st) => {
                        let mut tm = 1.0f32;
                        let mut prev = None;
                        if let Some(pm) = &st.prev_media {
                            if trans > 0.0 && fc.wall - st.trans_start < trans {
                                tm = ((fc.wall - st.trans_start) / trans) as f32;
                                prev = Some(pm.clone());
                            }
                        }
                        (st.frame, prev, st.prev_frame, tm)
                    }
                    None => (lb * spb * crate::render::CLIP_FPS, None, 0.0, 1.0),
                };
                let now = engine.resolve(&media, frame / crate::render::CLIP_FPS, at_end, layer.id);
                // spread across the screens: this screen shows a part of one bigger picture
                let (span, aspect, fill) = match crate::render::spread_rect(layer, lb, screen, &engine.stage_screens) {
                    Some((r, a, f)) => (r, a, f),
                    None => ([0.0, 0.0, 1.0, 1.0], aspect, false),
                };
                self.u4f(0, "u_span", span);
                self.u1f(0, "u_span_aspect", aspect);
                let ma = engine.media_aspect(&media, aspect);
                let (cw, ch) = if fill {
                    (aspect, 1.0)
                } else if ma > aspect {
                    (aspect, aspect / ma)
                } else {
                    (ma, 1.0)
                };
                let (k1, c1, t1, p1, tex1) = self.bind_src(&now, format!("{}:0", layer.id));
                self.u1i(0, "u_mkind", k1);
                self.u1i(0, "u_clip", c1);
                self.u1f(0, "u_ct", t1);
                self.u1f(0, "u_prog", p1);
                let tex2 = match &prev {
                    Some(pm) => {
                        let ps = engine.resolve(pm, pframe / crate::render::CLIP_FPS, at_end, layer.id);
                        let (k2, c2, t2, p2, tex2) = self.bind_src(&ps, format!("{}:1", layer.id));
                        self.u1i(0, "u_mkind2", k2);
                        self.u1i(0, "u_clip2", c2);
                        self.u1f(0, "u_ct2", t2);
                        self.u1f(0, "u_prog2", p2);
                        tex2
                    }
                    None => self.blank,
                };
                self.u1f(0, "u_tmix", if prev.is_some() { tmix } else { 1.0 });
                self.u1f(0, "u_ma", ma);
                self.u2f(0, "u_cwh", cw, ch);
                self.u2f(0, "u_pos", pos[0], pos[1]);
                self.u2f(0, "u_sxy", (size * scale[0]).max(1e-4), (size * scale[1]).max(1e-4));
                self.u1f(0, "u_rot", val("rotation").f().to_radians());
                self.u4f(0, "u_crop", [val("left").f(), val("right").f(), val("top").f(), val("bottom").f()]);
                self.u1f(0, "u_soft", val("cropSoftness").f());
                let gl = &self.gl;
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(tex1));
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, Some(tex2));
                gl.active_texture(glow::TEXTURE0);
                // the shader program may have been swapped by a texture upload: make sure
                gl.use_program(Some(self.layer));
            }
            _ => {
                let g = crate::render::Gen::new(layer, lb, ls, screen, w, h);
                p = g.p;
                self.u4f(0, "u_c1", g.c1);
                self.u4f(0, "u_c2", g.c2);
                self.u1f(0, "u_level", g.level);
            }
        }
        let l = self.loc(0, "u_p");
        self.gl.uniform_1_f32_slice(l.as_ref(), &p);
    }

    /// A projector's own picture: each projection surface traced from the lens, nearest wins.
    pub fn render_projector(&mut self, frame: &mut eframe::Frame, p: &Projector, surfaces: &[&Screen], w: usize, h: usize) {
        let (wi, hi) = (w as i32, h as i32);
        let key = p.source_key();
        let gl = self.gl.clone();
        unsafe {
            let fbo = self.canvas(frame, key, wi, hi, true).t.fbo;
            let tex = self.canvases[&key].t.tex;
            self.begin(wi, hi);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear_depth_f32(1.0);
            gl.depth_mask(true);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.use_program(Some(self.proj));
            use crate::view3d::rotate;
            let half = (p.fov.to_radians() * 0.5).tan();
            self.u1i(1, "u_surf", 0);
            self.u2f(1, "u_size", w as f32, h as f32);
            self.u3f(1, "u_o", p.offset);
            self.u3f(1, "u_fwd", rotate([0.0, 0.0, -1.0], p.rotation));
            self.u3f(1, "u_right", rotate([1.0, 0.0, 0.0], p.rotation));
            self.u3f(1, "u_up", rotate([0.0, 1.0, 0.0], p.rotation));
            self.u1f(1, "u_half", half);
            self.u1f(1, "u_aspect", p.aspect());
            self.u1f(1, "u_far", (p.throw * 20.0).max(100.0));
            self.u1i(1, "u_srgb", if FINAL_SRGB { 1 } else { 0 });
            for s in surfaces {
                let Some(stex) = self.canvases.get(&s.id).map(|c| c.t.tex) else { continue };
                let (c, ax, ay, n) = s.frame();
                self.u3f(1, "u_c", c);
                self.u3f(1, "u_ax", ax);
                self.u3f(1, "u_ay", ay);
                self.u3f(1, "u_n", n);
                self.u2f(1, "u_ssize", s.size[0], s.size[1]);
                self.u1i(1, "u_content", s.content as i32);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(stex));
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.disable(glow::DEPTH_TEST);
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.generate_mipmap(glow::TEXTURE_2D);
            self.end();
        }
    }

    /// Copy a source's picture back to the processor (for NDI). Rows top first, like render.rs.
    pub fn read_back(&self, key: u32) -> Option<(usize, usize, Vec<Px>)> {
        let c = self.canvases.get(&key)?;
        let (w, h) = (c.w as usize, c.h as usize);
        let mut bytes = vec![0u8; w * h * 4];
        unsafe {
            self.gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(c.t.fbo));
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            self.gl.read_pixels(0, 0, c.w, c.h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut bytes)));
            self.gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
        }
        let px = bytes.chunks_exact(4).map(|b| [b[0] as f32 / 255.0, b[1] as f32 / 255.0, b[2] as f32 / 255.0, 1.0]).collect();
        Some((w, h, px))
    }
}
