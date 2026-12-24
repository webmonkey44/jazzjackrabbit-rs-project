#!/usr/bin/env python3
"""Built-in text-mode font: a PSF1 console font (default Uni2-VGA16, by
Dmitry Bolkhovityanov, MIT-style licence) in CP437 order, 256 x 16 bytes,
as src/shared/vga16.bin. Same mapping as font.rs from_psf1."""
import gzip, re, sys
src = sys.argv[1] if len(sys.argv) > 1 else "/usr/share/consolefonts/Uni2-VGA16.psf.gz"
out = sys.argv[2] if len(sys.argv) > 2 else "src/shared/vga16.bin"
d = gzip.open(src).read()
assert d[0] == 0x36 and d[1] == 0x04 and d[3] == 16
mode = d[2]; n = 512 if mode & 1 else 256
glyphs = d[4:4 + n * 16]
m = {}
if mode & 2:
    p = 4 + n * 16
    for g in range(n):
        while p + 1 < len(d):
            u = d[p] | d[p + 1] << 8; p += 2
            if u == 0xFFFF: break
            if u != 0xFFFE: m.setdefault(u, g)
rs = open("src/shared/font.rs").read()
tbl = re.search(r"const CP437: \[u32; 256\] = \[(.*?)\];", rs, re.S).group(1)
cp = [int(x, 16) for x in re.findall(r"0x[0-9A-Fa-f]+", tbl)]
assert len(cp) == 256
res = bytearray()
for c in range(256):
    g = c if not m else m.get(cp[c], 0 if c == 0 else m.get(0x3F))
    row = bytes(glyphs[g * 16:g * 16 + 16]) if g is not None else bytes(16)
    if c in (0, 0x20, 0xFF): row = bytes(16)
    res += row
open(out, "wb").write(res)
print(out, len(res))
