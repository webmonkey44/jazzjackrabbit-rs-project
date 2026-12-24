import sys, collections
sys.path.insert(0, 'tools')
from nedump import parse
from capstone import *
d,h,mods,segs = parse(sys.argv[1])
md = Cs(CS_ARCH_X86, CS_MODE_16)
mn = collections.Counter(); pref66=0; ints=collections.Counter(); ports=collections.Counter()
for s in segs:
    if s['flags'] & 1 or not s['foff']: continue
    code = d[s['foff']:s['foff']+s['flen']]
    for ins in md.disasm(code, 0):
        mn[ins.mnemonic]+=1
        if ins.bytes[0] in (0x66,0x67) or 0x66 in ins.bytes[:3]: pref66+=1
        if ins.mnemonic=='int': ints[ins.op_str]+=1
        if ins.mnemonic in ('in','out'): ports[ins.op_str]+=1
print('66/67 prefixed', pref66)
print('ints', ints)
print('ports', ports)
print(sorted(mn.items(), key=lambda x:-x[1]))
for s in segs:
  for at,rt,off,a,b in s['relocs']:
    if rt&3==1: print('seg',s['idx'],'atype',at,'off',hex(off),mods[a-1],b)
