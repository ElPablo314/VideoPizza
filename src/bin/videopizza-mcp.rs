//! VideoPizza MCP server: Claude (or any MCP client) starts this program and talks to it over
//! standard input/output (JSON-RPC, MCP). Each tool call is passed to the VideoPizza that is
//! open on this computer, through its local port (127.0.0.1) with the secret code VideoPizza
//! writes to %APPDATA%\VideoPizza\remote.json. In VideoPizza's show mode only the reading tools
//! work: VideoPizza itself refuses every change.

// No console window of its own: it only talks through the pipes its client gives it (so no black
// window flashes when Claude Code starts it from VideoPizza's chat).
#![windows_subsystem = "windows"]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Duration;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// (tool name, VideoPizza command, reads only, description, input schema properties, required)
fn tools() -> Vec<(&'static str, &'static str, bool, &'static str, Value, Vec<&'static str>)> {
    let layer = json!({ "description": "Layer of the open track: id (number) or name", "type": ["integer", "string"] });
    let mut list = vec![
        ("videopizza_status", "status", true, "VideoPizza's status: show, open track, position (bar, seconds, timecode, section), playing, Show mode (when on, MCP is read-only), output fps, outputs on, incoming timecode.", json!({}), vec![]),
        ("list_tracks", "tracks", true, "The show's tracks (index, name, BPM, length, whether they follow the timecode, whether they play in the background).", json!({}), vec![]),
        ("list_layers", "layers", true, "Layers of the open track, top to bottom: id, name, kind, start, length, active now, enabled, muted, solo.", json!({}), vec![]),
        ("get_layer", "layer", true, "One layer with all its current values (key, label, value, whether keyframes animate it).", json!({ "layer": layer }), vec!["layer"]),
        ("list_layer_fields", "fields", true, "The values each layer kind has (key, label, type, minimum/maximum or choices): needed for set_layer_value.", json!({ "kind": { "type": "string", "description": "Only this kind (Video, Colour, Gradient, Strobe, Chevron, Test pattern, Noise, Kaleidoscope, Live input, NDI input, Audio)" } }), vec![]),
        ("list_screens", "screens", true, "The stage's LED screens and projection surfaces with all their values (id, name, kind, position, rotation, size in metres, resolution, alpha, side, master fade), the layers of the open track that go on them and the virtual outputs that hold them.", json!({}), vec![]),
        ("list_outputs", "outputs", true, "Displays connected to the graphics card (on or not, what they show) and virtual outputs (with NDI state).", json!({}), vec![]),
        ("screenshot", "screenshot", true, "A picture of the VideoPizza window now (Stage or Feed).", json!({}), vec![]),
        ("play", "play", false, "Starts playing the open track.", json!({}), vec![]),
        ("stop", "stop", false, "Stops playback.", json!({}), vec![]),
        ("goto", "goto", false, "Moves playback: give one of beat (beats from 0), seconds, timecode (HH:MM:SS:FF) or bar (\"9.1\" = bar 9, beat 1).", json!({ "beat": { "type": "number" }, "seconds": { "type": "number" }, "timecode": { "type": "string" }, "bar": { "type": "string" } }), vec![]),
        ("next_section", "next_section", false, "Jumps to the next section.", json!({}), vec![]),
        ("prev_section", "prev_section", false, "Goes back to the previous section.", json!({}), vec![]),
        ("select_track", "select_track", false, "Opens a track in the timeline.", json!({ "track": { "type": ["integer", "string"], "description": "Index or name" } }), vec!["track"]),
        ("set_layer_value", "set_layer", false, "Changes a layer's value (at the playhead; if it's animated it adds a keyframe). A number for numeric values, text for choices, [r,g,b,a] for colours, [x,y] for position/scale, a path for files.", json!({ "layer": layer, "key": { "type": "string", "description": "The value's key, e.g. opacity, brightness, speed, video, volume (see list_layer_fields)" }, "value": { "description": "The new value" } }), vec!["layer", "key", "value"]),
        ("set_layer_flags", "layer_flags", false, "Mutes, solos, enables or disables a layer.", json!({ "layer": layer, "muted": { "type": "boolean" }, "isolated": { "type": "boolean" }, "enabled": { "type": "boolean" } }), vec!["layer"]),
        ("add_layer", "add_layer", false, "Makes a layer in the open track: from a file (video, picture or sound, recognised by itself and as long as the file) or of a kind (Video, Colour, Gradient, Strobe, Chevron, Test pattern, Noise, Kaleidoscope, Live input, NDI input, Audio). For an input: kind Live input or NDI input, then set_layer_value device (\"NDI: COMPUTER (Source)\" for NDI).", json!({ "file": { "type": "string", "description": "Full path of a file" }, "kind": { "type": "string" }, "start_beat": { "type": "number", "description": "Start in beats (default: the playhead)" }, "row": { "type": "integer", "description": "Row in the timeline, 0 = top" } }), vec![]),
        ("list_files", "files", true, "Browses the computer's files (read-only). Without folder: the starting folders (Desktop, Videos, Downloads, Pictures, Music, Documents) and the drives. With folder: its subfolders and the video, picture and sound files it holds; with recursive also those in the subfolders (search by name with filter). Returns full paths to use in add_files or add_layer.", json!({ "folder": { "type": "string", "description": "Full path of the folder, e.g. C:\\Users\\Name\\Videos" }, "recursive": { "type": "boolean", "description": "Also search the subfolders" }, "filter": { "type": "string", "description": "Only files whose name holds this text" }, "kinds": { "description": "Only these kinds: video, picture, audio (text or list)" }, "with_duration": { "type": "boolean", "description": "Adds the length in seconds (slower)" } }), vec![]),
        ("add_files", "add_files", false, "Loads several files at once into the open track, one layer per file (videos and pictures → Video layers, sound → Audio layers, as long as the file): the files given in files and/or all the media files of folder (in name order, at most 200). layout stack (default) = all from the same point, one per row; sequence = one after another in time.", json!({ "files": { "type": "array", "items": { "type": "string" }, "description": "Full paths of the files" }, "folder": { "type": "string", "description": "Loads all the media files of this folder" }, "recursive": { "type": "boolean", "description": "With folder: the subfolders too" }, "filter": { "type": "string", "description": "With folder: only names that hold this text" }, "kinds": { "description": "With folder: only video, picture and/or audio" }, "layout": { "type": "string", "enum": ["stack", "sequence"] }, "start_beat": { "type": "number", "description": "Start in beats (default: the playhead)" }, "row": { "type": "integer", "description": "Row in the timeline, 0 = top" } }), vec![]),
        ("delete_layer", "delete_layer", false, "Deletes a layer from the open track.", json!({ "layer": layer }), vec!["layer"]),
        ("set_master_brightness", "master", false, "Master brightness of all the screens (0..1).", json!({ "value": { "type": "number", "minimum": 0, "maximum": 1 } }), vec!["value"]),
        ("set_screen_fade", "screen_fade", false, "A screen's master fade (0..1).", json!({ "screen": { "type": ["integer", "string"], "description": "Id or name of the screen" }, "value": { "type": "number", "minimum": 0, "maximum": 1 } }), vec!["screen", "value"]),
        ("set_output", "output", false, "Turns a full-screen output on a display on or off (see list_outputs for the names, e.g. \\\\.\\DISPLAY2).", json!({ "device": { "type": "string" }, "on": { "type": "boolean" } }), vec!["device", "on"]),
        ("set_ndi", "ndi", false, "Turns a virtual output's NDI sending on or off.", json!({ "output": { "type": ["integer", "string"], "description": "Id or name of the virtual output" }, "on": { "type": "boolean" } }), vec!["output", "on"]),
        ("save_show", "save", false, "Saves the show.", json!({}), vec![]),
    ];
    list.extend(more_tools());
    list
}

/// Building and changing the show: stage, mapping, virtual outputs, tracks, cues, keyframes.
fn more_tools() -> Vec<(&'static str, &'static str, bool, &'static str, Value, Vec<&'static str>)> {
    let layer = json!({ "description": "Layer of the open track: id (number) or name", "type": ["integer", "string"] });
    let screen = json!({ "type": ["integer", "string"], "description": "Id or name of the screen" });
    let projector = json!({ "type": ["integer", "string"], "description": "Id or name of the projector" });
    let vout = json!({ "type": ["integer", "string"], "description": "Id or name of the virtual output" });
    let track = json!({ "type": ["integer", "string"], "description": "Index or name of the track (default: the open one)" });
    let v3 = |d: &str| json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": d });
    let v2 = |d: &str| json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": d });
    let v4 = |d: &str| json!({ "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4, "description": d });
    let screen_fields = || {
        json!({
            "name": { "type": "string" },
            "kind": { "type": "string", "description": "led (LED screen, lights up by itself) or projection (projection surface, shows only where a projector lights it)" },
            "offset": v3("Position of the centre in metres [x, y, z] (y = height)"),
            "rotation": v3("Rotation in degrees [x, y, z]"),
            "size": v2("Width and height in metres"),
            "resolution": v2("Pixels [width, height]"),
            "alpha": { "type": "number", "minimum": 0, "maximum": 1 },
            "content": { "description": "Side showing the content: 0/both, 1/front (front only), 2/back (back only)" },
            "master_fade": { "type": "number", "minimum": 0, "maximum": 1 }
        })
    };
    let projector_fields = || {
        json!({
            "name": { "type": "string" },
            "offset": v3("Position in metres [x, y, z]"),
            "rotation": v3("Rotation in degrees [tilt, pan, roll]"),
            "colour": v3("Colour of the beam in the 3D view [r, g, b] 0..1"),
            "render_mode": { "description": "How it shows in the 3D view: Invisible, Beam, Wire, Beam And Wire (or 0..3)" },
            "lumens": { "type": "number" },
            "fov": { "type": "number", "description": "Horizontal field of view in degrees" },
            "throw": { "type": "number", "description": "Throw distance in metres" },
            "resolution": v2("Pixels of the projector's picture")
        })
    };
    let region_fields = || {
        json!({
            "input": v4("Part of the source taken: [x, y, width, height] in fractions 0..1"),
            "output": v4("Where it goes on the virtual output: [x, y, width, height] in pixels"),
            "rotation": { "type": "integer", "minimum": 0, "maximum": 3, "description": "Quarter turns clockwise" },
            "flip_h": { "type": "boolean" },
            "flip_v": { "type": "boolean" },
            "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
            "deform": { "type": "object", "description": "Corrections: keystone (bool) + corners [[dx,dy]x4 in pixels], warp (bool) + cols, rows, grid [[dx,dy]...], points_on (bool) + points [{at:[u,v], offset:[dx,dy], radius}]" }
        })
    };
    let with = |base: Value, extra: Value| {
        let mut b = base;
        if let (Some(m), Some(e)) = (b.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                m.insert(k.clone(), v.clone());
            }
        }
        b
    };
    let pos = json!({ "beat": { "type": "number", "description": "Beat from 0" }, "bar": { "type": "string", "description": "\"9.1\" = bar 9, beat 1" }, "seconds": { "type": "number" }, "timecode": { "type": "string" } });
    vec![
        // ---- stage
        ("list_projectors", "projectors", true, "The stage's projectors with all their values (position, rotation, lumens, field of view, resolution) and the surfaces they light. source_id is used for the outputs' regions.", json!({}), vec![]),
        ("add_screen", "add_screen", false, "Makes an LED screen or a projection surface on the stage. Every field is optional (default: LED 4×2.25 m, 1280×720, in the centre). With add_to_virtual_output it also puts it in a virtual output (id/name, or \"new\" to make one).", with(screen_fields(), json!({ "add_to_virtual_output": vout.clone() })), vec![]),
        ("update_screen", "update_screen", false, "Changes a screen: only the fields given (name, kind, position, rotation, size, resolution, alpha, content side, master fade).", with(screen_fields(), json!({ "screen": screen.clone() })), vec!["screen"]),
        ("delete_screen", "delete_screen", false, "Deletes a screen (and its regions in the virtual outputs).", json!({ "screen": screen.clone() }), vec!["screen"]),
        ("add_projector", "add_projector", false, "Makes a projector. Fields optional.", projector_fields(), vec![]),
        ("update_projector", "update_projector", false, "Changes a projector: only the fields given.", with(projector_fields(), json!({ "projector": projector.clone() })), vec!["projector"]),
        ("delete_projector", "delete_projector", false, "Deletes a projector (and its regions in the virtual outputs).", json!({ "projector": projector.clone() }), vec!["projector"]),
        ("set_stage", "set_stage", false, "Stage: floor size and how many audience people to show in the 3D view.", json!({ "floor_size": v2("Floor [width, depth] in metres"), "people": { "type": "integer" } }), vec![]),
        // ---- layer mapping and editing
        ("set_layer_screens", "layer_screens", false, "Layer mapping: which screens a layer goes on. screens = \"all\", \"none\" or a list of ids/names; or add / remove to add or take screens from the current ones.", json!({ "layer": layer.clone(), "screens": { "description": "\"all\", \"none\" or [screens]" }, "add": { "description": "Screen or list to add" }, "remove": { "description": "Screen or list to remove" } }), vec!["layer"]),
        ("update_layer", "update_layer", false, "Changes a layer's name, start (start_beat or bar), length in beats, row in the timeline (0 = top, above all), lock or anchor.", json!({ "layer": layer.clone(), "name": { "type": "string" }, "start_beat": { "type": "number" }, "bar": { "type": "string" }, "length_beats": { "type": "number" }, "row": { "type": "integer" }, "locked": { "type": "boolean" }, "anchored": { "type": "boolean" } }), vec!["layer"]),
        ("list_keyframes", "keyframes", true, "A layer's keyframes (all the animated values, or only key). Times are in beats from the start of the layer.", json!({ "layer": layer.clone(), "key": { "type": "string" } }), vec!["layer"]),
        ("set_keyframe", "set_keyframe", false, "Sets (or changes) a keyframe of a layer's value at a point of the track (default: the playhead). That animates the value.", with(pos.clone(), json!({ "layer": layer.clone(), "key": { "type": "string" }, "value": { "description": "As in set_layer_value" } })), vec!["layer", "key", "value"]),
        ("clear_keyframes", "clear_keyframes", false, "Removes a value's animation: it stays fixed at its value at the playhead.", json!({ "layer": layer.clone(), "key": { "type": "string" } }), vec!["layer", "key"]),
        // ---- tracks and cues
        ("add_track", "add_track", false, "Makes a track (and opens it, unless open is false).", json!({ "name": { "type": "string" }, "bpm": { "type": "number" }, "length_beats": { "type": "number" }, "open": { "type": "boolean" } }), vec![]),
        ("update_track", "update_track", false, "Changes a track: name, bpm, length_beats, quant (snap 0/1/4), opacity (0..1 over the tracks below), tc_follow (follows the timecode), tc_start (timecode seconds it starts at).", json!({ "track": track.clone(), "name": { "type": "string" }, "bpm": { "type": "number" }, "length_beats": { "type": "number" }, "quant": { "type": "integer" }, "opacity": { "type": "number" }, "tc_follow": { "type": "boolean" }, "tc_start": { "type": "number" } }), vec![]),
        ("delete_track", "delete_track", false, "Deletes a track (not the last one left).", json!({ "track": track.clone() }), vec!["track"]),
        ("move_track", "move_track", false, "Moves a track to another place in the list.", json!({ "track": track.clone(), "to": { "type": "integer" } }), vec!["track", "to"]),
        ("list_cues", "cues", true, "A track's cues and sections (index, position, note, whether it's a section and what it does at its end).", json!({ "track": track.clone() }), vec![]),
        ("add_cue", "add_cue", false, "Adds a cue (or, with section, the start of a section) at a point (default: the playhead). at_end for sections: Continue, Stop, Repeat.", with(pos.clone(), json!({ "track": track.clone(), "note": { "type": "string" }, "section": { "type": "boolean" }, "at_end": { "type": "string" } })), vec![]),
        ("update_cue", "update_cue", false, "Changes a cue (index from list_cues).", with(pos.clone(), json!({ "track": track.clone(), "index": { "type": "integer" }, "note": { "type": "string" }, "section": { "type": "boolean" }, "at_end": { "type": "string" } })), vec!["index"]),
        ("delete_cue", "delete_cue", false, "Deletes a cue (index from list_cues).", json!({ "track": track.clone(), "index": { "type": "integer" } }), vec!["index"]),
        // ---- virtual outputs, regions, displays
        ("get_virtual_output", "virtual_output", true, "A virtual output with all its regions (index, source, part taken, position in pixels, rotation, corrections) and the displays showing it.", json!({ "virtual_output": vout.clone() }), vec!["virtual_output"]),
        ("add_virtual_output", "add_virtual_output", false, "Makes a virtual output. With screens / projectors it puts those screens or projectors side by side and the resolution fits them (or give it).", json!({ "name": { "type": "string" }, "resolution": v2("Pixel"), "screens": { "description": "List of screens" }, "projectors": { "description": "List of projectors" }, "ndi": { "type": "boolean" } }), vec![]),
        ("update_virtual_output", "update_virtual_output", false, "Changes a virtual output: name, resolution, ndi, ndi_fps (25/30/50/60), ndi_half.", json!({ "virtual_output": vout.clone(), "name": { "type": "string" }, "resolution": v2("Pixel"), "ndi": { "type": "boolean" }, "ndi_fps": { "type": "integer" }, "ndi_half": { "type": "boolean" } }), vec!["virtual_output"]),
        ("delete_virtual_output", "delete_virtual_output", false, "Deletes a virtual output.", json!({ "virtual_output": vout.clone() }), vec!["virtual_output"]),
        ("add_region", "add_region", false, "Output mapping: adds to a virtual output a region that takes a screen (screen) or a projector's picture (projector). By default the whole source, at 1:1 size, to the right of the others.", with(region_fields(), json!({ "virtual_output": vout.clone(), "screen": screen.clone(), "projector": projector.clone() })), vec!["virtual_output"]),
        ("update_region", "update_region", false, "Changes a region (index from get_virtual_output): part taken, position/size, rotation, mirroring, opacity, keystone/warp/points, or the source (screen / projector).", with(region_fields(), json!({ "virtual_output": vout.clone(), "region": { "type": "integer" }, "screen": screen.clone(), "projector": projector.clone() })), vec!["virtual_output", "region"]),
        ("delete_region", "delete_region", false, "Deletes a region from a virtual output.", json!({ "virtual_output": vout.clone(), "region": { "type": "integer" } }), vec!["virtual_output", "region"]),
        ("assign_display", "assign_display", false, "Decides what a graphics card display shows: virtual_output (or 0 for nothing), fit (Keep proportions, Fill, Pixel 1:1), quality, and on to turn it on/off.", json!({ "device": { "type": "string", "description": "e.g. \\\\.\\DISPLAY2 (see list_outputs)" }, "virtual_output": vout.clone(), "fit": { "type": "string" }, "quality": { "type": "string" }, "on": { "type": "boolean" } }), vec!["device"]),
        // ---- the show
        ("update_show", "update_show", false, "Show settings: name, fps (of the project), output_fps (0 = screen refresh rate, -1 = same as the project), master_brightness, midi_port, ltc_device.", json!({ "name": { "type": "string" }, "fps": { "type": "number" }, "output_fps": { "type": "number" }, "master_brightness": { "type": "number" }, "midi_port": { "type": "string" }, "ltc_device": { "type": "string" } }), vec![]),
        ("get_show_data", "show_data", true, "Reads any part of the show file as JSON, by path (e.g. \"stage\", \"tracks.0.layers.2\", \"feeds.1.regions.0.deform\", \"midi_maps\"). Without path: all of it.", json!({ "path": { "type": "string" } }), vec![]),
        ("set_show_data", "set_show_data", false, "Changes any value of the show by path (as get_show_data). The value is checked: if it isn't valid nothing changes. For what has no tool of its own (MIDI, etc.).", json!({ "path": { "type": "string" }, "value": { "description": "The new value (JSON)" } }), vec!["path", "value"]),
        ("undo", "undo", false, "Undoes the last change (like Ctrl+Z).", json!({}), vec![]),
        ("redo", "redo", false, "Redoes the undone change (like Ctrl+Y).", json!({}), vec![]),
        ("set_view", "set_view", false, "Shows the Stage view (3D) or Feed (outputs and mapping).", json!({ "view": { "type": "string", "enum": ["Stage", "Feed"] } }), vec!["view"]),
        ("play_section", "play_section", false, "Plays the section the playhead is in and stops at its end.", json!({}), vec![]),
        ("loop_section", "loop_section", false, "Loops the section the playhead is in.", json!({}), vec![]),
        ("open_show", "open_show", false, "Opens a show file (.videopizza). Unsaved changes of the open one are lost.", json!({ "path": { "type": "string" } }), vec!["path"]),
        ("save_show_as", "save_show_as", false, "Saves the show to a file (full path).", json!({ "path": { "type": "string" } }), vec!["path"]),
    ]
}

fn remote_file() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))?;
    Some(base.join("VideoPizza").join("remote.json"))
}

/// Ask the open VideoPizza; Ok(result) or Err(reason).
fn ask(cmd: &str, args: &Value) -> Result<Value, String> {
    let info: Value = remote_file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .ok_or("VideoPizza isn't open (can't find its connection data): open it and try again")?;
    let port = info.get("port").and_then(|p| p.as_u64()).ok_or("connection data not valid")? as u16;
    let token = info.get("token").and_then(|t| t.as_str()).unwrap_or("");
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|_| "VideoPizza doesn't answer: is it open?".to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(20)));
    let req = json!({ "token": token, "cmd": cmd, "args": args });
    writeln!(s, "{req}").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| format!("no answer: {e}"))?;
    let v: Value = serde_json::from_str(&line).map_err(|e| format!("invalid answer: {e}"))?;
    if v.get("ok").and_then(|o| o.as_bool()) == Some(true) {
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    } else {
        Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("error").to_string())
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn call_tool(name: &str, args: &Value) -> Value {
    let list = tools();
    let Some(t) = list.iter().find(|t| t.0 == name) else {
        return json!({ "content": [{ "type": "text", "text": format!("Unknown tool: {name}") }], "isError": true });
    };
    match ask(t.1, args) {
        Ok(r) if t.1 == "screenshot" => {
            let path = r.get("path").and_then(|p| p.as_str()).unwrap_or("");
            match std::fs::read(path) {
                Ok(bytes) => json!({ "content": [
                    { "type": "image", "data": base64(&bytes), "mimeType": "image/png" },
                    { "type": "text", "text": format!("Screenshot of VideoPizza ({}×{}), saved in {path}", r["width"], r["height"]) }
                ] }),
                Err(e) => json!({ "content": [{ "type": "text", "text": format!("Screenshot can't be read: {e}") }], "isError": true }),
            }
        }
        Ok(r) => json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&r).unwrap_or_default() }] }),
        Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
    }
}

fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned()?; // notifications get no answer
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or("2025-06-18"),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "videopizza", "title": "VideoPizza", "version": VERSION },
            "instructions": "Controls the VideoPizza open on this computer: playback, tracks, layers and keyframes, the stage's screens and projectors, mapping layers onto screens (set_layer_screens), virtual outputs and regions (output mapping), displays, cues and settings; get_show_data / set_show_data reach any value. Read videopizza_status first: if show_mode is true, VideoPizza is in Show mode and accepts only reading tools (status, lists, screenshots). Every change can be undone with undo. After visual changes a screenshot helps check the result."
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools().into_iter().map(|(name, _, ro, desc, props, req)| json!({
            "name": name,
            "description": desc,
            "inputSchema": { "type": "object", "properties": props, "required": req },
            "annotations": { "readOnlyHint": ro, "destructiveHint": name.starts_with("delete_") || name == "open_show" || name == "set_show_data", "openWorldHint": false }
        })).collect::<Vec<_>>() }),
        "tools/call" => {
            let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            call_tool(name, &args)
        }
        _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("method not handled: {method}") } })),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_names_are_unique_and_required_fields_exist() {
        let mut seen = std::collections::HashSet::new();
        for (name, cmd, _, desc, props, req) in tools() {
            assert!(seen.insert(name), "strumento ripetuto: {name}");
            assert!(!cmd.is_empty() && !desc.is_empty(), "{name}");
            let props = props.as_object().unwrap_or_else(|| panic!("{name}: properties aren't an object"));
            for r in req {
                assert!(props.contains_key(r), "{name}: “{r}” required but not described");
            }
        }
        assert!(seen.len() >= 60);
    }

    #[test]
    fn answers_the_protocol() {
        let r = handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).unwrap();
        assert_eq!(r["result"]["serverInfo"]["name"], "videopizza");
        let r = handle(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
        let list = r["result"]["tools"].as_array().unwrap();
        let get = |n: &str| list.iter().find(|t| t["name"] == n).cloned().unwrap();
        assert_eq!(get("list_files")["annotations"]["readOnlyHint"], true);
        assert_eq!(get("delete_layer")["annotations"]["destructiveHint"], true);
        assert_eq!(get("add_files")["annotations"]["readOnlyHint"], false);
        // notifications get no answer, unknown methods an error
        assert!(handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let r = handle(&json!({ "jsonrpc": "2.0", "id": 3, "method": "boh" })).unwrap();
        assert_eq!(r["error"]["code"], -32601);
    }
}

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        // some clients start the stream with a byte-order mark
        let line = line.trim_start_matches('\u{feff}');
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(line) {
            Ok(Value::Array(batch)) => {
                let r: Vec<Value> = batch.iter().filter_map(handle).collect();
                if r.is_empty() {
                    None
                } else {
                    Some(Value::Array(r))
                }
            }
            Ok(msg) => handle(&msg),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("invalid JSON: {e}") } })),
        };
        if let Some(r) = reply {
            let _ = writeln!(out, "{r}");
            let _ = out.flush();
        }
    }
}
