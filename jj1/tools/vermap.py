#!/usr/bin/env python3
"""Match the routines of another JAZZ.EXE build to the v1.3 Holiday Hare one.

usage: vermap.py BASE.EXE BASE_FUNCS.json OTHER.EXE OTHER_FUNCS.json [OUT.txt]

Each routine is compared as code, not bytes: relocation slots (their file
bytes are chain links, which move with the code) and the distances of near
calls and jumps are masked, so a routine whose callees moved still counts
as the same. Inside a routine a jump keeps its distance from the routine's
start. Routines are paired in order within each segment (difflib), which
also finds the ones added or removed.

OUT lines (offsets hex):
  same SEG BASE_OFF OTHER_OFF LEN     identical code, every address inside
                                      moves by OTHER_OFF - BASE_OFF
  changed SEG BASE_OFF OTHER_OFF      paired, but the code differs
  gone SEG BASE_OFF                   not in the other build
  new SEG OTHER_OFF                   only in the other build
"""
import sys, json, difflib, re
sys.path.insert(0, 'tools')
from nedump import parse
from capstone import Cs, CS_ARCH_X86, CS_MODE_16

md = Cs(CS_ARCH_X86, CS_MODE_16)


def reloc_sites(d, s):
    """file offsets (segment-relative) of every relocated word or far pointer"""
    sites = {}
    for atype, rtype, off, a, b in s['relocs']:
        size = {0: 1, 2: 2, 3: 4, 5: 2, 11: 6, 13: 6}.get(atype, 2)
        if rtype & 4:  # additive: one site
            sites[off] = size
            continue
        seen = 0
        while off != 0xFFFF and off < s['flen'] and seen < 4096:
            sites[off] = size
            off = d[s['foff'] + off] | d[s['foff'] + off + 1] << 8
            seen += 1
    return sites


def norm(d, segs, f):
    s = segs[f['seg'] - 1]
    base = s['foff']
    sites = reloc_sites(d, s)
    code = bytearray(d[base + f['off']: base + f['end']])
    for o, n in sites.items():
        for k in range(n):
            if f['off'] <= o + k < f['end']:
                code[o + k - f['off']] = 0
    out = []
    for ins in md.disasm(bytes(code), f['off']):
        m = ins.mnemonic
        if (m == 'call' or m.startswith('j') or m.startswith('loop')) and ins.op_str.startswith('0x') and ins.size <= 3 or (m in ('call', 'jmp') and ins.bytes[0] in (0xE8, 0xE9)):
            try:
                t = int(ins.op_str, 16)
            except ValueError:
                out.append((m, ins.op_str))
                continue
            if f['off'] <= t < f['end']:
                out.append((m, 'L%x' % (t - f['off'])))
            else:
                out.append((m, 'EXT'))
        else:
            out.append((m, ins.op_str))
    return tuple(out)


HEX = re.compile(r'0x[0-9a-f]+')


def shifted_same(x, y, delta):
    """the same code, but for constants in the routine's own code segment
    (string literals, `mov di, OFF / push cs`), which moved with it"""
    if len(x) != len(y):
        return False
    for (ma, oa), (mb, ob) in zip(x, y):
        if ma != mb:
            return False
        if oa == ob:
            continue
        ha, hb = HEX.findall(oa), HEX.findall(ob)
        if len(ha) != len(hb) or HEX.sub('#', oa) != HEX.sub('#', ob):
            return False
        for u, v in zip(ha, hb):
            if u != v and (int(v, 16) - int(u, 16)) & 0xFFFF != delta & 0xFFFF:
                return False
    return True


def main():
    da, ha, ma, sa = parse(sys.argv[1]); fa = json.load(open(sys.argv[2]))
    db, hb, mb, sb = parse(sys.argv[3]); fb = json.load(open(sys.argv[4]))
    out = open(sys.argv[5], 'w') if len(sys.argv) > 5 else sys.stdout
    stats = {'same': 0, 'changed': 0, 'gone': 0, 'new': 0}
    for seg in sorted({f['seg'] for f in fa}):
        A = sorted((f for f in fa if f['seg'] == seg), key=lambda f: f['off'])
        B = sorted((f for f in fb if f['seg'] == seg), key=lambda f: f['off'])
        na = [norm(da, sa, f) for f in A]
        nb = [norm(db, sb, f) for f in B]
        sm = difflib.SequenceMatcher(None, na, nb, autojunk=False)
        for tag, i1, i2, j1, j2 in sm.get_opcodes():
            if tag == 'equal':
                for k in range(i2 - i1):
                    a, b = A[i1 + k], B[j1 + k]
                    print('same %d %x %x %x' % (seg, a['off'], b['off'], a['end'] - a['off']), file=out)
                    stats['same'] += 1
            elif tag == 'replace' and i2 - i1 == j2 - j1:
                for k in range(i2 - i1):
                    a, b = A[i1 + k], B[j1 + k]
                    if shifted_same(na[i1 + k], nb[j1 + k], b['off'] - a['off']):
                        print('same %d %x %x %x' % (seg, a['off'], b['off'], a['end'] - a['off']), file=out)
                        stats['same'] += 1
                    else:
                        print('changed %d %x %x' % (seg, a['off'], b['off']), file=out)
                        stats['changed'] += 1
            else:
                # unequal blocks: pair by best similarity, the rest gone / new
                used = set()
                for i in range(i1, i2):
                    best, bj = 0.0, None
                    for j in range(j1, j2):
                        if j in used:
                            continue
                        r = difflib.SequenceMatcher(None, na[i], nb[j], autojunk=False).ratio()
                        if r > best:
                            best, bj = r, j
                    if bj is not None and best > 0.6:
                        used.add(bj)
                        print('changed %d %x %x' % (seg, A[i]['off'], B[bj]['off']), file=out)
                        stats['changed'] += 1
                    else:
                        print('gone %d %x' % (seg, A[i]['off']), file=out)
                        stats['gone'] += 1
                for j in range(j1, j2):
                    if j not in used:
                        print('new %d %x' % (seg, B[j]['off']), file=out)
                        stats['new'] += 1
    print(stats, file=sys.stderr)


if __name__ == '__main__':
    main()


def sweep(d, s):
    """linear-sweep instructions of a whole segment: (offset, size, token)"""
    base = s['foff']
    code = bytearray(d[base: base + s['flen']])
    for o, n in reloc_sites(d, s).items():
        for k in range(n):
            if o + k < len(code):
                code[o + k] = 0
    out = []
    o = 0
    while o < len(code):
        got = False
        for ins in md.disasm(bytes(code[o:o + 16]), o, count=1):
            m = ins.mnemonic
            op = HEX.sub('#', ins.op_str)
            out.append((o, ins.size, (m, op, ins.size)))
            o += ins.size
            got = True
        if not got:
            out.append((o, 1, ('db', code[o], 1)))
            o += 1
    return out


def runs(base_exe, other_exe):
    """matched instruction runs per code segment: (seg, base_off, len, other_off)"""
    da, _, _, sa = parse(base_exe)
    db, _, _, sb = parse(other_exe)
    res = []
    for seg in range(1, min(len(sa), len(sb)) + 1):
        if sa[seg - 1]['flags'] & 1:  # data segment
            continue
        xa, xb = sweep(da, sa[seg - 1]), sweep(db, sb[seg - 1])
        sm = difflib.SequenceMatcher(None, [t for _, _, t in xa], [t for _, _, t in xb], autojunk=False)
        for i, j, n in sm.get_matching_blocks():
            if n == 0:
                continue
            a0, b0 = xa[i][0], xb[j][0]
            ln = xa[i + n - 1][0] + xa[i + n - 1][1] - a0
            res.append((seg, a0, ln, b0))
    return res
