#!/usr/bin/env python3
"""Recursive-descent function discovery for the NE image.

Writes analysis/v13/functions.json: for each function (seg, off): blocks,
extent, callees (near/far), callers, globals (DS offsets), ports, ints, and
returns (ret/retf + bytes popped).
usage: funcs.py EXE OUTDIR
"""
import sys, json, collections
sys.path.insert(0, 'tools')
from nedump import parse
from capstone import Cs, CS_ARCH_X86, CS_MODE_16
from capstone.x86 import X86_OP_MEM, X86_OP_IMM, X86_REG_INVALID, X86_REG_DS, X86_REG_BP, X86_REG_SP

d, h, mods, segs = parse(sys.argv[1])
outdir = sys.argv[2]
KORD = {15: 'GlobalAlloc', 17: 'GlobalFree', 18: 'GlobalLock', 19: 'GlobalUnlock', 21: 'GlobalHandle', 91: 'InitTask',
        132: 'GetWinFlags', 171: 'AllocDStoCSAlias', 175: 'AllocSelector', 176: 'FreeSelector',
        177: 'PrestoChangoSelector', 184: 'GlobalDOSAlloc', 185: 'GlobalDOSFree'}

code = {}
farref = {}  # (seg, off_of_ptr_field) -> target
for s in segs:
    if s['flags'] & 1 or not s['foff']:
        continue
    code[s['idx']] = bytearray(d[s['foff']:s['foff'] + s['flen']])
for s in segs:
    if s['idx'] not in code:
        continue
    c = code[s['idx']]
    for at, rt, off, a, b in s['relocs']:
        if rt & 3 == 0 and a != 0xff:
            tgt = ('seg', a, b)
        elif rt & 3 == 1:
            tgt = ('imp', mods[a - 1], b)
        else:
            continue
        o = off
        seen = set()
        while True:
            nxt = c[o] | c[o + 1] << 8
            if at == 3:
                farref[(s['idx'], o)] = tgt
            elif at == 2:
                farref[(s['idx'], o, 'sel')] = tgt
            if rt & 4 or nxt == 0xffff or nxt in seen:
                break
            seen.add(nxt)
            o = nxt

md = Cs(CS_ARCH_X86, CS_MODE_16)
md.detail = True

def far_target(seg, ins):
    t = farref.get((seg, ins.address + 1))
    return t

entries = set()
entries.add((1, 2))
for (k, t) in farref.items():
    if len(k) == 2 and t[0] == 'seg' and t[1] in code:
        entries.add((t[1], t[2]))

funcs = {}
work = list(entries)
done = set()
while work:
    ent = work.pop()
    if ent in done:
        continue
    done.add(ent)
    seg, start = ent
    c = code[seg]
    f = dict(seg=seg, off=start, blocks=[], ncalls=set(), fcalls=set(), imports=set(), globals=set(),
             ports=set(), ints=set(), rets=set(), end=start, insns=0, indirect=0, ok=True)
    todo = [start]
    visited = set()
    while todo:
        pc = todo.pop()
        if pc in visited or pc >= len(c):
            continue
        bstart = pc
        while pc < len(c) and pc not in visited:
            visited.add(pc)
            try:
                ins = next(md.disasm(bytes(c[pc:pc + 16]), pc, 1))
            except StopIteration:
                f['ok'] = False
                break
            f['insns'] += 1
            m = ins.mnemonic
            nxt = pc + ins.size
            f['end'] = max(f['end'], nxt)
            for op in ins.operands:
                if op.type == X86_OP_MEM and op.mem.base == X86_REG_INVALID and op.mem.index == X86_REG_INVALID:
                    if op.mem.segment in (X86_REG_INVALID, X86_REG_DS):
                        f['globals'].add(op.mem.disp & 0xffff)
            if m in ('in', 'out', 'insb', 'insw', 'outsb', 'outsw'):
                for op in ins.operands:
                    if op.type == X86_OP_IMM:
                        f['ports'].add(op.imm)
                if 'dx' in ins.op_str:
                    f['ports'].add('dx')
            if m == 'int':
                f['ints'].add(ins.operands[0].imm)
            if m in ('ret', 'retf', 'iret'):
                n = ins.operands[0].imm if ins.operands else 0
                f['rets'].add((m, n))
                break
            if m == 'lcall':
                t = far_target(seg, ins)
                if t and t[0] == 'seg':
                    f['fcalls'].add((t[1], t[2]))
                    work.append((t[1], t[2]))
                elif t and t[0] == 'imp':
                    f['imports'].add('%s.%s' % (t[1], KORD.get(t[2], t[2]) if t[1] == 'KERNEL' else t[2]))
                elif ins.operands and ins.operands[0].type == X86_OP_MEM:
                    f['indirect'] += 1
            elif m == 'call':
                op = ins.operands[0]
                if op.type == X86_OP_IMM:
                    f['ncalls'].add((seg, op.imm & 0xffff))
                    work.append((seg, op.imm & 0xffff))
                else:
                    f['indirect'] += 1
            elif m == 'jmp':
                op = ins.operands[0]
                if op.type == X86_OP_IMM:
                    todo.append(op.imm & 0xffff)
                else:
                    f['indirect'] += 1
                break
            elif m == 'ljmp':
                f['indirect'] += 1
                break
            elif m.startswith('j') or m.startswith('loop') or m == 'jcxz':
                todo.append(ins.operands[0].imm & 0xffff)
            elif m == 'hlt':
                break
            pc = nxt
        f['blocks'].append((bstart, pc))
    f['size'] = len(visited)
    funcs[ent] = f

callers = collections.defaultdict(set)
for k, f in funcs.items():
    for t in f['ncalls'] | f['fcalls']:
        callers[t].add(k)

out = []
for k in sorted(funcs):
    f = funcs[k]
    out.append(dict(
        name='seg%d_%04x' % k, seg=k[0], off=k[1], end=f['end'], insns=f['insns'],
        rets=sorted(['%s %d' % r for r in f['rets']]),
        far=any(r[0] == 'retf' for r in f['rets']),
        callees=sorted('seg%d_%04x' % t for t in f['ncalls'] | f['fcalls']),
        callers=sorted('seg%d_%04x' % t for t in callers[k]),
        imports=sorted(f['imports']), globals=sorted(f['globals']),
        ports=sorted(str(p) if isinstance(p, str) else '%x' % p for p in f['ports']),
        ints=sorted('%x' % i for i in f['ints']), indirect=f['indirect'],
    ))
json.dump(out, open(outdir + '/functions.json', 'w'), indent=0)
# summary
leaf = [f for f in out if not f['callees']]
print('functions:', len(out), 'leaf:', len(leaf), 'total insns:', sum(f['insns'] for f in out))
per = collections.Counter(f['seg'] for f in out)
for sgi in sorted(per):
    print('  seg%d: %d functions, %d insns' % (sgi, per[sgi], sum(f['insns'] for f in out if f['seg'] == sgi)))
