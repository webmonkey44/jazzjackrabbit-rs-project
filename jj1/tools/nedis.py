#!/usr/bin/env python3
"""Disassemble an NE segment with relocation annotations. usage: dis.py EXE seg [start] [len]"""
import sys
sys.path.insert(0, 'tools')
from nedump import parse, impname
from capstone import *
KORD = {15:'GlobalAlloc',17:'GlobalFree',18:'GlobalLock',19:'GlobalUnlock',21:'GlobalHandle',91:'InitTask',
        114:'__AHINCR',132:'GetWinFlags',171:'AllocDStoCSAlias',174:'__A000H',175:'AllocSelector',176:'FreeSelector',
        177:'PrestoChangoSelector',181:'__B000H',182:'__B800H',184:'GlobalDOSAlloc',185:'GlobalDOSFree',193:'__0040H'}
d,h,mods,segs = parse(sys.argv[1])
sn = int(sys.argv[2]); s = segs[sn-1]
start = int(sys.argv[3],16) if len(sys.argv)>3 else 0
ln = int(sys.argv[4],16) if len(sys.argv)>4 else s['flen']-start
code = d[s['foff']:s['foff']+s['flen']]
# apply relocation chains to know which offsets are relocated
rel = {}
for at,rt,off,a,b in s['relocs']:
    if rt&3==0:
        tgt = ('seg%d:%04x'%(a,b)) if a!=0xff else 'movable(%d,%d)'%(a,b)
    elif rt&3==1:
        tgt = '%s.%s'%(mods[a-1], KORD.get(b,b) if mods[a-1]=='KERNEL' else b)
    else:
        tgt = '%s.%s'%(mods[a-1], impname(d,h,b))
    o = off
    additive = rt & 4
    seen=set()
    while True:
        rel[o] = (at, tgt)
        if additive: break
        nxt = code[o] | code[o+1]<<8
        if nxt == 0xffff or nxt in seen: break
        seen.add(nxt); o = nxt
md = Cs(CS_ARCH_X86, CS_MODE_16)
md.skipdata = True
for ins in md.disasm(code[start:start+ln], start):
    ann = ''
    for k in range(ins.address, ins.address+ins.size):
        if k in rel: ann += ' ; ->%s(t%d)' % (rel[k][1], rel[k][0])
    print('%04x: %-20s %s %s%s' % (ins.address, ins.bytes.hex(), ins.mnemonic, ins.op_str, ann))
