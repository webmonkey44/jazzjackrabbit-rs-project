#!/usr/bin/env python3
"""Compact listing of one or more functions: fn.py segN_off [...]
Annotates far/near call targets and globals with names from analysis/names.json."""
import sys, json, os
sys.path.insert(0, 'tools')
from nedump import parse
from capstone import Cs, CS_ARCH_X86, CS_MODE_16
d, h, mods, segs = parse('jazz/JazzHH/JAZZ.EXE')
F = {f['name']: f for f in json.load(open('analysis/v13/functions.json'))}
names = json.load(open('analysis/names.json')) if os.path.exists('analysis/names.json') else {}
KORD = {15: 'GlobalAlloc', 17: 'GlobalFree', 18: 'GlobalLock', 19: 'GlobalUnlock', 21: 'GlobalHandle', 91: 'InitTask',
        132: 'GetWinFlags', 171: 'AllocDStoCSAlias', 175: 'AllocSelector', 176: 'FreeSelector',
        177: 'PrestoChangoSelector', 184: 'GlobalDOSAlloc', 185: 'GlobalDOSFree'}
rel = {}
for s in segs:
    if s['flags'] & 1 or not s['foff']:
        continue
    c = d[s['foff']:s['foff'] + s['flen']]
    for at, rt, off, a, b in s['relocs']:
        if rt & 3 == 0 and a != 0xff: t = 'seg%d_%04x' % (a, b)
        elif rt & 3 == 1: t = '%s.%s' % (mods[a - 1], KORD.get(b, b))
        else: continue
        o = off; seen = set()
        while True:
            rel[(s['idx'], o)] = (at, t)
            nxt = c[o] | c[o + 1] << 8
            if rt & 4 or nxt == 0xffff or nxt in seen: break
            seen.add(nxt); o = nxt
md = Cs(CS_ARCH_X86, CS_MODE_16)
def nm(t):
    n = names.get(t)
    return '%s<%s>' % (t, n) if n else t
for arg in sys.argv[1:]:
    f = F[arg]
    s = segs[f['seg'] - 1]
    code = d[s['foff']:s['foff'] + s['flen']]
    print('== %s %s  insns=%d rets=%s callers=%d' % (arg, names.get(arg, ''), f['insns'], f['rets'], len(f['callers'])))
    for ins in md.disasm(code[f['off']:f['end']], f['off']):
        ann = ''
        for k in range(ins.address, ins.address + ins.size):
            if (f['seg'], k) in rel:
                at, t = rel[(f['seg'], k)]
                if at == 3: ann = ' -> ' + nm(t)
                elif at == 2: ann = ' sel:' + t.split('_')[0]
        ops = ins.op_str
        if ins.mnemonic == 'call' and ops.startswith('0x'):
            ann = ' -> ' + nm('seg%d_%04x' % (f['seg'], int(ops, 16)))
        g = names.get('g_%s' % ops.split('[')[-1].split(']')[0]) if '[0x' in ops else None
        if g: ann += ' ; ' + g
        mn = ins.mnemonic
        if ins.size == 1 and mn in ('cwde', 'cdq'):  # capstone mislabels 98h/99h in 16-bit code
            mn = {'cwde': 'cbw', 'cdq': 'cwd'}[mn]
        print('  %04x %-6s %s%s' % (ins.address, mn, ops if not ann.startswith(' ->') else '', ann))
