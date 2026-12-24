#!/usr/bin/env python3
"""Dump JJ1 SPRITES/MAINCHAR records (seg1:01BA LoadSprites)."""
import sys, struct
def recs(path, has_header):
    d = open(path, 'rb').read(); p = 0
    w = lambda: struct.unpack_from('<H', d, p)[0]
    n = w(); p += 2
    hx = hy = None
    if has_header:
        hx = d[p:p+n]; p += n; hy = d[p:p+n]; p += n
    out = []
    for i in range(n):
        if p >= len(d): break
        a = w(); p += 2
        if a == 0xFFFF: out.append((i, None)); continue
        c, n6, n12, n10 = struct.unpack_from('<4H', d, p); p += 8
        r = dict(i=i, w=a, h=c, n6=n6, n12=n12, n10=n10, at=p)
        if n10 == 0: p += n6; r['kind'] = 'raw'
        elif n10 == 0xFFFF: p += 4 * n6; r['kind'] = 'planes'
        else: p += n12 + n6 + 4 * n10; r['kind'] = 'vram'
        out.append((i, r))
    return d, n, hx, hy, out, p
if __name__ == '__main__':
    d, n, hx, hy, out, p = recs(sys.argv[1], sys.argv[2] == '1')
    print('count', n, 'end', p, 'size', len(d))
    for i, r in out[:int(sys.argv[3]) if len(sys.argv) > 3 else 20]:
        print(i, r)
