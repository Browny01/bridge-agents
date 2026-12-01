# A small GTK app for desktop tests: a form with a text field, a password field and buttons.
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, GLib

w = Gtk.Window(title="Order Form")
w.set_default_size(420, 300)
w.move(60, 60)
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
box.set_border_width(12)
box.pack_start(Gtk.Label(label="Name:"), False, False, 0)
name = Gtk.Entry()
box.pack_start(name, False, False, 0)
box.pack_start(Gtk.Label(label="Password:"), False, False, 0)
pw = Gtk.Entry()
pw.set_visibility(False)
box.pack_start(pw, False, False, 0)
status = Gtk.Label(label="Not saved")
box.pack_start(status, False, False, 0)
row = Gtk.Box(spacing=8)
save = Gtk.Button(label="Save")
noop = Gtk.Button(label="Refresh")
delete = Gtk.Button(label="Delete record")
row.pack_start(save, True, True, 0)
row.pack_start(noop, True, True, 0)
row.pack_start(delete, True, True, 0)
box.pack_start(row, False, False, 0)


def on_save(_):
    status.set_text("Saved: " + name.get_text())


def on_delete(_):
    # Irreversible-looking, with no visible effect at all.
    pass


def rebuild():
    # Re-creates the Save button every 1.5 seconds (stale refs must be found again).
    global save
    row.remove(save)
    save = Gtk.Button(label="Save")
    save.connect("clicked", on_save)
    row.pack_start(save, True, True, 0)
    row.reorder_child(save, 0)
    save.show()
    return True


save.connect("clicked", on_save)
delete.connect("clicked", on_delete)
import os
if os.environ.get("FORM_REBUILD"):
    GLib.timeout_add(1500, rebuild)
w.add(box)
w.connect("destroy", Gtk.main_quit)
w.show_all()
Gtk.main()
