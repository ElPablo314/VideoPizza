//! What kind of media a file is (video, picture, sound), from its extension, and how long it
//! lasts (asked of FFprobe once per file).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Image,
    Audio,
}

impl MediaKind {
    pub fn label(self) -> &'static str {
        match self {
            MediaKind::Video => "video",
            MediaKind::Image => "immagine",
            MediaKind::Audio => "audio",
        }
    }
}

pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "gif", "tif", "tiff", "webp", "tga"];
pub const AUDIO_EXTS: &[&str] = &["wav", "mp3", "aac", "m4a", "flac", "ogg", "oga", "opus", "aif", "aiff", "wma"];

fn ext(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The kind of a media file, or None when VideoPizza can't use it.
pub fn kind_of(path: &str) -> Option<MediaKind> {
    let e = ext(path);
    if crate::video::VIDEO_EXTS.contains(&e.as_str()) {
        Some(MediaKind::Video)
    } else if IMAGE_EXTS.contains(&e.as_str()) {
        Some(MediaKind::Image)
    } else if AUDIO_EXTS.contains(&e.as_str()) {
        Some(MediaKind::Audio)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_files_by_extension() {
        assert_eq!(kind_of("C:/a/clip.MP4"), Some(MediaKind::Video));
        assert_eq!(kind_of("clip.mov"), Some(MediaKind::Video));
        assert_eq!(kind_of("foto.JPG"), Some(MediaKind::Image));
        assert_eq!(kind_of("brano.flac"), Some(MediaKind::Audio));
        assert_eq!(kind_of("note.txt"), None);
        assert_eq!(kind_of("senza-estensione"), None);
    }
}

/// Length in seconds of a video or sound file (None if unknown).
pub fn duration(path: &str) -> Option<f64> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<f64>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(d) = cache.lock().unwrap().get(path) {
        return *d;
    }
    let d = (|| {
        let ffprobe = crate::video::find_tool("ffprobe")?;
        let mut c = std::process::Command::new(ffprobe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let out = c
            .args(["-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1", path])
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        let v: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        (v > 0.0).then_some(v)
    })();
    cache.lock().unwrap().insert(path.to_string(), d);
    d
}

/// Files Windows has on its clipboard (copied in Explorer with Ctrl+C), if any.
#[cfg(windows)]
pub fn clipboard_files() -> Vec<std::path::PathBuf> {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn DragQueryFileW(hdrop: *mut c_void, i: u32, buf: *mut u16, len: u32) -> u32;
    }
    const CF_HDROP: u32 = 15;
    let mut files = vec![];
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 || OpenClipboard(std::ptr::null_mut()) == 0 {
            return files;
        }
        let h = GetClipboardData(CF_HDROP);
        if !h.is_null() {
            let n = DragQueryFileW(h, 0xFFFF_FFFF, std::ptr::null_mut(), 0);
            for i in 0..n.min(256) {
                let len = DragQueryFileW(h, i, std::ptr::null_mut(), 0);
                let mut buf = vec![0u16; len as usize + 1];
                let got = DragQueryFileW(h, i, buf.as_mut_ptr(), buf.len() as u32);
                files.push(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..got as usize])));
            }
        }
        CloseClipboard();
    }
    files
}

#[cfg(not(windows))]
pub fn clipboard_files() -> Vec<std::path::PathBuf> {
    vec![]
}

/// Whether Ctrl+V has just been pressed (Windows doesn't tell the app when the clipboard holds
/// files instead of text, so the keys are read directly). `was` keeps the previous state.
#[cfg(windows)]
pub fn ctrl_v_pressed(was: &mut bool) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
    }
    let down = unsafe { (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0 && (GetAsyncKeyState(0x56) as u16 & 0x8000) != 0 };
    let pressed = down && !*was;
    *was = down;
    pressed
}

#[cfg(not(windows))]
pub fn ctrl_v_pressed(_was: &mut bool) -> bool {
    false
}
