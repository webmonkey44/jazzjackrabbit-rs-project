#!/usr/bin/env python3
"""Dump NE (16-bit New Executable) structure: segments, relocations, imports, entry points."""
import struct, sys

def u16(b, o): return struct.unpack_from('<H', b, o)[0]
def u32(b, o): return struct.unpack_from('<I', b, o)[0]

def parse(path):
    d = open(path, 'rb').read()
    ne = u32(d, 0x3c)
    assert d[ne:ne+2] == b'NE'
    h = {}
    h['ne'] = ne
    h['entry_tab'] = ne + u16(d, ne+4); h['entry_len'] = u16(d, ne+6)
    h['flags'] = u16(d, ne+0x0c)
    h['autodata'] = u16(d, ne+0x0e)
    h['heap'] = u16(d, ne+0x10); h['stack'] = u16(d, ne+0x12)
    h['csip'] = u32(d, ne+0x14); h['sssp'] = u32(d, ne+0x18)
    nseg = u16(d, ne+0x1c); nmod = u16(d, ne+0x1e)
    h['seg_tab'] = ne + u16(d, ne+0x22)
    h['res_tab'] = ne + u16(d, ne+0x24)
    h['resname_tab'] = ne + u16(d, ne+0x26)
    h['modref_tab'] = ne + u16(d, ne+0x28)
    h['impname_tab'] = ne + u16(d, ne+0x2a)
    h['nonres_tab'] = u32(d, ne+0x2c)
    h['align'] = u16(d, ne+0x32)
    sh = 1 << h['align']
    mods = []
    for i in range(nmod):
        off = u16(d, h['modref_tab'] + 2*i)
        p = h['impname_tab'] + off
        mods.append(d[p+1:p+1+d[p]].decode())
    segs = []
    for i in range(nseg):
        o = h['seg_tab'] + 8*i
        sec, ln, fl, mn = struct.unpack_from('<HHHH', d, o)
        segs.append(dict(idx=i+1, foff=sec*sh, flen=ln or (0x10000 if sec else 0), flags=fl, minalloc=mn or 0x10000))
    for s in segs:
        relocs = []
        if s['flags'] & 0x100 and s['foff']:
            p = s['foff'] + s['flen']
            n = u16(d, p); p += 2
            for k in range(n):
                atype, rtype, off, a, b = struct.unpack_from('<BBHHH', d, p); p += 8
                relocs.append((atype, rtype, off, a, b))
        s['relocs'] = relocs
    return d, h, mods, segs

def impname(d, h, off):
    p = h['impname_tab'] + off
    return d[p+1:p+1+d[p]].decode()

if __name__ == '__main__':
    d, h, mods, segs = parse(sys.argv[1])
    print({k: hex(v) for k, v in h.items()})
    print('modules', mods)
    imps = {}
    for s in segs:
        kinds = {}
        for at, rt, off, a, b in s['relocs']:
            kinds[(at, rt & 3)] = kinds.get((at, rt & 3), 0) + 1
            if rt & 3 == 1:
                imps.setdefault((mods[a-1], 'ord', b), 0); imps[(mods[a-1], 'ord', b)] += 1
            elif rt & 3 == 2:
                imps.setdefault((mods[a-1], impname(d, h, b)), 0); imps[(mods[a-1], impname(d, h, b))] += 1
        print('seg %2d foff=%06x flen=%05x min=%05x flags=%04x %s relocs=%d %s' % (
            s['idx'], s['foff'], s['flen'], s['minalloc'], s['flags'],
            'DATA' if s['flags'] & 1 else 'CODE', len(s['relocs']), kinds))
    for k, v in sorted(imps.items(), key=str):
        print('import', k, v)
