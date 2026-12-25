#!/usr/bin/env python3
"""csscan.py JAZZ.EXE KEEP [OUT]: code-segment strings the port may read
that KEEP (tests/exe_keep.txt) misses, found loosely: in every function
of src/final/port that uses a code segment selector (csN, or
`let cs = m.hle.seg_sels[i]`), each hex literal that points at a
printable Pascal string in that segment. csrefs.py finds the direct
`csN, 0xOFF` uses; this one also finds offsets passed through variables
and tables. Hits that are not strings (plain numbers that happen to
land on text) are listed in FALSE below. With OUT, writes a read map of
the remaining hits for readmap_merge.py."""
import collections
import glob
import re
import sys

sys.path.insert(0, 'tools')
from csrefs import ne_segments, readmap  # noqa: E402

# (function, segment, offset); offset None = every hit in the function
FALSE = {
    ('alloc_with_size_header', 1, None), ('cheat_idle_stub', 7, None),
    ('load_config', 2, None), ('load_config_120', 2, None),
    ('load_menu_slots', 2, None), ('load_tile_data', 2, None),
    ('level_start_state', 5, None), ('sprite_ripple', 5, None),
    ('load_level', 1, None), ('episode_menu', 2, 0x457D),
    ('planet_approach', 4, 0x01FF),
}


def hits(segs, have):
    for f in sorted(glob.glob('src/final/port/*.rs')):
        for body in re.split(r'\n(?=(?:pub )?fn )', open(f).read()):
            m = re.match(r'(?:pub )?fn (\w+)', body)
            name = m.group(1) if m else '?'
            ss = {int(n) for n in re.findall(r'\bcs(\d+)\b', body)}
            ss |= {int(n) + 1 for n in re.findall(r'let cs\d* = m\.hle\.seg_sels\[(\d+)\]', body)}
            lits = {int(x, 16) for x in re.findall(r'0x([0-9A-Fa-f]{2,4})(?:u16|u32|i16|usize)?\b', body)}
            for n in sorted(ss):
                if n > len(segs) or segs[n - 1][0] & 1:
                    continue
                d = segs[n - 1][1]
                for o in sorted(lits):
                    if o >= len(d) or (name, n, None) in FALSE or (name, n, o) in FALSE:
                        continue
                    ln = d[o]
                    t = d[o + 1:o + 1 + ln]
                    if ln < 1 or len(t) < ln or not all(32 <= c < 127 for c in t):
                        continue
                    rng = set(range(o, o + ln + 1))
                    if not rng <= have.get(n, set()):
                        yield name, n, o, rng, t


def main():
    segs = ne_segments(sys.argv[1])
    have = readmap(sys.argv[2])
    add = collections.defaultdict(set)
    for name, n, o, rng, t in hits(segs, have):
        print(f"{name}: seg{n}:{o:04x} {t!r}")
        add[n] |= rng
    if len(sys.argv) > 3:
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
            lines.append(f"seg{n} {'data' if segs[n - 1][0] & 1 else 'code'} {' '.join(rs)}")
        open(sys.argv[3], 'w').write('\n'.join(lines) + '\n')


if __name__ == '__main__':
    main()
