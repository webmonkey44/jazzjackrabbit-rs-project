#!/usr/bin/env python3
"""Deterministic input script for exercising a level.
usage: mkbot.py SECONDS SEED > file.log   (use with --args "LAMEPLAY W L")
Menu: Enter@2s (New Game), Enter@4s (difficulty) - time based.
In level: events are scheduled by logic frame (60/s) counted from the
level's first frame checkpoint, so runs are CPU-speed independent."""
import os, sys, random
secs = float(sys.argv[1]); rnd = random.Random(int(sys.argv[2]))
ev = []
def key(t, sc, dur=0.08):
    ev.append((t, sc)); ev.append((t + dur, sc | 0x80))
key(2.0, 0x1c); key(4.0, 0x1c)
t = 6.5
RIGHT, LEFT, UP, DOWN = 0x4d, 0x4b, 0x48, 0x50
ACT = [0x2d, 0x2e, 0x2c, 0x36, 0x38, 0x39, 0x1d]   # configured action keys (v1.3 + shareware defaults)
while t < secs - 0.5:
    d = rnd.choice([RIGHT] * 6 + [LEFT] * 2 + [UP, DOWN])
    dur = rnd.uniform(0.3, 2.5)
    ev.append((t, d))
    tt = t + rnd.uniform(0.05, 0.4)
    while tt < t + dur:
        key(tt, rnd.choice(ACT), rnd.uniform(0.05, 0.5))
        tt += rnd.uniform(0.2, 0.9)
    t += dur
    ev.append((t, d | 0x80))
    t += rnd.uniform(0.0, 0.15)
print('# jazz input log v1 start_unix=811000000')
for tm, b in sorted(ev):
    if tm < 6.0:
        print(int(tm * 1e9), '%02x' % b)
    else:
        fr = 60 + int((tm - 6.5) * 60)        # ~1s of GET READY first
        # Keys land at the frame checkpoint itself (offset 0). An offset is
        # virtual time, which only original instructions advance, so with
        # Rust routines in between the same offset falls later in the
        # frame (a key could be read a frame later than in the original).
        # MKBOT_OFFSETS=1: old behaviour, 0-7 ms inside the frame.
        off = int(((tm * 1000) % 7) * 1e6) if os.environ.get('MKBOT_OFFSETS') else 0
        print('f', fr, off, '%02x' % b)
print('end', int(secs * 1e9))
