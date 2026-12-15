<p align="center"><img src="guide/img/icona.png" width="140" alt="VideoPizza"></p>

# VideoPizza

**Media server gratuito per spettacoli dal vivo**, per Windows: palco in 3D, timeline a battiti,
mapping su schermi LED e proiettori, uscite su display e in rete con NDI.

![VideoPizza](guide/img/01-stage.jpg)

## Cosa fa

- **Stage 3D**: schermi LED, superfici di proiezione e proiettori con il loro fascio, il pubblico.
  Sugli schermi vedi già il contenuto che stai programmando.
- **Timeline a battiti** (BPM, battute, sezioni, cue) con layer, keyframe, più tracce insieme,
  play/loop di sezione.
- **Layer**: video (anche HAP e 4K, decodifica sulla scheda video), immagini, audio, colori,
  gradienti, strobo, chevron, pattern di test, rumore, caleidoscopio, **ingressi live** (schede
  di acquisizione, webcam) e **ingressi NDI**.
- **Mapping**: uscite virtuali fatte di regioni, con keystone, warp e point correction; video
  spalmato su più schermi.
- **Uscite**: a tutto schermo sui display collegati e in rete come sorgenti **NDI**.
- **Timecode** MTC e LTC, **controllo MIDI** con apprendimento.
- **Show mode**: blocca il computer sullo spettacolo (niente notifiche, standby o Alt+Tab).
- **Chat con Claude** e server **MCP** (`videopizza-mcp.exe`): comandi a parole, dal caricare
  i video di una cartella al creare schermi e uscite.

La guida completa con le immagini è in [`guide/Guida VideoPizza.pdf`](guide/Guida%20VideoPizza.pdf).

## Scaricare e usare

Il programma non va installato: VideoPizza.exe, con accanto `ffmpeg.exe` e `ffprobe.exe` per
leggere video e audio (da [ffmpeg.org](https://ffmpeg.org/download.html), per esempio le build di
[gyan.dev](https://www.gyan.dev/ffmpeg/builds/)).

Facoltativi:
- [NDI Tools](https://ndi.video/tools/) per mandare e ricevere video in rete;
- [Claude Code](https://claude.com/claude-code) per la Chat con Claude.

Serve Windows 10 o 11 a 64 bit, con una scheda video che supporti OpenGL 3.3.

## Compilare

Serve [Rust](https://rustup.rs) (stabile). Con la toolchain GNU (`x86_64-pc-windows-gnu`) o MSVC:

```
cargo build --release
```

Escono `target/release/videopizza.exe` (il programma) e `target/release/videopizza-mcp.exe`
(il server MCP). Mettici accanto `ffmpeg.exe` e `ffprobe.exe`.
L'icona viene inserita nel programma con `windres` (GNU) o `rc` (MSVC); senza, il programma si
compila lo stesso.

`dist/pacchetto.ps1` prepara una cartella pronta da regalare (programma, FFmpeg, guida,
spettacolo di esempio, media di prova) e il suo zip.

### Come è fatto il codice

| File | Cosa contiene |
|---|---|
| `src/app.rs` | finestra principale, menu, stato del programma |
| `src/model.rs`, `src/fields.rs` | spettacolo, tracce, layer e i loro valori |
| `src/timeline.rs`, `src/editors.rs` | timeline e finestre dei layer |
| `src/gpu.rs`, `src/render.rs` | disegno sulla scheda video (OpenGL) e sul processore |
| `src/view3d.rs`, `src/stage_menu.rs` | palco 3D e proprietà degli oggetti |
| `src/outputs.rs`, `src/warp.rs`, `src/displays.rs` | mapping, deformazioni, uscite sui display |
| `src/video.rs`, `src/hap.rs`, `src/media.rs`, `src/audio.rs` | lettura di video, HAP, immagini e audio |
| `src/live.rs`, `src/ndi.rs` | ingressi live, invio e ricezione NDI |
| `src/control.rs`, `src/midi.rs` | timecode e MIDI |
| `src/remote*.rs`, `src/bin/videopizza-mcp.rs`, `src/chat.rs` | controllo da Claude (MCP) e chat |

Le prove si fanno con interruttori `PALCO_*` e `--screenshot <file.png>` (vedi `guide/shots.ps1`
e gli script in `tools/`).

## Prove automatiche e release

* `cargo test` esegue le prove (modello, timeline, warp, timecode, file per la chat, protocollo MCP).
* Il workflow **Prove** (`.github/workflows/prove.yml`) compila e prova il codice a ogni push e
  a ogni pull request.
* Pubblicando una *Release* su GitHub con un tag come `v0.2.0`, il workflow **Release** compila,
  prova e allega lo zip pronto all'uso (`dist/release.ps1`: programma, FFmpeg, guida, esempio e
  media di prova). Si può provare lo stesso pacchetto in locale con `tools/release_test.ps1`.

## Contribuire

Segnalazioni e proposte sono benvenute nelle *Issues*; per le modifiche apri una *Pull request*.
Scrivi in italiano o in inglese.

## Licenza

VideoPizza è software libero con licenza **GNU GPL v3 o successiva** (vedi [LICENSE](LICENSE)):
puoi usarlo, studiarlo, modificarlo e ridistribuirlo, e chi distribuisce versioni modificate deve
pubblicarne il codice con la stessa licenza.

FFmpeg è un progetto separato con la sua licenza e non è incluso in questo repository.
NDI® è un marchio registrato di Vizrt NDI AB; VideoPizza usa il runtime NDI installato sul
computer e non ne include i file.
