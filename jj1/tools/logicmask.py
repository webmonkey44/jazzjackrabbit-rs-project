#!/usr/bin/env python3
"""Compare --logic-dump streams (64KB DGROUP per frame) from runs at different
CPU speeds. Reports first divergence after masking and the bytes that differ."""
import sys, collections
sys.path.insert(0, 'tools')
files = sys.argv[1:]
F = 0x10000
mask = set()
for line in open('tests/logic_mask.txt') if __import__('os').path.exists('tests/logic_mask.txt') else []:
    line = line.split('#')[0].strip()
    if line:
        a, _, b = line.partition('-'); a = int(a.strip(), 16); b = int(b.strip(), 16) if b.strip() else a
        mask.update(range(a, b + 1))
for a, b in [(0x167a, 0x167b), (0x3e40, 0x3e5f)]:
    mask.update(range(a, b + 1))
fs = [open(f, 'rb') for f in files]
n = min(__import__('os').path.getsize(f) for f in files) // F
diffcount = collections.Counter()
first = None
for k in range(n):
    frames = [f.read(F) for f in fs]
    if all(fr == frames[0] for fr in frames[1:]):
        continue
    for c in range(0, F, 256):
        chunks = [fr[c:c + 256] for fr in frames]
        if all(ch == chunks[0] for ch in chunks[1:]):
            continue
        for i in range(c, c + 256):
            if i in mask:
                continue
            v = frames[0][i]
            if any(fr[i] != v for fr in frames[1:]):
                diffcount[i] += 1
                if first is None:
                    first = (k, i)
print('frames compared', n, 'first diff', first and (first[0], hex(first[1])))
r = []
for i in sorted(diffcount):
    if r and i - r[-1][1] <= 1:
        r[-1][1] = i; r[-1][2] += diffcount[i]
    else:
        r.append([i, i, diffcount[i]])
for a, b, c in r[:80]:
    print('  %04x-%04x  frames=%d' % (a, b, c))
