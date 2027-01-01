//! Compiles the program of the interface (`crates/ui`) to WebAssembly, in
//! `ui/generated`, before the app that contains it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use wasm_bindgen_cli_support::Bindgen;

const TARGET: &str = "wasm32-unknown-unknown";

fn main() {
    build_interface();
    tauri_build::build();
}

fn build_interface() {
    let root = Path::new("../..");
    for path in [
        "crates/ui/src",
        "crates/ui/Cargo.toml",
        "Cargo.toml",
        "Cargo.lock",
    ] {
        println!("cargo::rerun-if-changed={}", root.join(path).display());
    }
    // Not the directory of this build: cargo has locked it
    let directory = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("interface");
    let status = Command::new(env::var_os("CARGO").unwrap())
        .args([
            "build",
            "--locked",
            "--package",
            "clipboardfilter-ui",
            "--lib",
        ])
        .args(["--target", TARGET, "--profile", "interface", "--target-dir"])
        .arg(&directory)
        .current_dir(root)
        // Options of this build, for another processor
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("cargo starts");
    assert!(
        status.success(),
        "the interface does not compile (is the target installed? rustup target add {TARGET})"
    );

    let program = directory.join(format!("{TARGET}/interface/clipboardfilter_ui.wasm"));
    let mut output = Bindgen::new()
        .input_path(program)
        .out_name("interface")
        .no_modules(true)
        .and_then(|b| b.typescript(false).generate_output())
        .expect("bindings of the interface");
    // Written by wasm-bindgen: what the browser needs to start the program
    let start = "wasm_bindgen({ module_or_path: 'generated/interface.wasm' });";
    let loader = format!("{}\n{start}\n", output.js());
    let generated = Path::new("ui/generated");
    fs::create_dir_all(generated).expect("directory of the interface");
    write(&generated.join("interface.js"), loader.as_bytes());
    write(
        &generated.join("interface.wasm"),
        &output.wasm_mut().emit_wasm(),
    );
}

/// An unchanged file keeps its date, or the app would be built every time.
fn write(path: &Path, content: &[u8]) {
    if fs::read(path).ok().as_deref() != Some(content) {
        fs::write(path, content).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }
}
