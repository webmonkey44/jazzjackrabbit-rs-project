#!/usr/bin/env python3
"""Render the last half-block ANSI frame of a terminal capture to PNG.
usage: ansi2png.py capture.out out.png"""
import sys, re
from PIL import Image
d = open(sys.argv[1], 'rb').read()
last = d[d.rfind(b'\x1b[H') + 3:].decode('utf8', 'replace')
rows = last.split('\r\n')
fg = bg = (0, 0, 0)
grid = []
for r in rows:
    line = []
    i = 0
    while i < len(r):
        m = re.match(r'\x1b\[([0-9;]*)m', r[i:])
        if m:
            p = [int(x) for x in m.group(1).split(';') if x]
            if len(p) >= 10 and p[0] == 38 and p[5] == 48:
                fg, bg = tuple(p[2:5]), tuple(p[7:10])
            i += m.end(); continue
        m = re.match(r'\x1b\[[0-9;?]*[A-Za-z]', r[i:])
        if m:
            i += m.end(); continue
        line.append((r[i], fg, bg)); i += 1
    if line: grid.append(line)
w = max(len(l) for l in grid); h = len(grid)
im = Image.new('RGB', (w, h * 2))
for y, l in enumerate(grid):
    for x, (ch, f, b) in enumerate(l):
        im.putpixel((x, 2 * y), f if ch == '▀' else b)
        im.putpixel((x, 2 * y + 1), b)
im.resize((w * 4, h * 8), Image.NEAREST).save(sys.argv[2])
