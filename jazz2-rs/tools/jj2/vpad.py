#!/usr/bin/env python3
"""Virtual gamepad through /dev/uinput (std only), for driving games that ignore XTest keys
(plain JJ2 1.24 under Wine reads input through DirectInput).

    vpad.py serve FIFO            create the pad, then run command lines written to FIFO (until "quit")
    vpad.py run "cmds"            create the pad, wait 2 s, run the commands, remove the pad

Commands (separated by ';'): down B, up B, tap B, hold B SECONDS, wait SECONDS, quit.
B is a button or direction: a b x y lb rb select start (buttons), left right up down (d-pad + stick).
Needs read/write access to /dev/uinput. The pad shows up as "jj2 test pad" (a generic USB id).
"""
import fcntl, os, struct, sys, time

UI_SET_EVBIT, UI_SET_KEYBIT, UI_SET_ABSBIT = 0x40045564, 0x40045565, 0x40045567
UI_DEV_SETUP, UI_ABS_SETUP, UI_DEV_CREATE, UI_DEV_DESTROY = 0x405C5503, 0x401C5504, 0x5501, 0x5502
EV_SYN, EV_KEY, EV_ABS = 0, 1, 3
BUTTONS = {"a": 0x130, "b": 0x131, "x": 0x133, "y": 0x134, "lb": 0x136, "rb": 0x137,
           "select": 0x13A, "start": 0x13B}
# direction -> (stick axis, hat axis, value sign)
DIRS = {"left": (0, 0x10, -1), "right": (0, 0x10, 1), "up": (1, 0x11, -1), "down": (1, 0x11, 1)}


class Pad:
    def __init__(self):
        self.fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        for ev in (EV_KEY, EV_ABS):
            fcntl.ioctl(self.fd, UI_SET_EVBIT, ev)
        for code in BUTTONS.values():
            fcntl.ioctl(self.fd, UI_SET_KEYBIT, code)
        for code, lo, hi in ((0, -32768, 32767), (1, -32768, 32767), (0x10, -1, 1), (0x11, -1, 1)):
            fcntl.ioctl(self.fd, UI_SET_ABSBIT, code)
            fcntl.ioctl(self.fd, UI_ABS_SETUP, struct.pack("<HHiiiiii", code, 0, 0, lo, hi, 0, 0, 0))
        name = b"jj2 test pad"
        fcntl.ioctl(self.fd, UI_DEV_SETUP, struct.pack("<HHHH80sI", 3, 0x1209, 0x0001, 1, name, 0))
        fcntl.ioctl(self.fd, UI_DEV_CREATE)

    def emit(self, typ, code, value):
        os.write(self.fd, struct.pack("<qqHHi", 0, 0, typ, code, value))
        os.write(self.fd, struct.pack("<qqHHi", 0, 0, EV_SYN, 0, 0))

    def set(self, b, pressed):
        if b in BUTTONS:
            self.emit(EV_KEY, BUTTONS[b], 1 if pressed else 0)
        elif b in DIRS:
            stick, hat, sign = DIRS[b]
            self.emit(EV_ABS, stick, sign * 32767 if pressed else 0)
            self.emit(EV_ABS, hat, sign if pressed else 0)
        else:
            raise SystemExit(f"unknown button {b}")

    def run(self, cmds):
        """Runs one command line; returns False on quit."""
        for c in cmds.split(";"):
            w = c.split()
            if not w:
                continue
            op = w[0]
            if op == "quit":
                return False
            if op == "wait":
                time.sleep(float(w[1]))
            elif op == "down":
                self.set(w[1], True)
            elif op == "up":
                self.set(w[1], False)
            elif op == "tap":
                self.set(w[1], True); time.sleep(0.08); self.set(w[1], False)
            elif op == "hold":
                self.set(w[1], True); time.sleep(float(w[2])); self.set(w[1], False)
            else:
                raise SystemExit(f"unknown command {op}")
        return True

    def close(self):
        fcntl.ioctl(self.fd, UI_DEV_DESTROY)
        os.close(self.fd)


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in ("serve", "run"):
        raise SystemExit(__doc__)
    pad = Pad()
    try:
        if sys.argv[1] == "run":
            time.sleep(2)
            pad.run(sys.argv[2])
            return
        path = sys.argv[2]
        if not os.path.exists(path):
            os.mkfifo(path)
        print("pad ready", flush=True)
        while True:
            with open(path) as f:  # blocks until a writer opens it
                for line in f:
                    if not pad.run(line):
                        return
    finally:
        pad.close()


if __name__ == "__main__":
    main()
