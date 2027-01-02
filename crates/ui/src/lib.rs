//! Interface of ClipboardFilter. The pages are in `crates/app/ui`; this crate,
//! compiled to WebAssembly, makes them work.
//!
//! It has no access to the system: it only reaches the app through the
//! commands of `crates/app/src/ipc.rs` (see `api.rs`).

mod api;
mod diagnostics;
mod dialogs;
mod dom;
mod filters;
mod form;
mod i18n;
mod library;
mod main_page;
mod settings;
mod shortcut;
mod state;
mod templates;
mod test_tab;
mod update_page;
mod updates;

use wasm_bindgen::prelude::wasm_bindgen;

/// Both windows load this program.
#[wasm_bindgen(start)]
fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&info.to_string().into());
    }));
    if dom::exists("filters-list") {
        wasm_bindgen_futures::spawn_local(main_page::start());
    } else {
        wasm_bindgen_futures::spawn_local(update_page::start());
    }
}
