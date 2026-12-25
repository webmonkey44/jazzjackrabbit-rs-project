#!/usr/bin/env python3
"""Make src/baseline/layout/sw.txt: how the v1.3 engine's view of JAZZ.EXE
(Holiday Hare layout) is built from the v1.0 shareware JAZZ.EXE.

  tools/swlayout.py HH_JAZZ.EXE SW_JAZZ.EXE HOOKS.txt > src/baseline/layout/sw.txt

HOOKS.txt: `JAZZ_PORT_LIST=1 jazz --headless --seconds 0` output (segN_xxxx
names). The table holds offsets, lengths, numbers and our own stand-in
bytes (analysis/sw/standins.txt), no code:

  seg S LEN MIN FLAGS     the segment in Holiday Hare layout
  sssp SS SP
  b S OFF LEN SWSEG SWOFF  bytes OFF..OFF+LEN come from the shareware's
                           segment SWSEG at SWOFF
  t S OFF HEX              our bytes
  f S OFF N                a replaced routine with an N-byte frame
                           (`enter N,0` written at its entry)
  r S OFF ATYPE RTYPE A B  a relocation record (sites in kept bytes only)
  cheats OFF N SWOFF       N (hex) cheat codes, shareware's 10-byte "DD" records
                           at SWOFF, as v1.3's 8-byte records at OFF

Every kept byte (tests/exe_keep.txt) and every DGROUP byte must be covered;
the script stops and lists what is not.
"""
import difflib, struct, sys, os

def ne(path):
    d = open(path, 'rb').read()
    n = struct.unpack_from('<I', d, 0x3c)[0]
    nseg = struct.unpack_from('<H', d, n + 0x1c)[0]
    st = n + struct.unpack_from('<H', d, n + 0x22)[0]
    sh = struct.unpack_from('<H', d, n + 0x32)[0]
    sssp = struct.unpack_from('<I', d, n + 0x18)[0]
    segs = []
    for i in range(nseg):
        sec, ln, fl, mn = struct.unpack_from('<HHHH', d, st + 8 * i)
        off = sec << sh
        flen = 0 if sec == 0 else (ln or 0x10000)
        data = d[off:off + flen]
        rel = []
        if fl & 0x100 and sec:
            p = off + flen
            cnt = struct.unpack_from('<H', d, p)[0]
            for k in range(cnt):
                rel.append(struct.unpack_from('<BBHHH', d, p + 2 + 8 * k))
        segs.append(dict(len=ln, min=mn, flags=fl, data=data, rel=rel))
    return segs, sssp

def prologue(c):
    if len(c) >= 4 and c[0] == 0xC8 and c[3] == 0:
        return c[1] | c[2] << 8
    if c[:5] == b'\x55\x8b\xec\x83\xec':
        return c[5]
    if c[:5] == b'\x55\x8b\xec\x81\xec':
        return c[5] | c[6] << 8
    if c[:3] in (b'\x55\x89\xe5', b'\x55\x8b\xec'):
        return 0
    return None

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
H, hsssp = ne(sys.argv[1])
W, _ = ne(sys.argv[2])
hooks = []
for l in open(sys.argv[3]):
    for w in l.split():
        if w.startswith('seg') and '_' in w:
            s, o = w[3:].split('_')[:2]
            if s.isdigit() and int(s) <= len(H) and all(c in '0123456789abcdef' for c in o):
                hooks.append((int(s), int(o, 16)))
keep = {}
for l in open(os.path.join(root, 'tests/exe_keep.txt')):
    p = l.split()
    if len(p) < 2 or not p[0].startswith('seg'):
        continue
    s = int(p[0][3:])
    for r in p[2:]:
        a, b = r.split('-')
        keep.setdefault(s, []).append((int(a, 16), int(b, 16) + 1))
stand = {}
for l in open(os.path.join(root, 'analysis/sw/standins.txt')):
    l = l.split('#')[0].strip()
    if not l:
        continue
    p = l.split(None, 3)
    assert p[0] == 't', l
    s, o, v = int(p[1]), int(p[2], 16), p[3]
    b = v[1:-1].encode('latin1').decode('unicode_escape').encode('latin1') if v.startswith('"') else bytes.fromhex(v)
    stand[(s, o)] = b

out = []
P = out.append
P('# made by tools/swlayout.py: the v1.0 shareware JAZZ.EXE in v1.3 Holiday Hare layout')
for i, s in enumerate(H):
    P('seg %d %x %x %x' % (i + 1, s['len'], s['min'], s['flags']))
P('sssp %x %x' % (hsssp >> 16, hsssp & 0xffff))

def find(blob, s, near):
    """unique place of blob in the shareware: same segment first"""
    w = W[s - 1]['data']
    hits = []
    o = w.find(blob)
    while o >= 0:
        hits.append(o)
        o = w.find(blob, o + 1)
    if hits:
        return s, min(hits, key=lambda h: abs(h - near))
    for k, ws in enumerate(W):
        if ws['flags'] & 1:
            continue
        o = ws['data'].find(blob)
        if o >= 0:
            return k + 1, o
    return None

missing = []
covered = {}
for s in sorted(keep):
    data = H[s - 1]['data']
    for a, b in keep[s]:
        p = a
        while p < b:
            # a run of Pascal strings: each string found whole, or ours
            q, strs = p, []
            while q < b and q + 1 + data[q] <= b:
                strs.append(q)
                q += 1 + data[q]
            if q == b and strs and p == a:
                for q in strs:
                    blob = data[q:q + 1 + data[q]]
                    if (s, q) in stand:
                        P('t %d %x %s' % (s, q, stand[(s, q)].hex()))
                        continue
                    hit = find(blob, s, q)
                    if hit:
                        P('b %d %x %x %d %x' % (s, q, len(blob), hit[0], hit[1]))
                    else:
                        missing.append((s, q))
                p = b
                continue
            if (s, p) in stand:
                t = stand[(s, p)]
                P('t %d %x %s' % (s, p, t.hex()))
                p += len(t)
                continue
            # the longest piece from p found in the shareware (8 bytes at least)
            best = None
            lo, hi = min(8, b - p), b - p
            if find(data[p:p + lo], s, p) is None:
                missing.append((s, p))
                p += 1
                continue
            while lo < hi:
                mid = (lo + hi + 1) // 2
                if find(data[p:p + mid], s, p) is not None:
                    lo = mid
                else:
                    hi = mid - 1
            ws, wo = find(data[p:p + lo], s, p)
            P('b %d %x %x %d %x' % (s, p, lo, ws, wo))
            p += lo

# frames of the replaced routines
for s, o in sorted(set(hooks)):
    if H[s - 1]['flags'] & 1:
        continue
    n = prologue(H[s - 1]['data'][o:o + 9])
    if n is not None:
        P('f %d %x %x' % (s, o, n))

# relocations whose sites are kept data
def kept(s, a, b):
    return any(a < y and x < b for x, y in keep.get(s, []))
for i, sg in enumerate(H):
    s = i + 1
    for (at, rt, off, x, y) in sg['rel']:
        size = 4 if at == 3 else 2
        if sg['flags'] & 1 or kept(s, off, off + size):
            P('r %d %x %x %x %x %x' % (s, off, at, rt, x, y))

# DGROUP: equal runs from the shareware, HH runs found elsewhere in it, the
# cheat codes converted, the rest our stand-ins
dg = [i for i, sg in enumerate(H) if sg['flags'] & 1 and sg['data']][0]
hd, wd = H[dg]['data'], W[dg]['data']
s = dg + 1
sm = difflib.SequenceMatcher(None, hd, wd, autojunk=False)
CHEATS_HH, CHEATS_SW, NCHEATS = 0x682, 0x56c, 16
for t, a1, a2, b1, b2 in sm.get_opcodes():
    if t == 'equal':
        P('b %d %x %x %d %x' % (s, a1, a2 - a1, s, b1))
        continue
    p = a1
    while p < a2:
        if CHEATS_HH <= p < CHEATS_HH + 8 * NCHEATS:
            p = CHEATS_HH + 8 * NCHEATS
            continue
        if (s, p) in stand:
            v = stand[(s, p)]
            P('t %d %x %s' % (s, p, v.hex()))
            p += len(v)
            continue
        chunk = hd[p:a2]
        o = wd.find(chunk) if len(chunk) >= 8 else -1
        if o >= 0:
            P('b %d %x %x %d %x' % (s, p, len(chunk), s, o))
            p = a2
            continue
        if hd[p] == 0:
            p += 1  # zero: the default
            continue
        missing.append((s, p))
        p += 1
P('cheats %x %x %x' % (CHEATS_HH, NCHEATS, CHEATS_SW))

if missing:
    # runs, for analysis/sw/standins.txt
    runs = []
    for s_, p in missing:
        if runs and runs[-1][0] == s_ and runs[-1][2] == p:
            runs[-1][2] = p + 1
        else:
            runs.append([s_, p, p + 1])
    for s_, a, b in runs:
        d = H[s_ - 1]['data'][a:b]
        sys.stderr.write('not covered: seg%d %04x-%04x %r\n' % (s_, a, b - 1, d))
    sys.exit(1)
print('\n'.join(out))
