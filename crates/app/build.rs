//! Prepares the interface: the pages of the 1.x versions, with the few changes
//! they need.

use std::fs;
use std::path::Path;

fn main() {
    let root = Path::new("../..");
    let ui = Path::new("ui");
    for dir in ["dist", "assets"] {
        fs::create_dir_all(ui.join(dir)).expect("ui directory");
    }
    let copy = |from: &str, to: &str, edits: &[(&str, &str)]| {
        let source = root.join(from);
        println!("cargo::rerun-if-changed={}", source.display());
        let mut content = fs::read(&source).expect(from);
        if !edits.is_empty() {
            let mut text = String::from_utf8(content).expect(from);
            for (old, new) in edits {
                assert!(text.contains(old), "{from} no longer contains {old}");
                text = text.replace(old, new);
            }
            content = text.into_bytes();
        }
        // An unchanged file keeps its date, or it would be built every time
        let target = ui.join(to);
        if fs::read(&target).ok().as_ref() != Some(&content) {
            fs::write(target, content).expect(to);
        }
    };
    let connect = (
        "connect-src 'none'",
        "connect-src ipc: http://ipc.localhost",
    );
    copy("src/renderer.html", "dist/renderer.html", &[connect]);
    copy("src/update.html", "dist/update.html", &[connect]);
    let engine = ("Electron ${d.electron}", "Tauri ${d.electron}");
    copy("src/renderer.js", "dist/renderer.js", &[engine]);
    copy("src/update.js", "dist/update.js", &[]);
    copy("src/styles.css", "dist/styles.css", &[]);
    copy("src/update.css", "dist/update.css", &[]);
    copy("assets/icon.png", "assets/icon.png", &[]);

    tauri_build::build();
}
