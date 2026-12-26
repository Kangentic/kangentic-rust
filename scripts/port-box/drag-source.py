"""A small window of another program, from which window-system.mjs drags a file: drag-source.py <file>

Python is in the image and GTK too, so it needs no library beside them.
"""
import ctypes
import pathlib
import sys

gtk = ctypes.CDLL("libgtk-3.so.0")
gobject = ctypes.CDLL("libgobject-2.0.so.0")
address = pathlib.Path(sys.argv[1]).resolve().as_uri().encode()

for function in (gtk.gtk_window_new, gtk.gtk_event_box_new):
    function.restype = ctypes.c_void_p


class Target(ctypes.Structure):
    _fields_ = [("target", ctypes.c_char_p), ("flags", ctypes.c_uint), ("info", ctypes.c_uint)]


BUTTON_1 = 1 << 8
COPY = 1 << 1

GiveData = ctypes.CFUNCTYPE(
    None, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint, ctypes.c_uint, ctypes.c_void_p
)


@GiveData
def give_data(_widget, _context, data, _info, _time, _user):
    addresses = (ctypes.c_char_p * 2)(address, None)
    gtk.gtk_selection_data_set_uris(ctypes.c_void_p(data), addresses)


gtk.gtk_init(None, None)
window = ctypes.c_void_p(gtk.gtk_window_new(1))
gtk.gtk_window_set_title(window, b"drag source")
gtk.gtk_window_move(window, 20, 1020)
gtk.gtk_window_set_default_size(window, 120, 120)
box = ctypes.c_void_p(gtk.gtk_event_box_new())
gtk.gtk_container_add(window, box)
gtk.gtk_drag_source_set(box, BUTTON_1, ctypes.byref(Target(b"text/uri-list", 0, 0)), 1, COPY)
gobject.g_signal_connect_data(box, b"drag-data-get", give_data, None, None, 0)
gtk.gtk_widget_show_all(window)
gtk.gtk_main()
