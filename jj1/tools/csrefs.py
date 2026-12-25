#!/usr/bin/env python3
"""csrefs.py JAZZ.EXE READMAP [OUT]: the code-segment data the port names
in its source (`csN, 0xOFF` far pointers: Pascal strings; far call
targets read by kcall/lcall_target), checked against
a JAZZ_READMAP file. Lists the references the map misses; with OUT, writes
a read map of those strings (length byte + text) for readmap_merge.py."""
import glob
import re
import struct
import sys


def ne_segments(exe):
    d = open(exe, 'rb').read()
    ne = struct.unpack_from('<I', d, 0x3C)[0]
    nseg = struct.unpack_from('<H', d, ne + 0x1C)[0]
    stab = ne + struct.unpack_from('<H', d, ne + 0x22)[0]
    shift = struct.unpack_from('<H', d, ne + 0x32)[0] or 9
    segs = []
    for i in range(nseg):
        sec, ln, fl, mn = struct.unpack_from('<4H', d, stab + i * 8)
        off = sec << shift
        size = ln or (0x10000 if sec else 0)
        segs.append((fl, d[off:off + size] if sec else b''))
    return segs


def readmap(path):
    m = {}
    for line in open(path):
        p = line.split()
        if len(p) < 2:
            continue
        s = set()
        for r in p[2:]:
            a, b = (int(x, 16) for x in r.split('-'))
            s.update(range(a, b + 1))
        m[int(p[0][3:])] = s
    return m


def main():
    exe, rm = sys.argv[1], sys.argv[2]
    out = sys.argv[3] if len(sys.argv) > 3 else None
    segs = ne_segments(exe)
    have = readmap(rm)
    refs = set()
    for f in glob.glob('src/final/port/*.rs'):
        cur = None  # segment of a plain `cs` (let cs = m.hle.seg_sels[i])
        for line in open(f):
            if re.match(r'\s*(pub )?fn ', line):
                cur = None
            m = re.search(r'let cs = m\.hle\.seg_sels\[(\d+)\]', line)
            if m:
                cur = int(m.group(1)) + 1
            for n, o in re.findall(r'\bcs(\d*),\s*(0x[0-9A-Fa-f]+)', line):
                if n or cur:
                    refs.add((int(n) if n else cur, int(o, 16)))
    add = {}
    miss = 0
    # far call sites whose target the port reads (kcall / lcall_target:
    # the 4 bytes after the opcode; the loader fixes them up)
    for f in glob.glob('src/final/port/*.rs'):
        for n, o in re.findall(r'\b(?:kcall|lcall_target)\(m, (\d+), (0x[0-9A-Fa-f]+)', open(f).read()):
            n, o = int(n), int(o, 16)
            rng = set(range(o + 1, o + 5))
            if not rng <= have.get(n, set()):
                miss += 1
                print(f"seg{n}:{o:04x} far call target")
                add.setdefault(n, set()).update(rng)
    for n, o in sorted(refs):
        data = segs[n - 1][1]
        if o >= len(data):
            continue
        ln = data[o]
        if not all(32 <= c < 127 for c in data[o + 1:o + 1 + ln]):
            continue  # not a string (code bytes, e.g. a routine address)
        rng = set(range(o, o + ln + 1))
        if not rng <= have.get(n, set()):
            miss += 1
            txt = data[o + 1:o + 1 + ln]
            print(f"seg{n}:{o:04x} len {ln} {txt!r}")
            add.setdefault(n, set()).update(rng)
    print(f"{len(refs)} references, {miss} not (fully) in the map")
    if out:
        lines = []
        for n in range(1, len(segs) + 1):
            o = sorted(add.get(n, ()))
            rs, i = [], 0
            while i < len(o):
                j = i
                while j + 1 < len(o) and o[j + 1] == o[j] + 1:
                    j += 1
                rs.append(f"{o[i]:04x}-{o[j]:04x}")
                i = j + 1
            kind = 'data' if segs[n - 1][0] & 1 else 'code'
            lines.append(f"seg{n} {kind} {' '.join(rs)}")
        open(out, 'w').write('\n'.join(lines) + '\n')


if __name__ == "__main__":
    main()
