#!/usr/bin/env python3
"""Table that lays another JAZZ.EXE build out like v1.3 Holiday Hare.

usage: relayout.py HH.EXE HH_FUNCS.json OTHER.EXE OTHER_FUNCS.json VERMAP.txt OUT.txt [EXTRA.txt]

The port addresses routines and code constants by their Holiday Hare
offsets. A build with the same routines at other offsets is made to fit at
load time (src/baseline/relayout.rs): each routine, with the constants in
front of it, moves to its Holiday Hare place. A routine the build changed
goes to its Holiday Hare slot when it fits, else to the end of the segment
with a jump in the slot; it keeps running as original code (no Rust hook).
Then:
  - relocations move with their sites; internal targets are translated;
  - near calls/jumps whose distance changed are recomputed ('r');
  - 16-bit code offsets used as data are translated ('a').
Only positions go into the table, no code.

Self-check: the moved image, with the fix-ups applied the way the loader
applies them, must equal the Holiday Hare bytes in every shared routine
(relocation sites aside). A difference the table does not explain fails.

OUT (hex numbers):
  seg S LEN                 segment S is laid out anew, LEN bytes
  b S OFF LEN NEW           bytes OFF..OFF+LEN of the build go to NEW
  j S NEW TARGET            a near jmp to TARGET written at NEW
  r S OFF                   rel16 field at OFF (build offset): recompute
  a S OFF                   abs16 code offset at OFF (build offset): translate
  keep S OFF                Holiday Hare routine S:OFF stays original code
  hole S FROM TO            Holiday Hare bytes no shared code lands on: a
                            Rust hook in there is not installed
"""
import sys, json, difflib, re
sys.path.insert(0, 'tools')
from nedump import parse
from capstone import Cs, CS_ARCH_X86, CS_MODE_16
import importlib.util
spec = importlib.util.spec_from_file_location('vermap', 'tools/vermap.py')
vm = importlib.util.module_from_spec(spec); spec.loader.exec_module(vm)
md = Cs(CS_ARCH_X86, CS_MODE_16)
HEX = re.compile(r'0x[0-9a-f]+')


def tops(funcs):
    """merge overlapping routines (shared tails, inner entries)"""
    out = []
    for f in sorted(funcs, key=lambda f: f['off']):
        if out and f['off'] < out[-1][1]:
            out[-1][1] = max(out[-1][1], f['end'])
            out[-1][2].append(f['off'])
        else:
            out.append([f['off'], f['end'], [f['off']]])
    return out


def relsites(d, s):
    m = set()
    for o, n in vm.reloc_sites(d, s).items():
        m.update(range(o, o + n))
    return m


def main():
    da, _, _, sa = parse(sys.argv[1]); fa = json.load(open(sys.argv[2]))
    db, _, _, sb = parse(sys.argv[3]); fb = json.load(open(sys.argv[4]))
    pairs = [l.split() for l in open(sys.argv[5])]
    # routines only reached through a pointer, which the routine list
    # misses: EXTRA lines "SEG HH_OFF HH_END OTHER_OFF OTHER_END" (changed)
    for l in open(sys.argv[7]) if len(sys.argv) > 7 else []:
        if l.strip() and not l.startswith('#') and not l.startswith('ds '):
            sg = int(l.split()[0])
            a0, a1, b0, b1 = [int(x, 16) for x in l.split()[1:]]
            fa.append({'seg': sg, 'off': a0, 'end': a1})
            fb.append({'seg': sg, 'off': b0, 'end': b1})
            pairs.append(['changed', str(sg), '%x' % a0, '%x' % b0])
    global RUNS
    RUNS = vm.runs(sys.argv[1], sys.argv[3])
    out = open(sys.argv[6], 'w')
    bad = 0
    for p in pairs:
        if p[0] in ('changed', 'gone'):
            print('keep %s %s' % (p[1], p[2]), file=out)
    # DGROUP: same initial data; variables past Holiday Hare's end moved by
    # the size difference (the CD build adds a saved vector before the
    # last one): DSMAP lines "ds 0 HH OTHER" from the EXTRA file
    for l in open(sys.argv[7]) if len(sys.argv) > 7 else []:
        if l.startswith('ds '):
            print(l.strip(), file=out)
    for seg in range(1, len(sa) + 1):
        A = [f for f in fa if f['seg'] == seg]
        B = [f for f in fb if f['seg'] == seg]
        if not A:
            continue
        sega, segb = sa[seg - 1], sb[seg - 1]
        pp = [p for p in pairs if int(p[1]) == seg]
        if sega['flen'] == segb['flen'] and all(p[0] != 'same' or p[2] == p[3] for p in pp):
            continue
        pa = {int(p[3], 16): (int(p[2], 16), p[0]) for p in pp if p[0] in ('same', 'changed')}
        aend = {f['off']: f['end'] for f in A}
        alen, blen = sega['flen'], segb['flen']
        code = bytearray(db[segb['foff']: segb['foff'] + blen])
        base = bytes(da[sega['foff']: sega['foff'] + alen])
        # blocks: top-level routine plus the bytes in front of it
        T = tops(B)
        blocks = []  # [off, len, kind, delta_or_None, hh_entry_of_changed]
        pos = 0
        for off, end, ents in T:
            st = [pa.get(e) for e in ents]
            if all(s and s[1] == 'same' for s in st) and len({s[0] - e for s, e in zip(st, ents)}) == 1:
                blocks.append([pos, end - pos, 'same', st[0][0] - ents[0], None])
            else:
                hh = st[0][0] if st[0] else None
                blocks.append([pos, end - pos, 'moved', None, hh])
            pos = end
        if pos < blen:
            blocks.append([pos, blen - pos, 'same' if blocks[-1][2] == 'same' else 'moved', blocks[-1][3], None])
        # the bytes in front of a routine need not move with it (code no
        # routine list names, constants of an earlier routine): split them
        # by the matched instruction runs
        segruns = [(a0, ln, b0) for s_, a0, ln, b0 in RUNS if s_ == seg]
        nb = []
        for b in blocks:
            fn_off = [t for t in T if t[1] == b[0] + b[1]]
            fn_off = fn_off[0][0] if fn_off else b[0] + b[1]
            o = b[0]
            while o < fn_off:
                r = [(a0, ln, b0) for a0, ln, b0 in segruns if b0 <= o < b0 + ln]
                if r:
                    a0, ln, b0 = r[0]
                    e = min(b0 + ln, fn_off)
                    if b[2] == 'same' and a0 - b0 == b[3]:
                        break  # moves with the routine
                    # instruction runs over data can stop a byte short (a
                    # trailing '.' reads as a CS prefix): extend by bytes
                    dl = a0 - b0
                    while e < fn_off and 0 <= e + dl < alen and code[e] == base[e + dl]:
                        e += 1
                    nb.append([o, e - o, 'same', dl, None])
                    o = e
                else:
                    nxt = min([b0 for a0, ln, b0 in segruns if o < b0 < fn_off] + [fn_off])
                    if b[2] == 'same' and nxt < fn_off:
                        print('seg%d: unmatched bytes %x-%x' % (seg, o, nxt), file=sys.stderr)
                    break
            nb.append([o, b[0] + b[1] - o, b[2], b[3], b[4]])
        blocks = nb
        # places
        place = {}
        taken = []
        for b in blocks:
            if b[2] == 'same':
                place[b[0]] = b[0] + b[3]
                taken.append((place[b[0]], place[b[0]] + b[1]))
        tail = (alen + 15) & ~15
        jumps = []
        slots = {b[4]: aend[b[4]] for b in blocks if b[2] == 'moved' and b[4] is not None}
        for b in blocks:
            if b[2] != 'moved':
                continue
            others = [(h, e) for h, e in slots.items() if h != b[4]]
            taken_all = taken + others
            # the hole around the Holiday Hare routine
            hh = b[4]
            if hh is not None:
                lo = max([e for s, e in taken_all if e <= hh] + [0])
                hi = min([s for s, e in taken_all if s > hh] + [alen])
                # the routine's entry must land on hh: front bytes before it
                fn_off = [t for t in T if t[0] < b[0] + b[1] and t[1] == b[0] + b[1]][0][0]
                front = fn_off - b[0]
                if hh - front >= lo and hh - front + b[1] <= hi:
                    place[b[0]] = hh - front
                    taken.append((place[b[0]], place[b[0]] + b[1]))
                    continue
            place[b[0]] = tail
            tail = (tail + b[1] + 15) & ~15
            if hh is not None:
                fn_off = [t for t in T if t[1] == b[0] + b[1]][0][0]
                jumps.append((hh, place[b[0]] + fn_off - b[0]))
                taken.append((hh, hh + 3))
        taken.sort()
        for (s1, e1), (s2, e2) in zip(taken, taken[1:]):
            if s2 < e1:
                print('seg%d: places overlap %x-%x %x-%x' % (seg, s1, e1, s2, e2), file=sys.stderr); bad += 1
        if tail > 0x10000:
            print('seg%d: too long (%x)' % (seg, tail), file=sys.stderr); bad += 1

        def newpos(o):
            for b in blocks:
                if b[0] <= o < b[0] + b[1]:
                    return place[b[0]] + o - b[0]
            return alen if o == blen else None

        moved_entry = {}
        for b in blocks:
            if b[2] == 'moved' and b[4] is not None:
                fn_off = [t for t in T if t[1] == b[0] + b[1]][0][0]
                moved_entry[fn_off] = b[4]

        def target(t):
            return moved_entry.get(t, newpos(t))

        rs_b, rs_a = relsites(db, segb), relsites(da, sega)
        img = bytearray(b'\xcc' * tail)
        for b in blocks:
            img[place[b[0]]:place[b[0]] + b[1]] = code[b[0]:b[0] + b[1]]
        for hh, t in jumps:
            img[hh] = 0xE9
            img[hh + 1:hh + 3] = ((t - (hh + 3)) & 0xFFFF).to_bytes(2, 'little')
        R, Aa = set(), set()

        def rel_new(co):
            v = int.from_bytes(code[co:co + 2], 'little')
            t = (co + 2 + (v if v < 0x8000 else v - 0x10000)) & 0xFFFF
            nt, nn = target(t), newpos(co + 2)
            if nt is None or nn is None:
                return None
            return (nt - nn) & 0xFFFF

        def abs_new(co):
            return target(int.from_bytes(code[co:co + 2], 'little'))

        # shared blocks: explain every byte that differs from Holiday Hare
        for b in blocks:
            if b[2] != 'same':
                continue
            p0 = place[b[0]]
            i = 0
            while i < b[1]:
                q = p0 + i
                if q >= alen or img[q] == base[q] or (b[0] + i) in rs_b or q in rs_a:
                    i += 1
                    continue
                done = False
                for k in (1, 0):  # field may start a byte before the difference
                    co, cq = b[0] + i - k, q - k
                    if co < b[0]:
                        continue
                    hv = int.from_bytes(base[cq:cq + 2], 'little')
                    for kind, f in (('r', rel_new), ('a', abs_new)):
                        if f(co) == hv:
                            (R if kind == 'r' else Aa).add(co)
                            img[cq:cq + 2] = base[cq:cq + 2]
                            done = True
                            break
                    if done:
                        break
                if not done:
                    print('seg%d: unexplained byte at build %x (HH %x)' % (seg, b[0] + i, q), file=sys.stderr)
                    bad += 1
                i += 1
        # moved blocks: disassemble the routine
        for b in blocks:
            if b[2] != 'moved':
                continue
            fn = [t for t in T if t[1] == b[0] + b[1]][0]
            ins = list(md.disasm(bytes(code[fn[0]:fn[1]]), fn[0]))
            for k, x in enumerate(ins):
                o = x.bytes[0]
                if o in (0xE8, 0xE9) and x.size == 3:
                    if rel_new(x.address + 1) != int.from_bytes(x.bytes[1:3], 'little'):
                        R.add(x.address + 1)
                elif o == 0x0F and x.size == 4 and 0x80 <= x.bytes[1] <= 0x8F:
                    if rel_new(x.address + 2) != int.from_bytes(x.bytes[2:4], 'little'):
                        R.add(x.address + 2)
                elif (o == 0xEB or 0x70 <= o <= 0x7F or 0xE0 <= o <= 0xE3) and x.size == 2:
                    t = int(x.op_str, 16)
                    if not (fn[0] <= t < fn[1]):
                        print('seg%d: short jump out of moved routine at %x' % (seg, x.address), file=sys.stderr); bad += 1
                elif 0xB8 <= o <= 0xBF and x.size == 3 and x.address + 1 not in rs_b:
                    nxt = [y.mnemonic + ' ' + y.op_str for y in ins[k + 1:k + 3]]
                    if 'push cs' in nxt or (o == 0xBA and nxt[:1] == ['mov cx, cs']):
                        if newpos(int.from_bytes(x.bytes[1:3], 'little')) is not None:
                            Aa.add(x.address + 1)
            # instructions that match the Holiday Hare routine: immediates
            # that are code offsets
            hh = b[4]
            if hh is not None:
                hi = list(md.disasm(base[hh:aend[hh]], hh))
                tok = lambda x: (x.mnemonic, HEX.sub('#', x.op_str))
                sm = difflib.SequenceMatcher(None, [tok(x) for x in hi], [tok(x) for x in ins], autojunk=False)
                for i0, j0, n in sm.get_matching_blocks():
                    for k in range(n):
                        xh, xb = hi[i0 + k], ins[j0 + k]
                        if xh.bytes == xb.bytes or xh.size != xb.size or xh.size < 3:
                            continue
                        for f in range(1, xb.size - 1):
                            vb = int.from_bytes(xb.bytes[f:f + 2], 'little')
                            vh = int.from_bytes(xh.bytes[f:f + 2], 'little')
                            if vb != vh and target(vb) == vh and xb.address + f not in rs_b and not (xb.bytes[0] in (0xE8, 0xE9)):
                                Aa.add(xb.address + f)
        # a Pascal string an 'a' fix-up points at must stay in one block
        def blk(o):
            for b in blocks:
                if b[0] <= o < b[0] + b[1]:
                    return b[0]
        for co in Aa:
            v = int.from_bytes(code[co:co + 2], 'little')
            in_code = any(t[0] <= v < t[1] for t in T) or v >= blen or not all(0x20 <= c < 0x7f for c in code[v + 1:v + 1 + code[v]])
            if not in_code and v < blen and v + code[v] < blen and blk(v) != blk(v + code[v]):
                print('seg%d: string at %x (used at %x) split between blocks' % (seg, v, co), file=sys.stderr); bad += 1
        print('seg %d %x' % (seg, tail), file=out)
        cov = sorted((place[b[0]], place[b[0]] + b[1]) for b in blocks if b[2] == 'same')
        p_ = 0
        for s_, e_ in cov:
            if s_ > p_:
                print('hole %d %x %x' % (seg, p_, min(s_, alen)), file=out)
            p_ = max(p_, e_)
        if p_ < alen:
            print('hole %d %x %x' % (seg, p_, alen), file=out)
        for b in blocks:
            print('b %d %x %x %x' % (seg, b[0], b[1], place[b[0]]), file=out)
        for hh, t in jumps:
            print('j %d %x %x' % (seg, hh, t), file=out)
        for o in sorted(R):
            print('r %d %x' % (seg, o), file=out)
        for o in sorted(Aa):
            print('a %d %x' % (seg, o), file=out)
        nm = sum(1 for b in blocks if b[2] == 'moved')
        print('seg%d: %d blocks (%d moved, %d to the end), %d rel, %d abs, length %x -> %x' % (seg, len(blocks), nm, len(jumps), len(R), len(Aa), blen, tail), file=sys.stderr)
    print('self-check', 'OK' if not bad else 'FAILED (%d)' % bad, file=sys.stderr)
    sys.exit(1 if bad else 0)


if __name__ == '__main__':
    main()
