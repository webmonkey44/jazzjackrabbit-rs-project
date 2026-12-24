#!/usr/bin/env python3
"""j2a.py FILE.j2a PALETTE_SOURCE.j2t OUT.png [anims]: decode a .j2a as
Jazz2 Resurrection's reader does and draw every frame of the first set"""
import sys, struct, zlib
from PIL import Image
d = open(sys.argv[1], 'rb').read()
hl = struct.unpack_from('<I', d, 8)[0]; n = struct.unpack_from('<i', d, 24)[0]
p = struct.unpack_from('<I', d, 28)[0]
_, ac, sc, fc, _ = struct.unpack_from('<4sBBHI', d, p)
L = struct.unpack_from('<8i', d, p + 12); q = p + 44; B = []
for i in range(4):
    B.append(zlib.decompress(d[q:q + L[2 * i]])); assert len(B[-1]) == L[2 * i + 1]; q += L[2 * i]
t = open(sys.argv[2], 'rb').read()
info = zlib.decompress(t[262:262 + struct.unpack_from('<I', t, 230)[0]])
pal = []
for i in range(256): pal += list(info[i * 4:i * 4 + 3])
fi = 0; imgs = []
want = set(int(x) for x in sys.argv[4].split(',')) if len(sys.argv) > 4 else None
for a in range(ac):
    cnt, fps, _ = struct.unpack_from('<HHI', B[0], 8 * a)
    for k in range(cnt):
        w, h, cx, cy, hx, hy, gx, gy, ia, ma = struct.unpack_from('<8hII', B[1], 24 * fi); fi += 1
        px = bytearray(w * h); r = ia + 4; got = 0; last = True
        while got < w * h:
            op = B[2][r]; r += 1
            if op < 0x80: got += op
            elif op == 0x80:
                left = w - got % w
                if got % w == 0 and not last: left = 0
                got += left
            else:
                c = op & 0x7F; px[got:got + c] = B[2][r:r + c]; r += c; got += c
            last = op == 0x80
        if want is None or a in want:
            im = Image.frombytes('P', (w, h), bytes(px[:w * h])); imgs.append((a, im))
print('anims', ac, 'frames', fc, 'decoded', fi)
SW = 640; x = y = rh = 0; c = Image.new('P', (SW, 2000), 0)
for a, im in imgs:
    if x + im.width > SW: x = 0; y += rh + 2; rh = 0
    c.paste(im, (x, y)); x += im.width + 2; rh = max(rh, im.height)
c = c.crop((0, 0, SW, y + rh)); c.putpalette(pal); c.save(sys.argv[3])
