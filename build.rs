//! Windows can't overwrite a program that is running, so a build fails while the app is open.
//! A running program can still be renamed: before each build, move a running copy aside
//! (it keeps working) and tidy up older copies that are no longer in use.

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=gpu-exports.def");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        free_running_exe();
        // Laptops with two graphics chips start programs on the weaker built-in one; these two
        // exported values (see main.rs) ask the NVIDIA / AMD drivers for the powerful card.
        let def = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default()).join("gpu-exports.def");
        // only the app itself has these values (not the MCP server program)
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bin=videopizza=/DEF:{}", def.display());
        } else {
            println!("cargo:rustc-link-arg-bin=videopizza={}", def.display());
        }
        embed_icon();
    }
}

/// Put assets/videopizza.ico inside VideoPizza.exe, so Explorer, the Desktop and shortcuts show
/// the pizza. Uses the resource compiler of the toolchain (windres for GNU, rc for MSVC); without
/// one the program still builds, just with Windows' standard program icon.
fn embed_icon() {
    let dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let ico = dir.join("assets").join("videopizza.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    if !ico.exists() {
        println!("cargo:warning=assets/videopizza.ico non trovato: il programma non avrà l'icona");
        return;
    }
    let Ok(out) = std::env::var("OUT_DIR") else { return };
    let out = std::path::PathBuf::from(out);
    let rc = out.join("videopizza.rc");
    let path = ico.display().to_string().replace('\\', "/");
    if std::fs::write(&rc, format!("1 ICON \"{path}\"\n")).is_err() {
        return;
    }
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let (obj, ok) = if msvc {
        let res = out.join("videopizza.res");
        let ok = std::process::Command::new("rc").arg("/nologo").arg("/fo").arg(&res).arg(&rc).status().map(|s| s.success()).unwrap_or(false);
        (res, ok)
    } else {
        let o = out.join("videopizza-icon.o");
        let ok = std::process::Command::new("windres")
            .arg("--input-format=rc")
            .arg("--output-format=coff")
            .arg("-i")
            .arg(&rc)
            .arg("-o")
            .arg(&o)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        (o, ok)
    };
    if ok {
        println!("cargo:rustc-link-arg-bin=videopizza={}", obj.display());
    } else {
        println!("cargo:warning=compilatore di risorse (windres/rc) non trovato: il programma non avrà l'icona in Esplora file");
    }
}

fn free_running_exe() {
    let Ok(out) = std::env::var("OUT_DIR") else { return };
    // OUT_DIR is <target>/<profile>/build/<pkg>-<hash>/out (or .../build/<pkg>/<hash>/out):
    // the profile folder is the parent of the nearest folder called "build".
    let Some(profile) = std::path::Path::new(&out)
        .ancestors()
        .find(|p| p.file_name().map(|n| n == "build").unwrap_or(false))
        .and_then(|b| b.parent())
        .map(|p| p.to_path_buf())
    else {
        return;
    };
    let pkg = std::env::var("CARGO_PKG_NAME").unwrap_or_else(|_| "videopizza".into());
    // the app, and the MCP server program an assistant may keep running
    for name in [pkg.clone(), "videopizza-mcp".to_string()] {
        free_one(&profile, &name);
    }
}

fn free_one(profile: &std::path::Path, pkg: &str) {
    let exe = profile.join(format!("{pkg}.exe"));
    let moved = format!("{pkg}-in-uso-");

    // Old copies that were moved aside: delete those that are no longer running.
    if let Ok(rd) = std::fs::read_dir(&profile) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if (name.starts_with(&moved) || name.starts_with("palco-in-uso-")) && name.ends_with(".exe") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    if !exe.exists() {
        return;
    }
    // If the program can't be opened for writing, it is running: rename it out of the way.
    if std::fs::OpenOptions::new().write(true).open(&exe).is_err() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let _ = std::fs::rename(&exe, profile.join(format!("{moved}{stamp}.exe")));
    }
}
