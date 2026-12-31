"""A window with a text field, saved to a file at every change."""
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gtk  # noqa: E402

window = Gtk.Window(title="paste-target")
view = Gtk.TextView()
window.add(view)
window.set_default_size(400, 200)


def save(buffer):
    text = buffer.get_text(buffer.get_start_iter(), buffer.get_end_iter(), True)
    with open(sys.argv[1], "w", encoding="utf-8") as f:
        f.write(text)


def on_key(_, event):
    # GTK 3 does not run its own shortcuts for the keyboard of wtype
    if event.keyval == Gdk.KEY_v and event.state & Gdk.ModifierType.CONTROL_MASK:
        view.emit("paste-clipboard")
        return True
    return False


view.get_buffer().connect("changed", save)
view.connect("key-press-event", on_key)
window.connect("destroy", Gtk.main_quit)
window.show_all()
Gtk.main()
