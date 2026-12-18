"""One-shot layer-shell selector. The image is frozen before mapping any UI."""
import fcntl
import os
import subprocess
import sys
from pathlib import Path

import gi

gi.require_version("Gtk4LayerShell", "1.0")
from gi.repository import Gtk4LayerShell as Layer
gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk

os.environ.pop("LD_PRELOAD", None)
Gtk.init()
if not Layer.is_supported():
    print("Layer shell unavailable", file=sys.stderr)
    sys.exit(1)

dest, pointer_x, pointer_y = sys.argv[1:]
pointer_x, pointer_y = int(pointer_x), int(pointer_y)
runtime = Path(os.environ["XDG_RUNTIME_DIR"])
state = runtime / ("fliegen-shot-" + Path(os.environ["WAYLAND_DISPLAY"]).name)
lock = state.open("a+")
try:
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
except BlockingIOError:
    sys.exit(0)

loader = GdkPixbuf.PixbufLoader.new_with_type("pnm")
loader.write(subprocess.check_output(["/usr/bin/grim", "-t", "ppm", "-"]))
loader.close()
image = loader.get_pixbuf()
loop = GLib.MainLoop()
windows = []
show_pointer = False
dragging = moving = False
active = None


def redraw():
    for win in windows:
        win.queue_draw()


def draw_image(cr, g):
    Gdk.cairo_set_source_pixbuf(cr, image, -g.x, -g.y)
    cr.paint()
    if show_pointer and g.x <= pointer_x < g.x + g.width and g.y <= pointer_y < g.y + g.height:
        cr.save()
        cr.translate(pointer_x - g.x, pointer_y - g.y)
        cr.move_to(0, 0)
        for point in [(0, 20), (5, 15), (9, 23), (13, 21), (9, 13), (16, 13)]:
            cr.line_to(*point)
        cr.close_path()
        cr.set_source_rgb(0.06, 0.06, 0.08)
        cr.fill_preserve()
        cr.set_source_rgb(1, 1, 1)
        cr.set_line_width(1.5)
        cr.stroke()
        cr.restore()


def draw(_, cr, width, height, monitor):
    draw_image(cr, monitor.get_geometry())
    cr.rectangle(0, 0, width, height)
    if active == monitor:
        x, y, w, h = box
        cr.rectangle(x, y, w, h)
        cr.set_fill_rule(1)
    cr.set_source_rgba(0, 0, 0, .52)
    cr.fill()
    if active != monitor:
        return
    cr.rectangle(x - 1, y - 1, w + 2, h + 2)
    cr.set_line_width(2)
    cr.set_source_rgb(.55, .81, 1)
    cr.stroke()
    text = f"{w} × {h}    ЛКМ   Выделить     Ctrl+C   Копировать     Space   Сохранить     P   Курсор     Esc   Отмена"
    cr.select_font_face("sans-serif")
    cr.set_font_size(15)
    tw = cr.text_extents(text).width
    left = (width - tw) / 2
    top = 26 if y + h > height - 76 and y > 76 else height - 60
    cr.set_source_rgba(.06, .07, .1, .95)
    cr.rectangle(left - 16, top, tw + 32, 38)
    cr.fill()
    cr.set_source_rgb(.96, .97, 1)
    cr.move_to(left, top + 24)
    cr.show_text(text)


def press(gesture, x, y, monitor):
    global active, dragging, moving, start, box, origin
    origin = x, y
    active = monitor
    dragging, moving = True, False
    start = int(x), int(y)
    last[:] = start
    box = (*start, 1, 1)
    redraw()


def motion(_, dx, dy, monitor):
    x, y = origin[0] + dx, origin[1] + dy
    global start, box
    if not dragging or monitor != active:
        return
    g = active.get_geometry()
    x, y = max(0, min(int(x), g.width - 1)), max(0, min(int(y), g.height - 1))
    a, b = start
    if moving:
        dx = max(-box[0], min(x - last[0], g.width - box[0] - box[2]))
        dy = max(-box[1], min(y - last[1], g.height - box[1] - box[3]))
        start = a + dx, b + dy
        box = (box[0] + dx, box[1] + dy, *box[2:])
        last[:] = x, y
    else:
        box = min(a, x), min(b, y), abs(a - x) + 1, abs(b - y) + 1
        last[:] = x, y
    redraw()


def release(gesture, x, y, monitor):
    global dragging, moving
    motion(gesture, x, y, monitor)
    dragging = moving = False


def key(_, sym, code, mods):
    global moving, show_pointer
    copy = bool(mods & Gdk.ModifierType.CONTROL_MASK) and code == 54
    if sym == Gdk.KEY_Escape:
        loop.quit()
    elif code == 33:  # P, including on the Russian layout
        show_pointer = not show_pointer
        redraw()
    elif sym == Gdk.KEY_space and dragging:
        moving = True
    elif copy or sym in (Gdk.KEY_Return, Gdk.KEY_KP_Enter, Gdk.KEY_space):
        g = active.get_geometry()
        x, y, w, h = box
        region = image.new_subpixbuf(x + g.x, y + g.y, w, h)
        if show_pointer:
            import cairo
            surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, w, h)
            cr = cairo.Context(surface)
            cr.translate(-x, -y)
            draw_image(cr, g)
            region = Gdk.pixbuf_get_from_surface(surface, 0, 0, w, h)
        region.savev(dest, "png", [], [])
        lock.seek(0)
        lock.truncate()
        lock.write(" ".join(map(str, (g.x, g.y, *box))))
        lock.flush()
        print("copy" if copy else "save")
        loop.quit()
    return True


def key_up(_, sym, *_args):
    global moving
    if sym == Gdk.KEY_space:
        moving = False


last = [0, 0]
for monitor in Gdk.Display.get_default().get_monitors():
    g = monitor.get_geometry()
    if active is None or g.x <= pointer_x < g.x + g.width and g.y <= pointer_y < g.y + g.height:
        active = monitor
        box = g.width // 4, g.height // 4, g.width // 2, g.height // 2
        lock.seek(0)
        try:
            mx, my, x, y, w, h = map(int, lock.read().split())
            if (mx, my) == (g.x, g.y) and 0 <= x < x+w <= g.width and 0 <= y < y+h <= g.height:
                box = x, y, w, h
        except ValueError:
            pass
    win = Gtk.Window()
    win.set_decorated(False)
    Layer.init_for_window(win)
    Layer.set_namespace(win, "fliegen-screenshot")
    Layer.set_layer(win, Layer.Layer.OVERLAY)
    Layer.set_monitor(win, monitor)
    Layer.set_exclusive_zone(win, -1)
    Layer.set_keyboard_mode(win, Layer.KeyboardMode.EXCLUSIVE)
    for edge in (Layer.Edge.TOP, Layer.Edge.BOTTOM, Layer.Edge.LEFT, Layer.Edge.RIGHT):
        Layer.set_anchor(win, edge, True)
    area = Gtk.DrawingArea()
    area.set_draw_func(draw, monitor)
    drag = Gtk.GestureDrag()
    drag.set_button(1)
    drag.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
    drag.connect("drag-begin", press, monitor)
    drag.connect("drag-update", motion, monitor)
    drag.connect("drag-end", release, monitor)
    win.add_controller(drag)
    area.set_cursor_from_name("crosshair")
    keys = Gtk.EventControllerKey()
    keys.connect("key-pressed", key)
    keys.connect("key-released", key_up)
    win.add_controller(keys)
    win.set_child(area)
    windows.append(win)
    win.present()
loop.run()
