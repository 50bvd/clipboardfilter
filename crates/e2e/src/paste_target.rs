//! A window with a text field, saved to a file at every change.

use std::path::Path;

use gtk::gdk::ModifierType;
use gtk::gdk::keys::constants::v as V;
use gtk::glib::Propagation;
use gtk::prelude::*;

pub const ARGUMENT: &str = "paste-target";

pub fn run(file: &Path) {
    gtk::init().expect("a display");
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title(ARGUMENT);
    window.set_default_size(400, 200);
    let view = gtk::TextView::new();
    window.add(&view);

    let file = file.to_owned();
    view.buffer().unwrap().connect_changed(move |buffer| {
        let (start, end) = buffer.bounds();
        let text = buffer.text(&start, &end, true).unwrap_or_default();
        std::fs::write(&file, text.as_str()).expect("file of the text");
    });
    // GTK 3 does not run its own shortcuts for the keyboard of wtype
    view.connect_key_press_event(|view, event| {
        if event.keyval() == V && event.state().contains(ModifierType::CONTROL_MASK) {
            view.emit_paste_clipboard();
            return Propagation::Stop;
        }
        Propagation::Proceed
    });
    window.connect_destroy(|_| gtk::main_quit());
    window.show_all();
    gtk::main();
}
