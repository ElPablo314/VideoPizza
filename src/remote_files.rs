//! Files on this computer for the remote control (and so for the chat with Claude): browse a
//! folder, search media files by name, and gather the files to load as layers. Reading only:
//! nothing here writes, moves or deletes a file.

use crate::media::{kind_of, MediaKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Most entries a listing returns, and most files one load takes.
pub const MAX_LIST: usize = 1000;
pub const MAX_LOAD: usize = 200;
/// How deep a search below the folder goes.
const MAX_DEPTH: usize = 8;

/// The usual places to start from: the user's folders and the drives.
fn places() -> Value {
    let home = std::env::var("USERPROFILE").map(PathBuf::from).ok();
    let mut v = vec![];
    if let Some(h) = &home {
        for (name, sub) in [("Desktop", "Desktop"), ("Videos", "Videos"), ("Downloads", "Downloads"), ("Pictures", "Pictures"), ("Music", "Music"), ("Documents", "Documents")] {
            let p = h.join(sub);
            if p.is_dir() {
                v.push(json!({ "name": name, "path": p.to_string_lossy() }));
            }
        }
        // OneDrive keeps the Desktop and Documents elsewhere on some computers
        for sub in ["OneDrive\\Desktop", "OneDrive\\Documenti", "OneDrive\\Documents"] {
            let p = h.join(sub);
            if p.is_dir() {
                v.push(json!({ "name": sub.replace('\\', " › "), "path": p.to_string_lossy() }));
            }
        }
    }
    let drives: Vec<Value> = (b'A'..=b'Z')
        .map(|c| format!("{}:\\", c as char))
        .filter(|d| Path::new(d).is_dir())
        .map(|d| json!({ "name": format!("Drive {}", &d[..2]), "path": d }))
        .collect();
    v.extend(drives);
    json!({ "places": v, "hint": "Pass one of these paths in folder to see what it holds" })
}

/// Names compared so that "clip2" comes before "clip10".
fn natural_key(s: &str) -> Vec<(u8, u64, String)> {
    let mut out = vec![];
    let mut num = String::new();
    let mut txt = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_digit() {
            if !txt.is_empty() {
                out.push((1, 0, std::mem::take(&mut txt)));
            }
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((0, num.parse().unwrap_or(u64::MAX), std::mem::take(&mut num)));
            }
            txt.push(c);
        }
    }
    if !num.is_empty() {
        out.push((0, num.parse().unwrap_or(u64::MAX), num));
    }
    if !txt.is_empty() {
        out.push((1, 0, txt));
    }
    out
}

pub fn sort_natural(v: &mut [PathBuf]) {
    v.sort_by_key(|p| natural_key(&p.to_string_lossy()));
}

/// Which media kinds a request wants: "video", "image"/"picture", "audio" (Italian words too) (any, if not given).
fn kinds_wanted(a: &Value) -> Vec<MediaKind> {
    let words: Vec<String> = match a.get("kinds") {
        Some(Value::String(s)) => s.split([',', ' ']).filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect(),
        Some(Value::Array(v)) => v.iter().filter_map(|w| w.as_str()).map(|w| w.to_lowercase()).collect(),
        _ => vec![],
    };
    let mut out = vec![];
    for w in words {
        let k = match w.as_str() {
            "video" | "videos" | "filmati" => MediaKind::Video,
            "immagine" | "immagini" | "image" | "images" | "picture" | "pictures" | "photo" | "photos" | "foto" => MediaKind::Image,
            "audio" | "musica" | "suoni" | "sound" | "sounds" | "music" => MediaKind::Audio,
            _ => continue,
        };
        if !out.contains(&k) {
            out.push(k);
        }
    }
    if out.is_empty() {
        vec![MediaKind::Video, MediaKind::Image, MediaKind::Audio]
    } else {
        out
    }
}

/// The media files in `folder` (and below it with `recursive`) whose name holds `filter`,
/// sorted by name.
fn media_in(folder: &Path, recursive: bool, filter: &str, kinds: &[MediaKind], cap: usize) -> (Vec<PathBuf>, bool) {
    let filter = filter.to_lowercase();
    let mut found = vec![];
    let mut stack = vec![(folder.to_path_buf(), 0usize)];
    let mut cut = false;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut subdirs = vec![];
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if recursive && depth < MAX_DEPTH {
                    subdirs.push(p);
                }
            } else if let Some(k) = kind_of(&p.to_string_lossy()) {
                let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                if kinds.contains(&k) && (filter.is_empty() || name.contains(&filter)) {
                    if found.len() >= cap {
                        cut = true;
                        break;
                    }
                    found.push(p);
                }
            }
        }
        if cut {
            break;
        }
        sort_natural(&mut subdirs);
        for s in subdirs.into_iter().rev() {
            stack.push((s, depth + 1));
        }
    }
    sort_natural(&mut found);
    (found, cut)
}

/// "list_files": with no folder, the usual places; otherwise the subfolders and media files of
/// a folder (with recursive, every media file below it), optionally only names holding `filter`.
pub fn list(a: &Value) -> Result<Value, String> {
    let folder = a.get("folder").and_then(|f| f.as_str()).unwrap_or("").trim();
    if folder.is_empty() {
        return Ok(places());
    }
    let dir = Path::new(folder);
    if !dir.is_dir() {
        return Err(format!("folder not found: {folder}"));
    }
    let recursive = a.get("recursive").and_then(|r| r.as_bool()).unwrap_or(false);
    let filter = a.get("filter").and_then(|f| f.as_str()).unwrap_or("");
    let kinds = kinds_wanted(a);
    let durations = a.get("with_duration").and_then(|d| d.as_bool()).unwrap_or(false);
    let mut folders = vec![];
    if !recursive {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut v: Vec<PathBuf> = rd.flatten().filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false)).map(|e| e.path()).collect();
            sort_natural(&mut v);
            folders = v
                .iter()
                .filter(|p| !p.file_name().map(|n| n.to_string_lossy().starts_with('.') || n.to_string_lossy().starts_with('$')).unwrap_or(true))
                .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
                .collect();
        }
    }
    let (files, cut) = media_in(dir, recursive, filter, &kinds, MAX_LIST);
    let rows: Vec<Value> = files
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let s = p.to_string_lossy().to_string();
            let k = kind_of(&s).map(|k| k.label()).unwrap_or("");
            let mb = std::fs::metadata(p).map(|m| m.len() as f64 / 1_048_576.0).unwrap_or(0.0);
            let mut r = json!({ "path": s, "name": p.file_name().map(|n| n.to_string_lossy().to_string()), "kind": k, "size_mb": (mb * 10.0).round() / 10.0 });
            // a duration costs a look into the file: only for the first files
            if durations && i < 100 && k != "picture" {
                if let Some(d) = crate::media::duration(&s) {
                    r["seconds"] = json!((d * 100.0).round() / 100.0);
                }
            }
            r
        })
        .collect();
    let mut out = json!({ "folder": dir.to_string_lossy(), "folders": folders, "files": rows, "count": files.len() });
    if cut {
        out["truncated"] = json!(format!("only the first {MAX_LIST} files: use filter or a narrower folder"));
    }
    Ok(out)
}

/// The files an "add_files" request names: `files` (paths) and/or every media file of `folder`.
pub fn gather(a: &Value) -> Result<Vec<PathBuf>, String> {
    let mut out: Vec<PathBuf> = vec![];
    let mut missing = vec![];
    if let Some(list) = a.get("files").and_then(|f| f.as_array()) {
        for f in list.iter().filter_map(|f| f.as_str()) {
            let p = PathBuf::from(f);
            if p.is_file() {
                out.push(p);
            } else {
                missing.push(f.to_string());
            }
        }
    }
    if let Some(folder) = a.get("folder").and_then(|f| f.as_str()).filter(|f| !f.trim().is_empty()) {
        let dir = Path::new(folder);
        if !dir.is_dir() {
            return Err(format!("folder not found: {folder}"));
        }
        let recursive = a.get("recursive").and_then(|r| r.as_bool()).unwrap_or(false);
        let filter = a.get("filter").and_then(|f| f.as_str()).unwrap_or("");
        let (files, _) = media_in(dir, recursive, filter, &kinds_wanted(a), MAX_LOAD + 1);
        if files.is_empty() {
            return Err(format!("no video, picture or sound file in {folder}"));
        }
        out.extend(files);
    }
    if !missing.is_empty() {
        return Err(format!("files not found: {}", missing.join(", ")));
    }
    if out.is_empty() {
        return Err("give files (full paths) or folder".into());
    }
    if out.len() > MAX_LOAD {
        return Err(format!("too many files ({}): at most {MAX_LOAD} at a time; use filter or a narrower folder", out.len()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn natural_order() {
        let mut v: Vec<PathBuf> = ["clip10.mp4", "clip2.mp4", "Clip1.mp4"].iter().map(PathBuf::from).collect();
        super::sort_natural(&mut v);
        assert_eq!(v, ["Clip1.mp4", "clip2.mp4", "clip10.mp4"].iter().map(PathBuf::from).collect::<Vec<_>>());
    }

    #[test]
    fn kinds_in_words() {
        assert_eq!(kinds_wanted(&json!({ "kinds": "video" })), vec![MediaKind::Video]);
        assert_eq!(kinds_wanted(&json!({ "kinds": ["audio", "foto"] })), vec![MediaKind::Audio, MediaKind::Image]);
        assert_eq!(kinds_wanted(&json!({})).len(), 3);
    }

    /// A folder of empty media files in the temp folder, removed at the end.
    struct TempMedia(PathBuf);
    impl TempMedia {
        fn new(tag: &str) -> Self {
            let d = std::env::temp_dir().join(format!("vp-test-{tag}-{}", std::process::id()));
            std::fs::create_dir_all(d.join("sotto")).unwrap();
            for f in ["clip10.mp4", "clip2.mp4", "foto.png", "brano.mp3", "note.txt", "sotto/clip3.mov"] {
                std::fs::write(d.join(f), b"").unwrap();
            }
            TempMedia(d)
        }
    }
    impl Drop for TempMedia {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn names(v: &Value) -> Vec<String> {
        v["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn lists_media_only_in_name_order() {
        let t = TempMedia::new("list");
        let v = list(&json!({ "folder": t.0.to_string_lossy() })).unwrap();
        assert_eq!(names(&v), ["brano.mp3", "clip2.mp4", "clip10.mp4", "foto.png"]);
        assert_eq!(v["folders"], json!(["sotto"]));
        let v = list(&json!({ "folder": t.0.to_string_lossy(), "recursive": true, "filter": "clip", "kinds": "video" })).unwrap();
        // sorted by whole path: the files of a folder, then those of its subfolders
        assert_eq!(names(&v), ["clip2.mp4", "clip10.mp4", "clip3.mov"]);
    }

    #[test]
    fn without_a_folder_gives_the_places() {
        let v = list(&json!({})).unwrap();
        assert!(v["places"].as_array().map(|p| !p.is_empty()).unwrap_or(false));
    }

    #[test]
    fn gathers_files_and_refuses_missing_ones() {
        let t = TempMedia::new("gather");
        let got = gather(&json!({ "folder": t.0.to_string_lossy(), "kinds": "video" })).unwrap();
        assert_eq!(got.len(), 2);
        assert!(gather(&json!({ "files": [t.0.join("non-c-e.mp4").to_string_lossy()] })).unwrap_err().contains("not found"));
        assert!(gather(&json!({ "folder": t.0.join("manca").to_string_lossy() })).is_err());
        assert!(gather(&json!({})).is_err());
    }
}
