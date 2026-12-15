//! MIDI input and SMPTE timecode: one MIDI input port (control messages and MIDI Timecode,
//! MTC) and, optionally, LTC timecode read from a sound input. The timecode keeps the last
//! position received and runs on between messages with the computer's clock.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// MIDI input ports on this computer.
pub fn ports() -> Vec<String> {
    let Ok(m) = midir::MidiInput::new("VideoPizza") else { return vec![] };
    m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect()
}

/// A connected MIDI input; messages arrive in the background.
pub struct MidiIn {
    _conn: midir::MidiInputConnection<()>,
    rx: Receiver<Vec<u8>>,
}

impl MidiIn {
    pub fn open(name: &str) -> Result<MidiIn, String> {
        let mut m = midir::MidiInput::new("VideoPizza").map_err(|e| e.to_string())?;
        // timecode and SysEx are wanted; only active sensing is dropped
        m.ignore(midir::Ignore::ActiveSense);
        let port = m.ports().into_iter().find(|p| m.port_name(p).ok().as_deref() == Some(name)).ok_or("porta MIDI non trovata")?;
        let (tx, rx): (Sender<Vec<u8>>, Receiver<Vec<u8>>) = channel();
        let conn = m
            .connect(
                &port,
                "videopizza-in",
                move |_, msg, _| {
                    let _ = tx.send(msg.to_vec());
                },
                (),
            )
            .map_err(|e| e.to_string())?;
        Ok(MidiIn { _conn: conn, rx })
    }

    /// Messages received since the last call.
    pub fn poll(&self) -> Vec<Vec<u8>> {
        self.rx.try_iter().collect()
    }
}

/// A control message: (is a note, channel 1-16, number, value 0..127; note off = 0).
pub fn control(msg: &[u8]) -> Option<(bool, u8, u8, u8)> {
    let s = *msg.first()?;
    let ch = (s & 0x0F) + 1;
    match s & 0xF0 {
        0xB0 => Some((false, ch, *msg.get(1)?, *msg.get(2)?)),
        0x90 => Some((true, ch, *msg.get(1)?, *msg.get(2)?)),
        0x80 => Some((true, ch, *msg.get(1)?, 0)),
        _ => None,
    }
}

/// Frames per second for the MTC / LTC rate codes.
pub fn rate_fps(code: u8) -> f64 {
    match code {
        0 => 24.0,
        1 => 25.0,
        2 => 29.97,
        _ => 30.0,
    }
}

/// "HH:MM:SS:FF" from seconds at `fps`.
pub fn tc_text(sec: f64, fps: f64) -> String {
    let nominal = fps.round().max(1.0);
    let total = (sec.max(0.0) * nominal + 1e-6).floor() as i64;
    let f = total % nominal as i64;
    let s = total / nominal as i64;
    format!("{:02}:{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60, f)
}

/// Seconds from "HH:MM:SS:FF" (or fewer parts) at `fps`.
pub fn parse_tc(t: &str, fps: f64) -> Option<f64> {
    let parts: Vec<f64> = t.split([':', ';', '.']).map(|p| p.trim().parse::<f64>()).collect::<Result<_, _>>().ok()?;
    let nominal = fps.round().max(1.0);
    let (h, m, s, f) = match parts.len() {
        4 => (parts[0], parts[1], parts[2], parts[3]),
        3 => (parts[0], parts[1], parts[2], 0.0),
        2 => (0.0, parts[0], parts[1], 0.0),
        1 => (0.0, 0.0, parts[0], 0.0),
        _ => return None,
    };
    Some(h * 3600.0 + m * 60.0 + s + f / nominal)
}

/// Where the timecode comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum TcSource {
    #[default]
    None,
    Mtc,
    Ltc,
}

/// The incoming timecode, from MTC messages or an LTC decoder.
#[derive(Default)]
pub struct Timecode {
    /// Last position (seconds from 00:00:00:00) and when it was received.
    last: Option<(f64, Instant)>,
    pub fps: f64,
    /// MTC quarter frames gathered so far.
    qf: [u8; 8],
    qf_seen: u8,
    /// Updates in the last moments (to tell running from parked).
    moving: bool,
    prev_pos: f64,
}

impl Timecode {
    /// A position received now (`moving` when it advanced since the previous one).
    fn set(&mut self, sec: f64, fps: f64) {
        self.moving = self.last.map(|_| (sec - self.prev_pos).abs() > 1e-6).unwrap_or(false);
        self.prev_pos = sec;
        self.last = Some((sec, Instant::now()));
        self.fps = fps;
    }

    /// A position given directly (self-test).
    pub fn feed_position(&mut self, sec: f64, fps: f64) {
        self.set(sec, fps);
    }

    /// Feed one MIDI message; true if it was timecode.
    pub fn feed_mtc(&mut self, msg: &[u8]) -> bool {
        match msg {
            [0xF1, d] => {
                let piece = (d >> 4) as usize & 7;
                self.qf[piece] = d & 0x0F;
                self.qf_seen |= 1 << piece;
                if piece == 7 && self.qf_seen == 0xFF {
                    let fr = self.qf[0] | (self.qf[1] << 4);
                    let sc = self.qf[2] | (self.qf[3] << 4);
                    let mn = self.qf[4] | (self.qf[5] << 4);
                    let hr = self.qf[6] | ((self.qf[7] & 1) << 4);
                    let fps = rate_fps((self.qf[7] >> 1) & 3);
                    // the 8 pieces take 2 frames to arrive: the time is 2 frames on
                    let sec = hr as f64 * 3600.0 + mn as f64 * 60.0 + sc as f64 + (fr as f64 + 2.0) / fps.round();
                    self.set(sec, fps);
                    self.qf_seen = 0;
                }
                true
            }
            [0xF0, 0x7F, _, 0x01, 0x01, hr, mn, sc, fr, 0xF7] => {
                // full frame: a jump (the transport located)
                let fps = rate_fps((hr >> 5) & 3);
                let sec = (hr & 0x1F) as f64 * 3600.0 + *mn as f64 * 60.0 + *sc as f64 + *fr as f64 / fps.round();
                self.set(sec, fps);
                self.moving = false;
                true
            }
            _ => false,
        }
    }

    /// Where the timecode is now and whether it is running; None with no signal yet.
    pub fn now(&self) -> Option<(f64, bool)> {
        let (sec, at) = self.last?;
        let age = at.elapsed().as_secs_f64();
        // MTC sends 4 messages a frame, LTC one a frame: silence beyond ~0.3 s means stopped
        let running = self.moving && age < 0.3;
        Some((if running { sec + age } else { sec }, running))
    }

    /// No signal for a while.
    pub fn signal(&self) -> bool {
        self.last.map(|(_, at)| at.elapsed().as_secs_f64() < 1.0).unwrap_or(false)
    }
}

/// LTC (linear timecode) carried as audio: biphase-mark bits, 80 per frame.
pub struct LtcDecoder {
    rate: f64,
    last_sign: bool,
    since: f64,
    /// Average length of one bit, in samples.
    bit: f64,
    half_pending: bool,
    bits: u128,
    count: u32,
}

impl LtcDecoder {
    pub fn new(rate: f64) -> Self {
        // start from 25 fps: 2000 bits a second
        LtcDecoder { rate, last_sign: false, since: 0.0, bit: rate / 2000.0, half_pending: false, bits: 0, count: 0 }
    }

    /// Feed samples; every complete frame comes back as (seconds, fps).
    pub fn feed(&mut self, samples: &[f32], out: &mut Vec<(f64, f64)>) {
        for &s in samples {
            self.since += 1.0;
            let sign = if self.last_sign { s > -0.02 } else { s > 0.02 };
            if sign == self.last_sign {
                continue;
            }
            self.last_sign = sign;
            let iv = self.since;
            self.since = 0.0;
            if iv > self.bit * 1.6 || iv < self.bit * 0.25 {
                // not LTC-like: start over, guessing the bit length from it
                if iv > self.bit * 1.6 && iv < self.rate / 1000.0 {
                    self.bit = iv;
                }
                self.half_pending = false;
                continue;
            }
            if iv < self.bit * 0.75 {
                // half a bit: two of them make a 1
                if self.half_pending {
                    self.push(true, out);
                    self.half_pending = false;
                } else {
                    self.half_pending = true;
                }
                self.bit = self.bit * 0.98 + iv * 2.0 * 0.02;
            } else {
                self.half_pending = false;
                self.push(false, out);
                self.bit = self.bit * 0.98 + iv * 0.02;
            }
        }
    }

    fn push(&mut self, b: bool, out: &mut Vec<(f64, f64)>) {
        self.bits = (self.bits >> 1) | ((b as u128) << 79);
        self.count = self.count.saturating_add(1);
        // the sync word ends a frame: bits 64-79 = 0011 1111 1111 1101 (first bit first)
        let sync = (self.bits >> 64) as u16;
        if self.count >= 80 && sync == 0b1011_1111_1111_1100 {
            let d = |from: u32, n: u32| -> u32 { ((self.bits >> from) as u32) & ((1 << n) - 1) };
            let fr = d(0, 4) + 10 * d(8, 2);
            let sc = d(16, 4) + 10 * d(24, 3);
            let mn = d(32, 4) + 10 * d(40, 3);
            let hr = d(48, 4) + 10 * d(56, 2);
            let bps = self.rate / self.bit;
            let fps_raw = bps / 80.0;
            let fps = [24.0, 25.0, 29.97, 30.0].into_iter().min_by(|a: &f64, b: &f64| (a - fps_raw).abs().partial_cmp(&(b - fps_raw).abs()).unwrap()).unwrap();
            if fr < 30 && sc < 60 && mn < 60 && hr < 24 {
                // the frame just finished: now it is one frame later
                let sec = hr as f64 * 3600.0 + mn as f64 * 60.0 + sc as f64 + (fr as f64 + 1.0) / fps.round();
                out.push((sec, fps));
            }
            self.count = 0;
        }
    }
}

/// Sound inputs (for LTC).
pub fn audio_inputs() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices().map(|ds| ds.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

/// LTC read from a sound input in the background.
pub struct LtcIn {
    _stream: cpal::Stream,
    rx: Receiver<(f64, f64)>,
}

impl LtcIn {
    pub fn open(name: &str) -> Result<LtcIn, String> {
        let host = cpal::default_host();
        let dev = host.input_devices().map_err(|e| e.to_string())?.find(|d| d.name().ok().as_deref() == Some(name)).ok_or("ingresso audio non trovato")?;
        let cfg = dev.default_input_config().map_err(|e| e.to_string())?;
        let rate = cfg.sample_rate().0 as f64;
        let channels = cfg.channels() as usize;
        let (tx, rx) = channel();
        let mut dec = LtcDecoder::new(rate);
        let mut mono: Vec<f32> = vec![];
        let mut frames: Vec<(f64, f64)> = vec![];
        let config: cpal::StreamConfig = cfg.config();
        let mut handle = move |data: &[f32]| {
            mono.clear();
            mono.extend(data.chunks(channels.max(1)).map(|c| c[0]));
            frames.clear();
            dec.feed(&mono, &mut frames);
            for f in frames.drain(..) {
                let _ = tx.send(f);
            }
        };
        let err = |e| eprintln!("ltc: {e}");
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => dev.build_input_stream(&config, move |d: &[f32], _| handle(d), err, None),
            cpal::SampleFormat::I16 => {
                let mut buf = vec![];
                dev.build_input_stream(
                    &config,
                    move |d: &[i16], _| {
                        buf.clear();
                        buf.extend(d.iter().map(|v| *v as f32 / 32768.0));
                        handle(&buf)
                    },
                    err,
                    None,
                )
            }
            f => return Err(format!("formato audio non gestito: {f:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(LtcIn { _stream: stream, rx })
    }

    /// Frames decoded since the last call, fed into the timecode.
    pub fn poll(&self, tc: &mut Timecode) {
        for (sec, fps) in self.rx.try_iter() {
            tc.set(sec, fps);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// LTC audio for one frame (biphase mark, `spb` samples per bit), continuing `level`.
    fn ltc_frame(h: u32, m: u32, s: u32, f: u32, spb: usize, level: &mut f32) -> Vec<f32> {
        let mut bits = [false; 80];
        let mut put = |from: usize, n: usize, v: u32| {
            for i in 0..n {
                bits[from + i] = (v >> i) & 1 == 1;
            }
        };
        put(0, 4, f % 10);
        put(8, 2, f / 10);
        put(16, 4, s % 10);
        put(24, 3, s / 10);
        put(32, 4, m % 10);
        put(40, 3, m / 10);
        put(48, 4, h % 10);
        put(56, 2, h / 10);
        let sync = [false, false, true, true, true, true, true, true, true, true, true, true, true, true, false, true];
        bits[64..80].copy_from_slice(&sync);
        let mut out = vec![];
        for b in bits {
            *level = -*level;
            let half = spb / 2;
            out.extend(std::iter::repeat(*level * 0.5).take(half));
            if b {
                *level = -*level;
            }
            out.extend(std::iter::repeat(*level * 0.5).take(spb - half));
        }
        out
    }

    #[test]
    fn ltc_decodes_frames() {
        let rate = 48000.0;
        let spb = (rate / (25.0 * 80.0)) as usize; // 24 samples per bit
        let mut dec = LtcDecoder::new(rate);
        let mut level = 1.0;
        let mut got = vec![];
        // a frame is complete when the next one begins: frames 0-9 decode, 10 only closes 9
        for f in 0..11 {
            let a = ltc_frame(1, 2, 3, f, spb, &mut level);
            dec.feed(&a, &mut got);
        }
        assert!(got.len() >= 8, "decoded {} frames", got.len());
        let (sec, fps) = *got.last().unwrap();
        assert_eq!(fps, 25.0);
        assert_eq!(tc_text(sec, fps), "01:02:03:10");
    }

    #[test]
    fn mtc_quarter_and_full_frames() {
        let mut tc = Timecode::default();
        // 01:00:10:05 at 25 fps (rate code 1)
        let (h, m, s, f, rate) = (1u8, 0u8, 10u8, 5u8, 1u8);
        let pieces = [f & 0xF, f >> 4, s & 0xF, s >> 4, m & 0xF, m >> 4, h & 0xF, (h >> 4) | (rate << 1)];
        for (i, p) in pieces.iter().enumerate() {
            assert!(tc.feed_mtc(&[0xF1, ((i as u8) << 4) | p]));
        }
        let (sec, _) = tc.now().unwrap();
        assert_eq!(tc_text(sec, 25.0), "01:00:10:07");
        assert!(tc.feed_mtc(&[0xF0, 0x7F, 0x7F, 0x01, 0x01, (1 << 5) | 2, 30, 0, 0, 0xF7]));
        let (sec, running) = tc.now().unwrap();
        assert_eq!(tc_text(sec, 25.0), "02:30:00:00");
        assert!(!running);
        assert_eq!(parse_tc("01:00:10:05", 25.0).map(|v| tc_text(v, 25.0)), Some("01:00:10:05".into()));
    }
}
