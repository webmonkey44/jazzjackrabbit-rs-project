#!/usr/bin/env python3
"""Disassemble a MASI PMOD16 driver (MDRV*.MUS): the whole image is one
segment (header at offset 0, code and data addressed through the same
selector, DS = cs:[4Ch]). Labels the dispatch table (header +28h entry:
`call [bx+T]`) and the header entry points.
usage: drvdis.py DRIVER.MUS [start end]"""
import sys, struct
from capstone import Cs, CS_ARCH_X86, CS_MODE_16

d = open(sys.argv[1], 'rb').read()
u32 = lambda o: struct.unpack_from('<I', d, o)[0]
u16 = lambda o: struct.unpack_from('<H', d, o)[0]
md = Cs(CS_ARCH_X86, CS_MODE_16)
labels = {}
for o, n in [(0x28, 'entry_dispatch'), (0x2C, 'entry_2c'), (0x30, 'entry_30')]:
    v = u32(o)
    if 0 < v < len(d):
        labels.setdefault(v, n)
# the dispatch: shl bx,1 / call word [bx+T]
disp = u32(0x28)
tab = None
for ins in md.disasm(d[disp:disp + 40], disp):
    if ins.mnemonic == 'call' and 'bx +' in ins.op_str:
        tab = int(ins.op_str.split('+')[1].strip(' ]'), 16)
        break
if tab:
    i = 0
    while tab + 2 * i < disp:
        v = u16(tab + 2 * i)
        if v and v < len(d):
            labels.setdefault(v, 'fn_%02x' % i)
            if not labels[v].startswith('fn_'):
                pass
            elif labels[v] != 'fn_%02x' % i:
                labels[v] += ',%02x' % i
        i += 1
start = int(sys.argv[2], 16) if len(sys.argv) > 2 else u32(0x1C)
end = int(sys.argv[3], 16) if len(sys.argv) > 3 else len(d)
off = start
marks = sorted(a for a in labels if start <= a < end)
while off < end:
    # decode up to the next label, so a label inside a mis-decoded
    # instruction (data before it) restarts the sweep there
    nxt = next((a for a in marks if a > off), end)
    got = False
    for ins in md.disasm(d[off:nxt], off):
        if ins.address in labels:
            print('\n%s:' % labels[ins.address])
        print('%04x: %-22s %-7s %s' % (ins.address, ins.bytes.hex(), ins.mnemonic, ins.op_str))
        off = ins.address + ins.size
        got = True
    if off < nxt:
        if off in labels:
            print('\n%s:' % labels[off])
        print('%04x: %02x                     db' % (off, d[off]))
        off += 1
