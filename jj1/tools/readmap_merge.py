#!/usr/bin/env python3
"""readmap_merge.py OUT IN... : union of JAZZ_READMAP files (per EXE segment,
the offset ranges the port read as data), written to OUT."""
import sys


def parse(path):
    segs = {}
    for line in open(path):
        p = line.split()
        if len(p) < 2:
            continue
        s = segs.setdefault(p[0], [p[1], set()])
        for r in p[2:]:
            a, b = (int(x, 16) for x in r.split('-'))
            s[1].update(range(a, b + 1))
    return segs


def main():
    out, ins = sys.argv[1], sys.argv[2:]
    total = {}
    for f in ins:
        for name, (kind, offs) in parse(f).items():
            t = total.setdefault(name, [kind, set()])
            t[1] |= offs
    lines = []
    for name in sorted(total, key=lambda n: int(n[3:])):
        kind, offs = total[name]
        rs, o = [], sorted(offs)
        i = 0
        while i < len(o):
            j = i
            while j + 1 < len(o) and o[j + 1] == o[j] + 1:
                j += 1
            rs.append(f"{o[i]:04x}-{o[j]:04x}")
            i = j + 1
        lines.append(f"{name} {kind} {' '.join(rs)}")
    open(out, 'w').write('\n'.join(lines) + '\n')
    for name in sorted(total, key=lambda n: int(n[3:])):
        print(name, total[name][0], len(total[name][1]), 'bytes')


main()
