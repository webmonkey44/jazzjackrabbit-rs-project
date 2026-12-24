#!/usr/bin/env python3
"""Key presses into an X window by title, through XTest (std only: ctypes on libX11/libXtst).

    xkeys.py [--last] TITLE "down Right; wait 1.5; up Right; tap Control_L; text hello; tap Return"

Commands: down KEY, up KEY, tap KEY, wait SECONDS, text STRING (letters, digits, space), hold KEY SECONDS,
shot FILE (ImageMagick import of the window).
KEY is an X keysym name (Left, Right, Up, Down, space, Control_L, Shift_L, Return, Escape, t, ...).
The window whose name contains TITLE gets focus first (--last: the last such window; --newest: the one of the
newest process, e.g. the second game started).
"""
import ctypes, ctypes.util, sys, time

x11 = ctypes.CDLL(ctypes.util.find_library("X11"))
xt = ctypes.CDLL(ctypes.util.find_library("Xtst"))
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
x11.XDefaultRootWindow.restype = ctypes.c_ulong
x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
x11.XStringToKeysym.restype = ctypes.c_ulong
x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
x11.XKeysymToKeycode.restype = ctypes.c_ubyte
x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
x11.XQueryTree.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_ulong),
                           ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)), ctypes.POINTER(ctypes.c_uint)]
x11.XFetchName.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_char_p)]
x11.XSetInputFocus.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_ulong]
x11.XRaiseWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
x11.XFlush.argtypes = [ctypes.c_void_p]
x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
x11.XGetInputFocus.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_int)]
x11.XQueryTree.restype = ctypes.c_int
xt.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]


class ClientMessage(ctypes.Structure):
    _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("send_event", ctypes.c_int),
                ("display", ctypes.c_void_p), ("window", ctypes.c_ulong), ("message_type", ctypes.c_ulong),
                ("format", ctypes.c_int), ("data", ctypes.c_long * 5)]


class XEvent(ctypes.Union):
    _fields_ = [("xclient", ClientMessage), ("pad", ctypes.c_long * 24)]


x11.XInternAtom.restype = ctypes.c_ulong
x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
x11.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long, ctypes.POINTER(XEvent)]


def activate(d, win):
    """Ask the window manager to activate the window (EWMH _NET_ACTIVE_WINDOW, source = pager)."""
    ev = XEvent()
    ev.xclient.type = 33  # ClientMessage
    ev.xclient.send_event = 1
    ev.xclient.window = win
    ev.xclient.message_type = x11.XInternAtom(d, b"_NET_ACTIVE_WINDOW", 0)
    ev.xclient.format = 32
    ev.xclient.data[0] = 2
    ev.xclient.data[1] = 0
    mask = (1 << 19) | (1 << 20)  # SubstructureNotify | SubstructureRedirect
    x11.XSendEvent(d, x11.XDefaultRootWindow(d), 0, mask, ctypes.byref(ev))


x11.XGetWindowProperty.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_long, ctypes.c_long, ctypes.c_int,
                                   ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_int),
                                   ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_ulong),
                                   ctypes.POINTER(ctypes.POINTER(ctypes.c_ubyte))]


def wm_pid(d, w):
    t = ctypes.c_ulong(); f = ctypes.c_int(); n = ctypes.c_ulong(); after = ctypes.c_ulong()
    data = ctypes.POINTER(ctypes.c_ubyte)()
    atom = x11.XInternAtom(d, b"_NET_WM_PID", 0)
    if x11.XGetWindowProperty(d, w, atom, 0, 1, 0, 6, ctypes.byref(t), ctypes.byref(f), ctypes.byref(n),
                              ctypes.byref(after), ctypes.byref(data)) == 0 and n.value:
        return ctypes.cast(data, ctypes.POINTER(ctypes.c_ulong))[0]
    return 0


def windows(d, w, out):
    root = ctypes.c_ulong(); parent = ctypes.c_ulong(); kids = ctypes.POINTER(ctypes.c_ulong)(); n = ctypes.c_uint()
    if not x11.XQueryTree(d, w, ctypes.byref(root), ctypes.byref(parent), ctypes.byref(kids), ctypes.byref(n)):
        return
    for i in range(n.value):
        k = kids[i]
        name = ctypes.c_char_p()
        if x11.XFetchName(d, k, ctypes.byref(name)) and name.value:
            out.append((k, name.value.decode("latin-1")))
        windows(d, k, out)


def main():
    args = sys.argv[1:]
    last = False
    newest = False
    if args and args[0] == "--last":
        last = True; args = args[1:]
    oldest = False
    if args and args[0] == "--newest":
        newest = True; args = args[1:]
    if args and args[0] == "--oldest":
        oldest = True; args = args[1:]
    title, script = args[0], args[1]
    d = x11.XOpenDisplay(None)
    if not d:
        sys.exit("no display")
    found = []
    windows(d, x11.XDefaultRootWindow(d), found)
    match = [w for w, n in found if title in n]
    if not match:
        sys.exit(f"no window with {title!r}")
    win = match[-1] if last else match[0]
    if newest:
        win = max(match, key=lambda w: wm_pid(d, w))
    if oldest:
        win = min(match, key=lambda w: wm_pid(d, w))
    print("windows:", [(hex(w), wm_pid(d, w)) for w in match], "->", hex(win))
    activate(d, win)
    x11.XRaiseWindow(d, win)
    x11.XSync(d, 0)
    time.sleep(0.5)
    x11.XSetInputFocus(d, win, 1, 0)
    x11.XSync(d, 0)
    time.sleep(0.3)

    def ours(w):
        # the focus may be a child of the game window
        while w and w != win:
            root = ctypes.c_ulong(); parent = ctypes.c_ulong(); kids = ctypes.POINTER(ctypes.c_ulong)(); n = ctypes.c_uint()
            if not x11.XQueryTree(d, w, ctypes.byref(root), ctypes.byref(parent), ctypes.byref(kids), ctypes.byref(n)):
                return False
            if parent.value == root.value:
                return False
            w = parent.value
        return w == win

    held = set()

    def key(name, down):
        # never type into another window: stop when the game lost focus
        f = ctypes.c_ulong(); rv = ctypes.c_int()
        x11.XGetInputFocus(d, ctypes.byref(f), ctypes.byref(rv))
        if down and not ours(f.value):
            for k in list(held):
                xt.XTestFakeKeyEvent(d, k, 0, 0)
            x11.XFlush(d)
            sys.exit(f"focus is not on the game window ({f.value:#x}), stopped")
        code = x11.XKeysymToKeycode(d, x11.XStringToKeysym(name.encode()))
        if not code:
            sys.exit(f"unknown key {name}")
        xt.XTestFakeKeyEvent(d, code, 1 if down else 0, 0)
        (held.add if down else held.discard)(code)
        x11.XFlush(d)

    for cmd in [c.strip() for c in script.split(";") if c.strip()]:
        op, _, rest = cmd.partition(" ")
        if op == "down":
            key(rest, True)
        elif op == "up":
            key(rest, False)
        elif op == "tap":
            key(rest, True); time.sleep(0.08); key(rest, False); time.sleep(0.05)
        elif op == "hold":
            k, s = rest.split()
            key(k, True); time.sleep(float(s)); key(k, False)
        elif op == "shot":
            import os, subprocess
            env = dict(os.environ); env.pop("LD_LIBRARY_PATH", None)
            subprocess.run(["import", "-window", hex(win), rest], env=env, stderr=subprocess.DEVNULL)
        elif op == "wait":
            time.sleep(float(rest))
        elif op == "text":
            for ch in rest:
                k = "space" if ch == " " else ch
                key(k, True); time.sleep(0.04); key(k, False); time.sleep(0.04)
        else:
            sys.exit(f"bad command {cmd}")
    x11.XSync(d, 0)


if __name__ == "__main__":
    main()
