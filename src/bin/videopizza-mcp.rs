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
    let layer = json!({ "description": "Layer della traccia aperta: id (numero) o nome", "type": ["integer", "string"] });
    let mut list = vec![
        ("videopizza_status", "status", true, "Stato di VideoPizza: spettacolo, traccia aperta, posizione (battuta, secondi, timecode, sezione), play, Show mode (se attivo l'MCP è in sola lettura), fps delle uscite, uscite accese, timecode in ingresso.", json!({}), vec![]),
        ("list_tracks", "tracks", true, "Elenco delle tracce dello spettacolo (indice, nome, BPM, durata, se seguono il timecode, se suonano in sottofondo).", json!({}), vec![]),
        ("list_layers", "layers", true, "Layer della traccia aperta, dall'alto in basso: id, nome, tipo, inizio, durata, attivo ora, abilitato, muto, isolato.", json!({}), vec![]),
        ("get_layer", "layer", true, "Un layer con tutti i suoi valori attuali (chiave, etichetta, valore, se animato da keyframe).", json!({ "layer": layer }), vec!["layer"]),
        ("list_layer_fields", "fields", true, "I valori che ogni tipo di layer ha (chiave, etichetta, tipo, minimo/massimo o scelte): servono per set_layer_value.", json!({ "kind": { "type": "string", "description": "Solo questo tipo (Video, Colore, Gradiente, Strobo, Chevron, Pattern di test, Rumore, Caleidoscopio, Ingresso live, Ingresso NDI, Audio)" } }), vec![]),
        ("list_screens", "screens", true, "Schermi LED e superfici di proiezione del palco con tutti i valori (id, nome, tipo, posizione, rotazione, misure in metri, risoluzione, alfa, lato, master fade), i layer della traccia aperta che ci vanno e le uscite virtuali che li contengono.", json!({}), vec![]),
        ("list_outputs", "outputs", true, "Display collegati alla scheda video (accesi o no, cosa mostrano) e uscite virtuali (con stato NDI).", json!({}), vec![]),
        ("screenshot", "screenshot", true, "Un'immagine della finestra di VideoPizza adesso (Stage o Feed).", json!({}), vec![]),
        ("play", "play", false, "Avvia la riproduzione della traccia aperta.", json!({}), vec![]),
        ("stop", "stop", false, "Ferma la riproduzione.", json!({}), vec![]),
        ("goto", "goto", false, "Sposta la riproduzione: indica uno tra beat (battiti da 0), seconds, timecode (HH:MM:SS:FF) o bar (\"9.1\" = battuta 9, battito 1).", json!({ "beat": { "type": "number" }, "seconds": { "type": "number" }, "timecode": { "type": "string" }, "bar": { "type": "string" } }), vec![]),
        ("next_section", "next_section", false, "Salta alla sezione successiva.", json!({}), vec![]),
        ("prev_section", "prev_section", false, "Torna alla sezione precedente.", json!({}), vec![]),
        ("select_track", "select_track", false, "Apre una traccia nella timeline.", json!({ "track": { "type": ["integer", "string"], "description": "Indice o nome" } }), vec!["track"]),
        ("set_layer_value", "set_layer", false, "Cambia un valore di un layer (al cursore; se è animato aggiunge un keyframe). Numero per i valori numerici, testo per le scelte, [r,g,b,a] per i colori, [x,y] per posizione/scala, percorso per i file.", json!({ "layer": layer, "key": { "type": "string", "description": "Chiave del valore, es. opacity, brightness, speed, video, volume (vedi list_layer_fields)" }, "value": { "description": "Il nuovo valore" } }), vec!["layer", "key", "value"]),
        ("set_layer_flags", "layer_flags", false, "Muta, isola, abilita o disabilita un layer.", json!({ "layer": layer, "muted": { "type": "boolean" }, "isolated": { "type": "boolean" }, "enabled": { "type": "boolean" } }), vec!["layer"]),
        ("add_layer", "add_layer", false, "Crea un layer nella traccia aperta: da un file (video, immagine o audio, riconosciuto da solo e lungo quanto il file) oppure di un tipo (Video, Colore, Gradiente, Strobo, Chevron, Pattern di test, Rumore, Caleidoscopio, Ingresso live, Ingresso NDI, Audio). Per un ingresso: tipo Ingresso live o Ingresso NDI, poi set_layer_value device (\"NDI: COMPUTER (Sorgente)\" per NDI).", json!({ "file": { "type": "string", "description": "Percorso completo di un file" }, "kind": { "type": "string" }, "start_beat": { "type": "number", "description": "Inizio in battiti (di base: il cursore)" }, "row": { "type": "integer", "description": "Riga nella timeline, 0 = in alto" } }), vec![]),
        ("list_files", "files", true, "Sfoglia i file del computer (sola lettura). Senza folder: le cartelle di partenza (Desktop, Video, Download, Immagini, Musica, Documenti) e i dischi. Con folder: le sottocartelle e i file video, immagine e audio che contiene; con recursive anche quelli nelle sottocartelle (ricerca per nome con filter). Restituisce i percorsi completi da usare in add_files o add_layer.", json!({ "folder": { "type": "string", "description": "Percorso completo della cartella, es. C:\\Users\\Nome\\Videos" }, "recursive": { "type": "boolean", "description": "Cerca anche nelle sottocartelle" }, "filter": { "type": "string", "description": "Solo i file il cui nome contiene questo testo" }, "kinds": { "description": "Solo questi tipi: video, immagine, audio (testo o elenco)" }, "with_duration": { "type": "boolean", "description": "Aggiunge la durata in secondi (più lento)" } }), vec![]),
        ("add_files", "add_files", false, "Carica nella traccia aperta più file insieme, un layer per file (video e immagini → layer Video, audio → layer Audio, lunghi quanto il file): i file indicati in files e/o tutti i file multimediali di folder (in ordine di nome, al massimo 200). layout stack (di base) = tutti dallo stesso punto, uno per riga; sequence = uno dopo l'altro nel tempo.", json!({ "files": { "type": "array", "items": { "type": "string" }, "description": "Percorsi completi dei file" }, "folder": { "type": "string", "description": "Carica tutti i file multimediali di questa cartella" }, "recursive": { "type": "boolean", "description": "Con folder: anche le sottocartelle" }, "filter": { "type": "string", "description": "Con folder: solo i nomi che contengono questo testo" }, "kinds": { "description": "Con folder: solo video, immagine e/o audio" }, "layout": { "type": "string", "enum": ["stack", "sequence"] }, "start_beat": { "type": "number", "description": "Inizio in battiti (di base: il cursore)" }, "row": { "type": "integer", "description": "Riga nella timeline, 0 = in alto" } }), vec![]),
        ("delete_layer", "delete_layer", false, "Elimina un layer dalla traccia aperta.", json!({ "layer": layer }), vec!["layer"]),
        ("set_master_brightness", "master", false, "Luminosità generale di tutti gli schermi (0..1).", json!({ "value": { "type": "number", "minimum": 0, "maximum": 1 } }), vec!["value"]),
        ("set_screen_fade", "screen_fade", false, "Master fade di uno schermo (0..1).", json!({ "screen": { "type": ["integer", "string"], "description": "Id o nome dello schermo" }, "value": { "type": "number", "minimum": 0, "maximum": 1 } }), vec!["screen", "value"]),
        ("set_output", "output", false, "Accende o spegne un'uscita a tutto schermo su un display (vedi list_outputs per i nomi, es. \\\\.\\DISPLAY2).", json!({ "device": { "type": "string" }, "on": { "type": "boolean" } }), vec!["device", "on"]),
        ("set_ndi", "ndi", false, "Accende o spegne l'invio NDI di un'uscita virtuale.", json!({ "output": { "type": ["integer", "string"], "description": "Id o nome dell'uscita virtuale" }, "on": { "type": "boolean" } }), vec!["output", "on"]),
        ("save_show", "save", false, "Salva lo spettacolo.", json!({}), vec![]),
    ];
    list.extend(more_tools());
    list
}

/// Building and changing the show: stage, mapping, virtual outputs, tracks, cues, keyframes.
fn more_tools() -> Vec<(&'static str, &'static str, bool, &'static str, Value, Vec<&'static str>)> {
    let layer = json!({ "description": "Layer della traccia aperta: id (numero) o nome", "type": ["integer", "string"] });
    let screen = json!({ "type": ["integer", "string"], "description": "Id o nome dello schermo" });
    let projector = json!({ "type": ["integer", "string"], "description": "Id o nome del proiettore" });
    let vout = json!({ "type": ["integer", "string"], "description": "Id o nome dell'uscita virtuale" });
    let track = json!({ "type": ["integer", "string"], "description": "Indice o nome della traccia (di base: quella aperta)" });
    let v3 = |d: &str| json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": d });
    let v2 = |d: &str| json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": d });
    let v4 = |d: &str| json!({ "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4, "description": d });
    let screen_fields = || {
        json!({
            "name": { "type": "string" },
            "kind": { "type": "string", "description": "led (schermo LED, si illumina da solo) o projection (superficie di proiezione, mostra solo dove la illumina un proiettore)" },
            "offset": v3("Posizione del centro in metri [x, y, z] (y = altezza)"),
            "rotation": v3("Rotazione in gradi [x, y, z]"),
            "size": v2("Larghezza e altezza in metri"),
            "resolution": v2("Pixel [larghezza, altezza]"),
            "alpha": { "type": "number", "minimum": 0, "maximum": 1 },
            "content": { "description": "Lato che mostra il contenuto: 0/both, 1/front (solo davanti), 2/back (solo dietro)" },
            "master_fade": { "type": "number", "minimum": 0, "maximum": 1 }
        })
    };
    let projector_fields = || {
        json!({
            "name": { "type": "string" },
            "offset": v3("Posizione in metri [x, y, z]"),
            "rotation": v3("Rotazione in gradi [inclinazione, direzione, rollio]"),
            "colour": v3("Colore del fascio nella vista 3D [r, g, b] 0..1"),
            "render_mode": { "description": "Come si vede nella vista 3D: Invisible, Beam, Wire, Beam And Wire (o 0..3)" },
            "lumens": { "type": "number" },
            "fov": { "type": "number", "description": "Apertura orizzontale in gradi" },
            "throw": { "type": "number", "description": "Distanza di proiezione in metri" },
            "resolution": v2("Pixel dell'immagine del proiettore")
        })
    };
    let region_fields = || {
        json!({
            "input": v4("Parte della sorgente presa: [x, y, larghezza, altezza] in frazioni 0..1"),
            "output": v4("Dove va sull'uscita virtuale: [x, y, larghezza, altezza] in pixel"),
            "rotation": { "type": "integer", "minimum": 0, "maximum": 3, "description": "Quarti di giro in senso orario" },
            "flip_h": { "type": "boolean" },
            "flip_v": { "type": "boolean" },
            "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
            "deform": { "type": "object", "description": "Correzioni: keystone (bool) + corners [[dx,dy]x4 in pixel], warp (bool) + cols, rows, grid [[dx,dy]...], points_on (bool) + points [{at:[u,v], offset:[dx,dy], radius}]" }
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
    let pos = json!({ "beat": { "type": "number", "description": "Battito da 0" }, "bar": { "type": "string", "description": "\"9.1\" = battuta 9, battito 1" }, "seconds": { "type": "number" }, "timecode": { "type": "string" } });
    vec![
        // ---- stage
        ("list_projectors", "projectors", true, "Proiettori del palco con tutti i valori (posizione, rotazione, lumen, apertura, risoluzione) e le superfici che illuminano. source_id serve per le regioni delle uscite.", json!({}), vec![]),
        ("add_screen", "add_screen", false, "Crea uno schermo LED o una superficie di proiezione sul palco. Tutti i campi sono facoltativi (di base: LED 4×2,25 m, 1280×720, al centro). Con add_to_virtual_output lo mette anche in un'uscita virtuale (id/nome, oppure \"new\" per crearne una).", with(screen_fields(), json!({ "add_to_virtual_output": vout.clone() })), vec![]),
        ("update_screen", "update_screen", false, "Cambia uno schermo: solo i campi indicati (nome, tipo, posizione, rotazione, misure, risoluzione, alfa, lato del contenuto, master fade).", with(screen_fields(), json!({ "screen": screen.clone() })), vec!["screen"]),
        ("delete_screen", "delete_screen", false, "Elimina uno schermo (e le sue regioni nelle uscite virtuali).", json!({ "screen": screen.clone() }), vec!["screen"]),
        ("add_projector", "add_projector", false, "Crea un proiettore. Campi facoltativi.", projector_fields(), vec![]),
        ("update_projector", "update_projector", false, "Cambia un proiettore: solo i campi indicati.", with(projector_fields(), json!({ "projector": projector.clone() })), vec!["projector"]),
        ("delete_projector", "delete_projector", false, "Elimina un proiettore (e le sue regioni nelle uscite virtuali).", json!({ "projector": projector.clone() }), vec!["projector"]),
        ("set_stage", "set_stage", false, "Palco: misura del pavimento e quante persone di pubblico mostrare nella vista 3D.", json!({ "floor_size": v2("Pavimento [larghezza, profondità] in metri"), "people": { "type": "integer" } }), vec![]),
        // ---- layer mapping and editing
        ("set_layer_screens", "layer_screens", false, "Mappatura dei layer: su quali schermi va un layer. screens = \"all\" (tutti), \"none\" (nessuno) o un elenco di id/nomi; oppure add / remove per aggiungere o togliere schermi a quelli attuali.", json!({ "layer": layer.clone(), "screens": { "description": "\"all\", \"none\" o [schermi]" }, "add": { "description": "Schermo o elenco da aggiungere" }, "remove": { "description": "Schermo o elenco da togliere" } }), vec!["layer"]),
        ("update_layer", "update_layer", false, "Cambia nome, inizio (start_beat o bar), durata in battiti, riga nella timeline (0 = in alto, sopra a tutti), lucchetto o ancoraggio di un layer.", json!({ "layer": layer.clone(), "name": { "type": "string" }, "start_beat": { "type": "number" }, "bar": { "type": "string" }, "length_beats": { "type": "number" }, "row": { "type": "integer" }, "locked": { "type": "boolean" }, "anchored": { "type": "boolean" } }), vec!["layer"]),
        ("list_keyframes", "keyframes", true, "I keyframe di un layer (tutti i valori animati, o solo key). I tempi sono in battiti dall'inizio del layer.", json!({ "layer": layer.clone(), "key": { "type": "string" } }), vec!["layer"]),
        ("set_keyframe", "set_keyframe", false, "Mette (o cambia) un keyframe di un valore di un layer in un punto della traccia (di base: il cursore). Così il valore si anima.", with(pos.clone(), json!({ "layer": layer.clone(), "key": { "type": "string" }, "value": { "description": "Come in set_layer_value" } })), vec!["layer", "key", "value"]),
        ("clear_keyframes", "clear_keyframes", false, "Toglie l'animazione di un valore: resta fisso al valore che ha al cursore.", json!({ "layer": layer.clone(), "key": { "type": "string" } }), vec!["layer", "key"]),
        // ---- tracks and cues
        ("add_track", "add_track", false, "Crea una traccia (e la apre, se open non è false).", json!({ "name": { "type": "string" }, "bpm": { "type": "number" }, "length_beats": { "type": "number" }, "open": { "type": "boolean" } }), vec![]),
        ("update_track", "update_track", false, "Cambia una traccia: name, bpm, length_beats, quant (aggancio 0/1/4), opacity (0..1 sulle tracce sotto), tc_follow (segue il timecode), tc_start (secondi del timecode a cui parte).", json!({ "track": track.clone(), "name": { "type": "string" }, "bpm": { "type": "number" }, "length_beats": { "type": "number" }, "quant": { "type": "integer" }, "opacity": { "type": "number" }, "tc_follow": { "type": "boolean" }, "tc_start": { "type": "number" } }), vec![]),
        ("delete_track", "delete_track", false, "Elimina una traccia (non l'ultima rimasta).", json!({ "track": track.clone() }), vec!["track"]),
        ("move_track", "move_track", false, "Sposta una traccia in un'altra posizione dell'elenco.", json!({ "track": track.clone(), "to": { "type": "integer" } }), vec!["track", "to"]),
        ("list_cues", "cues", true, "Cue e sezioni di una traccia (indice, posizione, nota, se è una sezione e cosa fa alla fine).", json!({ "track": track.clone() }), vec![]),
        ("add_cue", "add_cue", false, "Aggiunge un cue (o, con section, l'inizio di una sezione) in un punto (di base: il cursore). at_end per le sezioni: Continua, Ferma, Ripeti.", with(pos.clone(), json!({ "track": track.clone(), "note": { "type": "string" }, "section": { "type": "boolean" }, "at_end": { "type": "string" } })), vec![]),
        ("update_cue", "update_cue", false, "Cambia un cue (indice da list_cues).", with(pos.clone(), json!({ "track": track.clone(), "index": { "type": "integer" }, "note": { "type": "string" }, "section": { "type": "boolean" }, "at_end": { "type": "string" } })), vec!["index"]),
        ("delete_cue", "delete_cue", false, "Elimina un cue (indice da list_cues).", json!({ "track": track.clone(), "index": { "type": "integer" } }), vec!["index"]),
        // ---- virtual outputs, regions, displays
        ("get_virtual_output", "virtual_output", true, "Un'uscita virtuale con tutte le sue regioni (indice, sorgente, parte presa, posizione in pixel, rotazione, correzioni) e i display che la mostrano.", json!({ "virtual_output": vout.clone() }), vec!["virtual_output"]),
        ("add_virtual_output", "add_virtual_output", false, "Crea un'uscita virtuale. Con screens / projectors ci mette quegli schermi o proiettori affiancati e la risoluzione si adatta (oppure indicala).", json!({ "name": { "type": "string" }, "resolution": v2("Pixel"), "screens": { "description": "Elenco di schermi" }, "projectors": { "description": "Elenco di proiettori" }, "ndi": { "type": "boolean" } }), vec![]),
        ("update_virtual_output", "update_virtual_output", false, "Cambia un'uscita virtuale: name, resolution, ndi, ndi_fps (25/30/50/60), ndi_half.", json!({ "virtual_output": vout.clone(), "name": { "type": "string" }, "resolution": v2("Pixel"), "ndi": { "type": "boolean" }, "ndi_fps": { "type": "integer" }, "ndi_half": { "type": "boolean" } }), vec!["virtual_output"]),
        ("delete_virtual_output", "delete_virtual_output", false, "Elimina un'uscita virtuale.", json!({ "virtual_output": vout.clone() }), vec!["virtual_output"]),
        ("add_region", "add_region", false, "Mappatura delle uscite: aggiunge a un'uscita virtuale una regione che prende uno schermo (screen) o l'immagine di un proiettore (projector). Di base tutta la sorgente, a misura 1:1, a destra delle altre.", with(region_fields(), json!({ "virtual_output": vout.clone(), "screen": screen.clone(), "projector": projector.clone() })), vec!["virtual_output"]),
        ("update_region", "update_region", false, "Cambia una regione (indice da get_virtual_output): parte presa, posizione/misura, rotazione, specchio, opacità, keystone/warp/punti, o la sorgente (screen / projector).", with(region_fields(), json!({ "virtual_output": vout.clone(), "region": { "type": "integer" }, "screen": screen.clone(), "projector": projector.clone() })), vec!["virtual_output", "region"]),
        ("delete_region", "delete_region", false, "Elimina una regione da un'uscita virtuale.", json!({ "virtual_output": vout.clone(), "region": { "type": "integer" } }), vec!["virtual_output", "region"]),
        ("assign_display", "assign_display", false, "Decide cosa mostra un display della scheda video: virtual_output (o 0 per niente), fit (Proporzioni, Riempi, Pixel 1:1), quality, e on per accenderlo/spegnerlo.", json!({ "device": { "type": "string", "description": "es. \\\\.\\DISPLAY2 (vedi list_outputs)" }, "virtual_output": vout.clone(), "fit": { "type": "string" }, "quality": { "type": "string" }, "on": { "type": "boolean" } }), vec!["device"]),
        // ---- the show
        ("update_show", "update_show", false, "Impostazioni dello spettacolo: name, fps (del progetto), output_fps (0 = refresh dello schermo, -1 = come il progetto), master_brightness, midi_port, ltc_device.", json!({ "name": { "type": "string" }, "fps": { "type": "number" }, "output_fps": { "type": "number" }, "master_brightness": { "type": "number" }, "midi_port": { "type": "string" }, "ltc_device": { "type": "string" } }), vec![]),
        ("get_show_data", "show_data", true, "Legge qualsiasi parte del file dello spettacolo come JSON, per percorso (es. \"stage\", \"tracks.0.layers.2\", \"feeds.1.regions.0.deform\", \"midi_maps\"). Senza path: tutto.", json!({ "path": { "type": "string" } }), vec![]),
        ("set_show_data", "set_show_data", false, "Cambia qualsiasi valore dello spettacolo per percorso (come get_show_data). Il valore viene controllato: se non va bene non cambia niente. Per ciò che non ha uno strumento dedicato (MIDI, ecc.).", json!({ "path": { "type": "string" }, "value": { "description": "Il nuovo valore (JSON)" } }), vec!["path", "value"]),
        ("undo", "undo", false, "Annulla l'ultima modifica (come Ctrl+Z).", json!({}), vec![]),
        ("redo", "redo", false, "Ripete la modifica annullata (come Ctrl+Y).", json!({}), vec![]),
        ("set_view", "set_view", false, "Mostra la vista Stage (3D) o Feed (uscite e mappatura).", json!({ "view": { "type": "string", "enum": ["Stage", "Feed"] } }), vec!["view"]),
        ("play_section", "play_section", false, "Suona la sezione dove si trova il cursore e si ferma alla sua fine.", json!({}), vec![]),
        ("loop_section", "loop_section", false, "Ripete in loop la sezione dove si trova il cursore.", json!({}), vec![]),
        ("open_show", "open_show", false, "Apre un file di spettacolo (.videopizza). Le modifiche non salvate di quello aperto si perdono.", json!({ "path": { "type": "string" } }), vec!["path"]),
        ("save_show_as", "save_show_as", false, "Salva lo spettacolo in un file (percorso completo).", json!({ "path": { "type": "string" } }), vec!["path"]),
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
        .ok_or("VideoPizza non è aperto (non trovo i dati di collegamento): aprilo e riprova")?;
    let port = info.get("port").and_then(|p| p.as_u64()).ok_or("dati di collegamento non validi")? as u16;
    let token = info.get("token").and_then(|t| t.as_str()).unwrap_or("");
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|_| "VideoPizza non risponde: è aperto?".to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(20)));
    let req = json!({ "token": token, "cmd": cmd, "args": args });
    writeln!(s, "{req}").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| format!("nessuna risposta: {e}"))?;
    let v: Value = serde_json::from_str(&line).map_err(|e| format!("risposta non valida: {e}"))?;
    if v.get("ok").and_then(|o| o.as_bool()) == Some(true) {
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    } else {
        Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("errore").to_string())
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
        return json!({ "content": [{ "type": "text", "text": format!("Strumento sconosciuto: {name}") }], "isError": true });
    };
    match ask(t.1, args) {
        Ok(r) if t.1 == "screenshot" => {
            let path = r.get("path").and_then(|p| p.as_str()).unwrap_or("");
            match std::fs::read(path) {
                Ok(bytes) => json!({ "content": [
                    { "type": "image", "data": base64(&bytes), "mimeType": "image/png" },
                    { "type": "text", "text": format!("Screenshot di VideoPizza ({}×{}), salvato in {path}", r["width"], r["height"]) }
                ] }),
                Err(e) => json!({ "content": [{ "type": "text", "text": format!("Screenshot non leggibile: {e}") }], "isError": true }),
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
            "instructions": "Controlla VideoPizza aperto su questo computer: riproduzione, tracce, layer e keyframe, schermi e proiettori del palco, mappatura dei layer sugli schermi (set_layer_screens), uscite virtuali e regioni (mappatura delle uscite), display, cue e impostazioni; get_show_data / set_show_data arrivano a qualsiasi valore. Leggi prima videopizza_status: se show_mode è vero, VideoPizza è in Show mode e accetta solo strumenti di lettura (stato, elenchi, screenshot). Ogni modifica si può annullare con undo. Dopo le modifiche visive uno screenshot aiuta a controllare il risultato."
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
        _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("metodo non gestito: {method}") } })),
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
            let props = props.as_object().unwrap_or_else(|| panic!("{name}: proprietà non sono un oggetto"));
            for r in req {
                assert!(props.contains_key(r), "{name}: «{r}» richiesto ma non descritto");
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
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("JSON non valido: {e}") } })),
        };
        if let Some(r) = reply {
            let _ = writeln!(out, "{r}");
            let _ = out.flush();
        }
    }
}
