//! HAP video, read natively like media servers do: the QuickTime file's sample table tells
//! where each frame is, each frame is only un-squeezed (Snappy) and its DXT/BC texture goes to
//! the graphics card as it is. No decoding on the processor, and any frame can be read at once,
//! so jumps and loops are instant.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The texture format a HAP stream carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tex {
    /// HAP: RGB in DXT1 (BC1), 8 bytes per 4×4 block.
    Dxt1,
    /// HAP Alpha: RGBA in DXT5 (BC3).
    Dxt5,
    /// HAP Q: scaled YCoCg in DXT5.
    YCoCg,
    /// HAP R: RGBA in BPTC (BC7).
    Bc7,
}

impl Tex {
    pub fn block_bytes(self) -> usize {
        match self {
            Tex::Dxt1 => 8,
            _ => 16,
        }
    }
    /// Bytes of one frame's texture.
    pub fn frame_bytes(self, w: usize, h: usize) -> usize {
        w.div_ceil(4) * h.div_ceil(4) * self.block_bytes()
    }
    fn from_section(t: u8) -> Option<Tex> {
        match t & 0x0F {
            0x0B => Some(Tex::Dxt1),
            0x0E => Some(Tex::Dxt5),
            0x0F => Some(Tex::YCoCg),
            0x0C => Some(Tex::Bc7),
            _ => None,
        }
    }
}

/// Where every frame is in the file.
pub struct Samples {
    pub offsets: Vec<u64>,
    pub sizes: Vec<u32>,
    pub w: usize,
    pub h: usize,
    pub tex: Tex,
}

fn be32(b: &[u8], i: usize) -> Option<u32> {
    b.get(i..i + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}
fn be64(b: &[u8], i: usize) -> Option<u64> {
    b.get(i..i + 8).map(|s| u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

/// The boxes directly inside `b`: (type, payload).
fn boxes(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut v = vec![];
    let mut i = 0usize;
    while i + 8 <= b.len() {
        let size = be32(b, i).unwrap_or(0) as u64;
        let kind = [b[i + 4], b[i + 5], b[i + 6], b[i + 7]];
        let (hdr, size) = match size {
            1 => (16u64, be64(b, i + 8).unwrap_or(0)),
            0 => (8, (b.len() - i) as u64),
            s => (8, s),
        };
        if size < hdr || i as u64 + size > b.len() as u64 {
            break;
        }
        v.push((kind, &b[i + hdr as usize..i + size as usize]));
        i += size as usize;
    }
    v
}

fn child<'a>(b: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).into_iter().find(|(k, _)| k == kind).map(|(_, p)| p)
}

/// Read the movie box (moov) of a QuickTime / MP4 file without reading the media data.
fn read_moov(f: &mut File) -> Option<Vec<u8>> {
    let len = f.metadata().ok()?.len();
    let mut pos = 0u64;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let kind = [h[4], h[5], h[6], h[7]];
        let mut hdr = 8u64;
        if size == 1 {
            f.read_exact(&mut h[8..16]).ok()?;
            size = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
            hdr = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if size < hdr {
            return None;
        }
        if &kind == b"moov" {
            if size > 512 << 20 {
                return None;
            }
            let mut buf = vec![0u8; (size - hdr) as usize];
            f.read_exact(&mut buf).ok()?;
            return Some(buf);
        }
        pos += size;
    }
    None
}

/// The sample table of the first video track of a HAP file; None when it isn't HAP in a
/// QuickTime/MP4 file this reader understands (FFmpeg plays it then).
pub fn open(path: &Path) -> Option<Samples> {
    let mut f = File::open(path).ok()?;
    let moov = read_moov(&mut f)?;
    for (k, trak) in boxes(&moov) {
        if &k != b"trak" {
            continue;
        }
        let mdia = child(trak, b"mdia")?;
        let hdlr = child(mdia, b"hdlr")?;
        if hdlr.get(8..12) != Some(b"vide") {
            continue;
        }
        let stbl = child(child(mdia, b"minf")?, b"stbl")?;
        // sample description: codec and size
        let stsd = child(stbl, b"stsd")?;
        let entry = stsd.get(8..)?;
        let fourcc = entry.get(4..8)?;
        if !matches!(fourcc, b"Hap1" | b"Hap5" | b"HapY" | b"Hap7") {
            return None;
        }
        let w = u16::from_be_bytes([*entry.get(32)?, *entry.get(33)?]) as usize;
        let h = u16::from_be_bytes([*entry.get(34)?, *entry.get(35)?]) as usize;
        // sizes
        let stsz = child(stbl, b"stsz")?;
        let fixed = be32(stsz, 4)?;
        let count = be32(stsz, 8)? as usize;
        let sizes: Vec<u32> = if fixed != 0 { vec![fixed; count] } else { (0..count).map(|i| be32(stsz, 12 + i * 4)).collect::<Option<Vec<_>>>()? };
        // chunk offsets
        let chunks: Vec<u64> = if let Some(stco) = child(stbl, b"stco") {
            let n = be32(stco, 4)? as usize;
            (0..n).map(|i| be32(stco, 8 + i * 4).map(|v| v as u64)).collect::<Option<Vec<_>>>()?
        } else {
            let co64 = child(stbl, b"co64")?;
            let n = be32(co64, 4)? as usize;
            (0..n).map(|i| be64(co64, 8 + i * 8)).collect::<Option<Vec<_>>>()?
        };
        // samples per chunk
        let stsc = child(stbl, b"stsc")?;
        let n = be32(stsc, 4)? as usize;
        let runs: Vec<(u32, u32)> = (0..n).map(|i| Some((be32(stsc, 8 + i * 12)?, be32(stsc, 12 + i * 12)?))).collect::<Option<Vec<_>>>()?;
        let mut offsets = Vec::with_capacity(count);
        let mut s = 0usize;
        for (ci, &base) in chunks.iter().enumerate() {
            let c = ci as u32 + 1;
            let per = runs.iter().rev().find(|r| r.0 <= c).map(|r| r.1).unwrap_or(1);
            let mut off = base;
            for _ in 0..per {
                if s >= count {
                    break;
                }
                offsets.push(off);
                off += sizes[s] as u64;
                s += 1;
            }
        }
        if offsets.len() != count || count == 0 || w == 0 || h == 0 {
            return None;
        }
        // the texture format, from the first frame
        f.seek(SeekFrom::Start(offsets[0])).ok()?;
        let mut hd = [0u8; 8];
        f.read_exact(&mut hd).ok()?;
        let tex = Tex::from_section(hd[3])?;
        return Some(Samples { offsets, sizes, w, h, tex });
    }
    None
}

/// One section header: (header length, payload length, type).
fn section(d: &[u8]) -> Option<(usize, usize, u8)> {
    if d.len() < 4 {
        return None;
    }
    let size = d[0] as usize | (d[1] as usize) << 8 | (d[2] as usize) << 16;
    let t = d[3];
    if size == 0 {
        let s = u32::from_le_bytes([*d.get(4)?, *d.get(5)?, *d.get(6)?, *d.get(7)?]) as usize;
        if 8 + s > d.len() {
            return None;
        }
        Some((8, s, t))
    } else {
        if 4 + size > d.len() {
            return None;
        }
        Some((4, size, t))
    }
}

/// Turn one stored HAP frame into its texture bytes (`len` of them).
pub fn decode(frame: &[u8], len: usize) -> Option<Vec<u8>> {
    use rayon::prelude::*;
    let (h, size, t) = section(frame)?;
    let data = &frame[h..h + size];
    match t >> 4 {
        0x0A => {
            let mut v = data.to_vec();
            v.resize(len, 0);
            Some(v)
        }
        0x0B => {
            let mut v = vec![0u8; len.max(snap::raw::decompress_len(data).ok()?)];
            let n = snap::raw::Decoder::new().decompress(data, &mut v).ok()?;
            v.truncate(n.max(len));
            v.resize(len, 0);
            Some(v)
        }
        0x0C => {
            // decode instructions, then the chunks, each stored or Snappy-compressed
            let (ih, isz, it) = section(data)?;
            if it != 0x01 {
                return None;
            }
            let instr = &data[ih..ih + isz];
            let body = &data[ih + isz..];
            let (mut comp, mut sizes, mut offs): (Vec<u8>, Vec<usize>, Option<Vec<usize>>) = (vec![], vec![], None);
            let mut i = 0;
            while i < instr.len() {
                let (sh, ss, st) = section(&instr[i..])?;
                let p = &instr[i + sh..i + sh + ss];
                let words = || p.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize).collect::<Vec<_>>();
                match st {
                    0x02 => comp = p.to_vec(),
                    0x03 => sizes = words(),
                    0x04 => offs = Some(words()),
                    _ => {}
                }
                i += sh + ss;
            }
            if sizes.is_empty() {
                return None;
            }
            let starts: Vec<usize> = match offs {
                Some(o) if o.len() == sizes.len() => o,
                _ => sizes.iter().scan(0usize, |a, &s| {
                    let st = *a;
                    *a += s;
                    Some(st)
                }).collect(),
            };
            // where each chunk goes in the texture
            let mut out_len = Vec::with_capacity(sizes.len());
            for (k, &s) in sizes.iter().enumerate() {
                let src = body.get(starts[k]..starts[k] + s)?;
                let n = if comp.get(k).copied().unwrap_or(0x0A) == 0x0B { snap::raw::decompress_len(src).ok()? } else { s };
                out_len.push(n);
            }
            let total: usize = out_len.iter().sum();
            let mut out = vec![0u8; total.max(len)];
            let mut parts: Vec<&mut [u8]> = vec![];
            let mut rest = &mut out[..total];
            for &n in &out_len {
                let (a, b) = rest.split_at_mut(n);
                parts.push(a);
                rest = b;
            }
            let ok = parts.into_par_iter().enumerate().all(|(k, dst)| {
                let src = &body[starts[k]..starts[k] + sizes[k]];
                if comp.get(k).copied().unwrap_or(0x0A) == 0x0B {
                    snap::raw::Decoder::new().decompress(src, dst).is_ok()
                } else {
                    dst.copy_from_slice(src);
                    true
                }
            });
            if !ok {
                return None;
            }
            out.resize(len, 0);
            Some(out)
        }
        _ => None,
    }
}

fn rgb565(c: u16) -> [f32; 3] {
    [((c >> 11) & 31) as f32 / 31.0, ((c >> 5) & 63) as f32 / 63.0, (c & 31) as f32 / 31.0]
}

/// Colour of one pixel of a DXT1/DXT5 colour block (for the processor compositor).
fn bc1_pixel(b: &[u8], i: usize, four: bool) -> [f32; 3] {
    let c0 = u16::from_le_bytes([b[0], b[1]]);
    let c1 = u16::from_le_bytes([b[2], b[3]]);
    let (a, z) = (rgb565(c0), rgb565(c1));
    let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    let k = (bits >> (2 * i)) & 3;
    let lerp = |t: f32| [a[0] + (z[0] - a[0]) * t, a[1] + (z[1] - a[1]) * t, a[2] + (z[2] - a[2]) * t];
    if four || c0 > c1 {
        match k {
            0 => a,
            1 => z,
            2 => lerp(1.0 / 3.0),
            _ => lerp(2.0 / 3.0),
        }
    } else {
        match k {
            0 => a,
            1 => z,
            2 => lerp(0.5),
            _ => [0.0; 3],
        }
    }
}

fn bc4_value(b: &[u8], i: usize) -> f32 {
    let (a0, a1) = (b[0] as f32, b[1] as f32);
    let mut bits = 0u64;
    for (j, v) in b[2..8].iter().enumerate() {
        bits |= (*v as u64) << (8 * j);
    }
    let k = ((bits >> (3 * i)) & 7) as f32;
    let v = if k == 0.0 {
        a0
    } else if k == 1.0 {
        a1
    } else if a0 > a1 {
        ((8.0 - k) * a0 + (k - 1.0) * a1) / 7.0
    } else if k == 6.0 {
        0.0
    } else if k == 7.0 {
        255.0
    } else {
        ((6.0 - k) * a0 + (k - 1.0) * a1) / 5.0
    };
    v / 255.0
}

/// Colour of one pixel of a HAP texture, for the processor compositor.
pub fn pixel(tex: Tex, data: &[u8], w: usize, x: usize, y: usize) -> [f32; 3] {
    let bw = w.div_ceil(4);
    let bb = tex.block_bytes();
    let o = ((y / 4) * bw + x / 4) * bb;
    let i = (y % 4) * 4 + x % 4;
    let Some(b) = data.get(o..o + bb) else { return [0.0; 3] };
    match tex {
        Tex::Dxt1 => bc1_pixel(b, i, false),
        Tex::Dxt5 => bc1_pixel(&b[8..], i, true),
        Tex::YCoCg => {
            let c = bc1_pixel(&b[8..], i, true);
            let yv = bc4_value(b, i);
            let scale = c[2] * (255.0 / 8.0) + 1.0;
            let co = (c[0] - 0.5 * 256.0 / 255.0) / scale;
            let cg = (c[1] - 0.5 * 256.0 / 255.0) / scale;
            [(yv + co - cg).clamp(0.0, 1.0), (yv + cg).clamp(0.0, 1.0), (yv - co - cg).clamp(0.0, 1.0)]
        }
        Tex::Bc7 => [0.5; 3],
    }
}
