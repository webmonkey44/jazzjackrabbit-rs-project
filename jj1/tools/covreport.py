#!/usr/bin/env python3
"""Per-function runtime coverage from a JAZZ_COVERAGE file + functions.json.
usage: covreport.py coverage.txt [--seg N] [--uncovered]"""
import sys, json
sys.path.insert(0, 'tools')
from capstone import Cs, CS_ARCH_X86, CS_MODE_16
from nedump import parse
cov = {}
for line in open(sys.argv[1]):
    if line.startswith('seg'):
        k, hx = line.split()
        cov[int(k[3:])] = bytes.fromhex(hx)
F = json.load(open('analysis/v13/functions.json'))
d, h, mods, segs = parse('jazz/JazzHH/JAZZ.EXE')
md = Cs(CS_ARCH_X86, CS_MODE_16)
def executed(seg, off):
    b = cov.get(seg)
    return b and (b[off >> 3] >> (off & 7)) & 1
rows = []
for f in F:
    ent = executed(f['seg'], f['off'])
    # count executed instruction starts within [off, end)
    n = sum(1 for o in range(f['off'], f['end']) if executed(f['seg'], o))
    rows.append((f['name'], f['insns'], n, bool(ent)))
segf = None
if '--seg' in sys.argv:
    segf = int(sys.argv[sys.argv.index('--seg') + 1])
tot = sum(r[1] for r in rows); ex = sum(min(r[2], r[1]) for r in rows)
print('functions executed: %d / %d; instructions executed ~%d / %d (%.0f%%)' % (sum(r[3] for r in rows), len(rows), ex, tot, 100 * ex / tot))
for r in rows:
    if segf and not r[0].startswith('seg%d_' % segf):
        continue
    if '--uncovered' in sys.argv and r[3]:
        continue
    if '--list' in sys.argv or segf:
        print('  %-12s insns=%-5d executed=%-5d %s' % (r[0], r[1], r[2], 'ENTRY' if r[3] else ''))
