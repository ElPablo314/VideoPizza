//! Audio layers: each sound file is decoded once by FFmpeg (in the background, into memory, at
//! the sound card's rate) and mixed live on the default sound output, following the timeline:
//! every frame the app says which sounds should play and where; a sound more than 80 ms off is
//! moved back in step, volume changes glide so they never click.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

/// A sound decoded to interleaved stereo samples.
pub struct AudioClip {
    pub data: RwLock<Vec<f32>>,
    pub done: AtomicBool,
    pub error: Mutex<Option<String>>,
}

struct Voice {
    key: u64,
    path: String,
    clip: Arc<AudioClip>,
    /// Position in sample frames.
    pos: f64,
    gain: f32,
    target: f32,
    /// No longer wanted: fades out, then goes.
    dying: bool,
}

struct Mix {
    voices: Vec<Voice>,
    playing: bool,
}

pub struct Audio {
    _stream: Option<cpal::Stream>,
    mix: Arc<Mutex<Mix>>,
    pub rate: u32,
    clips: HashMap<String, Arc<AudioClip>>,
    pub error: Option<String>,
}

impl Audio {
    /// Open the default sound output (no sound, with the reason, when there is none).
    pub fn new() -> Audio {
        let mix = Arc::new(Mutex::new(Mix { voices: vec![], playing: false }));
        let mut a = Audio { _stream: None, mix: mix.clone(), rate: 48000, clips: HashMap::new(), error: None };
        let host = cpal::default_host();
        let Some(dev) = host.default_output_device() else {
            a.error = Some("Nessuna uscita audio trovata".into());
            return a;
        };
        let cfg = match dev.default_output_config() {
            Ok(c) => c,
            Err(e) => {
                a.error = Some(format!("Uscita audio non disponibile: {e}"));
                return a;
            }
        };
        a.rate = cfg.sample_rate().0;
        let channels = cfg.channels() as usize;
        let config: cpal::StreamConfig = cfg.config();
        let err = |e| eprintln!("audio: {e}");
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => dev.build_output_stream(&config, move |out: &mut [f32], _| fill(&mix, out, channels, |v| v), err, None),
            cpal::SampleFormat::I16 => dev.build_output_stream(&config, move |out: &mut [i16], _| fill(&mix, out, channels, |v| (v * 32767.0) as i16), err, None),
            cpal::SampleFormat::U16 => dev.build_output_stream(&config, move |out: &mut [u16], _| fill(&mix, out, channels, |v| ((v * 0.5 + 0.5) * 65535.0) as u16), err, None),
            f => {
                a.error = Some(format!("Formato audio non gestito: {f:?}"));
                return a;
            }
        };
        match stream {
            Ok(s) => {
                let _ = s.play();
                a._stream = Some(s);
            }
            Err(e) => a.error = Some(format!("Uscita audio non avviabile: {e}")),
        }
        a
    }

    /// The decoded sound of a file, decoding started the first time it is asked for.
    pub fn clip(&mut self, path: &str) -> Arc<AudioClip> {
        if let Some(c) = self.clips.get(path) {
            return c.clone();
        }
        let clip = Arc::new(AudioClip { data: RwLock::new(vec![]), done: AtomicBool::new(false), error: Mutex::new(None) });
        self.clips.insert(path.to_string(), clip.clone());
        let (c2, path, rate) = (clip.clone(), path.to_string(), self.rate);
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || {
                let Some(ffmpeg) = crate::video::find_tool("ffmpeg") else {
                    *c2.error.lock().unwrap() = Some("FFmpeg non trovato: serve per leggere l'audio".into());
                    c2.done.store(true, Ordering::Relaxed);
                    return;
                };
                let mut cmd = Command::new(ffmpeg);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000);
                }
                let child = cmd
                    .args(["-v", "error", "-nostdin", "-i", &path, "-vn", "-sn", "-f", "f32le", "-ac", "2", "-ar", &rate.to_string(), "-"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn();
                let mut child = match child {
                    Ok(c) => c,
                    Err(e) => {
                        *c2.error.lock().unwrap() = Some(format!("FFmpeg non avviabile: {e}"));
                        c2.done.store(true, Ordering::Relaxed);
                        return;
                    }
                };
                if let Some(mut out) = child.stdout.take() {
                    let mut buf = vec![0u8; 1 << 18];
                    let mut rest: Vec<u8> = vec![];
                    loop {
                        let n = match out.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        rest.extend_from_slice(&buf[..n]);
                        let whole = rest.len() / 4 * 4;
                        let samples: Vec<f32> = rest[..whole].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                        rest.drain(..whole);
                        c2.data.write().unwrap().extend_from_slice(&samples);
                    }
                }
                let _ = child.wait();
                if c2.data.read().unwrap().is_empty() {
                    *c2.error.lock().unwrap() = Some("Il file non contiene audio leggibile".into());
                }
                c2.done.store(true, Ordering::Relaxed);
            })
            .ok();
        clip
    }

    /// The sounds that should be heard now: (layer id, file, position in seconds, volume).
    pub fn sync(&mut self, wanted: &[(u64, String, f64, f32)], playing: bool) {
        let clips: Vec<Arc<AudioClip>> = wanted.iter().map(|w| self.clip(&w.1)).collect();
        let rate = self.rate as f64;
        let mut m = self.mix.lock().unwrap();
        m.playing = playing;
        for v in m.voices.iter_mut() {
            v.dying = true;
        }
        for (w, clip) in wanted.iter().zip(clips) {
            let at = w.2 * rate;
            match m.voices.iter_mut().find(|v| v.key == w.0 && v.path == w.1) {
                Some(v) => {
                    v.dying = false;
                    v.target = w.3;
                    // out of step (a jump, or the clocks drifting): move it back
                    if (v.pos - at).abs() > rate * 0.08 || !playing {
                        v.pos = at;
                    }
                }
                None => m.voices.push(Voice { key: w.0, path: w.1.clone(), clip, pos: at, gain: 0.0, target: w.3, dying: false }),
            }
        }
        for v in m.voices.iter_mut().filter(|v| v.dying) {
            v.target = 0.0;
        }
    }

    /// What is playing, for the self-test: rate, output ok, and each voice's file, second, gain.
    pub fn report(&self) -> String {
        let m = self.mix.lock().unwrap();
        let voices: Vec<String> = m
            .voices
            .iter()
            .map(|v| format!("{} a {:.2} s, volume {:.2}, campioni letti {}", v.path, v.pos / self.rate as f64, v.gain, v.clip.data.read().map(|d| d.len() / 2).unwrap_or(0)))
            .collect();
        format!("uscita audio: {} Hz, {}\nin riproduzione: {}\nvoci:\n{}\n", self.rate, if self._stream.is_some() { "aperta" } else { "non disponibile" }, m.playing, voices.join("\n"))
    }

    /// A problem with a sound file, to show once.
    pub fn take_error(&mut self) -> Option<String> {
        for c in self.clips.values() {
            if let Some(e) = c.error.lock().unwrap().take() {
                return Some(e);
            }
        }
        None
    }
}

/// The sound card asks for the next samples: mix every voice into them.
fn fill<T: Copy>(mix: &Mutex<Mix>, out: &mut [T], channels: usize, conv: impl Fn(f32) -> T) {
    let frames = out.len() / channels.max(1);
    let mut acc = vec![0f32; frames * 2];
    if let Ok(mut m) = mix.try_lock() {
        let playing = m.playing;
        // ~5 ms glide for volume changes
        let step = 1.0 / 240.0;
        for v in m.voices.iter_mut() {
            let data = v.clip.data.try_read();
            for f in 0..frames {
                let g = if playing { v.target } else { 0.0 };
                v.gain += (g - v.gain).clamp(-step, step);
                if playing {
                    if v.gain > 0.0 && v.pos >= 0.0 {
                        if let Ok(d) = &data {
                            let i = v.pos as usize * 2;
                            if i + 1 < d.len() {
                                acc[f * 2] += d[i] * v.gain;
                                acc[f * 2 + 1] += d[i + 1] * v.gain;
                            }
                        }
                    }
                    v.pos += 1.0;
                }
            }
        }
        m.voices.retain(|v| !(v.dying && v.gain <= 0.0));
    }
    for f in 0..frames {
        for c in 0..channels {
            let s = if channels == 1 {
                (acc[f * 2] + acc[f * 2 + 1]) * 0.5
            } else if c < 2 {
                acc[f * 2 + c]
            } else {
                0.0
            };
            out[f * channels + c] = conv(s.clamp(-1.0, 1.0));
        }
    }
}
