#!/usr/bin/env python3
"""Writes synthetic Scream Tracker 3 modules for differential testing of crates/modplay against libopenmpt.

    tools/gen-s3m.py OUT.s3m SEED [kind]

kind: 'st3' (Scream Tracker 3.20, GUS or SB fingerprint), 'it' (Impulse Tracker export), 'schism', 'mpt'
(OpenMPT), 'modplug' (old ModPlug fingerprint), 'any' (default: chosen from the seed). Generated content only.
"""
import math, os, random, struct, sys

out, seed = sys.argv[1], int(sys.argv[2])
kind = sys.argv[3] if len(sys.argv) > 3 else 'any'
R = random.Random(seed)
if kind == 'any':
    kind = R.choice(['st3', 'st3', 'it', 'schism', 'mpt', 'modplug'])
KEEP = [int(x) for x in os.environ['GEN_KEEP'].split(',')] if os.environ.get('GEN_KEEP') else None

def chance(p):
    return R.random() < p

num_channels = R.randint(2, 16)
num_samples = R.randint(1, 6)
num_pats = R.randint(1, 4)
orders = [R.randrange(num_pats) for _ in range(R.randint(1, 6))]
if chance(0.2):
    orders.insert(R.randrange(len(orders) + 1), 0xFE)
orders.append(0xFF)
if len(orders) % 2:
    orders.append(0xFF)

flags = 0
special = 0
reserved2 = 0
if kind == 'st3':
    cwtv = R.choice([0x1320, 0x1320, 0x1301, 0x1300])
    if chance(0.2): flags |= 0x10
    if chance(0.2): flags |= 0x40
    if chance(0.1): flags |= 0x01
elif kind == 'it':
    cwtv = R.choice([0x3214, 0x3216, 0x3200])
elif kind == 'schism':
    cwtv = 0x4050 + R.randrange(5000)
elif kind == 'mpt':
    cwtv = 0x5000 | R.choice([0x117, 0x120, 0x126, 0x129, 0x130, 0x131])
    reserved2 = R.randrange(0x10000) if (cwtv & 0xFFF) >= 0x129 else 0
else:
    cwtv = 0x1320
    flags = R.choice([0, 0x10, 0x40, 0x50])
    while len(orders) % 16:
        orders.append(0xFF)
format_version = R.choice([2, 2, 2, 1])
master = R.choice([0xB0, 0x30, 0x80 | R.randint(0x10, 0x7F), R.randint(0, 0x7F), 2])

def waveform(n, b16):
    kind_ = R.choice(['sine', 'saw', 'noise', 'square'])
    period = R.randint(8, 200)
    amp = R.uniform(0.2, 1.0)
    vals = []
    for i in range(n):
        ph = (i % period) / period
        if kind_ == 'sine': v = math.sin(2 * math.pi * ph)
        elif kind_ == 'saw': v = 2 * ph - 1
        elif kind_ == 'square': v = 1 if ph < 0.5 else -1
        else: v = R.uniform(-1, 1)
        vals.append(int(v * amp * (32767 if b16 else 127)))
    return vals

samples = []
for s in range(num_samples):
    n = R.randint(16, 3000)
    b16 = chance(0.4)
    stereo = chance(0.15)
    stype = 1 if chance(0.95) else 0
    pack = 0x04 if (chance(0.1) and not b16 and not stereo) else 0
    data = b''
    if pack:
        data = bytes(R.randint(-20, 20) & 0xFF for _ in range(16)) + bytes(R.randrange(256) for _ in range((n + 1) // 2))
    else:
        for c in range(2 if stereo else 1):
            for v in waveform(n, b16):
                if format_version == 2:
                    v += 32768 if b16 else 128
                data += struct.pack('<H', v & 0xFFFF) if b16 else bytes([v & 0xFF])
    if chance(0.1):
        data = data[:len(data) * 3 // 4]
    ls = R.randrange(n); le_ = R.randint(ls + 1, n + 10)
    sflags = (0x01 if chance(0.6) else 0) | (0x02 if stereo else 0) | (0x04 if b16 else 0)
    samples.append(dict(type=stype, n=n, ls=ls, le=le_, vol=R.randint(0, 70), pack=pack, flags=sflags,
                        c5=R.choice([8363, 22050, 44100, R.randint(500, 70000)]), gus=R.choice([0, 0, 1, 0x100, 0x2000]),
                        data=data))
if kind == 'st3' and chance(0.5):
    for s in samples:
        s['gus'] = 0
    samples[0]['gus'] = R.choice([0, 1, 0x40])

EFFECTS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'
def effect():
    c = R.choice(EFFECTS)
    p = R.randrange(256)
    if c == 'A': p = R.randint(0, 12)
    elif c == 'T': p = R.choice([R.randint(32, 255), R.randint(0, 0x1F)])
    elif c == 'B': p = R.randrange(len(orders))
    elif c == 'C': p = R.choice([0, 0x10, 0x25, 0x63, R.randrange(256)])
    elif c == 'S':
        x = R.choice([0x1, 0x2, 0x3, 0x4, 0x5, 0x6, 0x8, 0x9, 0xA, 0xB, 0xC, 0xD, 0xE])
        y = R.randrange(16)
        if x in (3, 4, 5) and y & 3 == 3: y &= ~1
        if x == 0x9: y = R.choice([0, 1, 0xE, 0xF, 8])
        p = (x << 4) | y
    elif c == 'V': p = R.randint(0, 70)
    elif c == 'Y':
        p = R.randrange(256)
    elif c == 'Z': p = R.choice([R.randrange(0x10), R.randrange(0x90)])
    return ord(c) - 0x40, p

patterns = []
for _ in range(num_pats):
    out_ = bytearray()
    for r in range(64):
        for ch in range(num_channels):
            if not chance(0.35) or (KEEP is not None and ch not in KEEP):
                continue
            info = ch
            body = b''
            if chance(0.6):
                info |= 0x20
                note = R.choice([((R.randint(1, 7)) << 4) | R.randint(0, 11)] * 8 + [0xFE, 0xFF])
                body += bytes([note, R.randint(0, num_samples + (1 if chance(0.05) else 0))])
            if chance(0.3):
                info |= 0x40
                body += bytes([R.choice([R.randint(0, 64), R.randint(128, 192), R.randint(65, 127)])])
            if chance(0.4):
                info |= 0x80
                body += bytes(effect())
            if info & 0xE0:
                out_ += bytes([info]) + body
        out_ += b'\0'
    patterns.append(bytes(out_))

hdr = bytearray(96)
hdr[0:28] = b'generated s3m'.ljust(28, b'\0')
hdr[28] = 0x1A; hdr[29] = 0x10
struct.pack_into('<HHHHHH', hdr, 32, len(orders), num_samples, num_pats, flags, cwtv, format_version)
hdr[44:48] = b'SCRM'
hdr[48] = R.randint(20, 64); hdr[49] = R.randint(2, 8); hdr[50] = R.choice([R.randint(60, 200), R.randint(0, 40)])
hdr[51] = master; hdr[52] = 0; hdr[53] = 0xFC if chance(0.6) else 0
struct.pack_into('<H', hdr, 54, reserved2)
for c in range(32):
    if c < num_channels:
        hdr[64 + c] = R.choice([c % 8, 8 + c % 8, R.randint(0, 15)]) | (0x80 if chance(0.05) else 0)
    else:
        hdr[64 + c] = 0xFF
body = bytearray(hdr) + bytes(orders)
para_pos = len(body)
body += bytes(2 * (num_samples + num_pats))
if hdr[53] == 0xFC:
    body += bytes(R.choice([0x20 | R.randrange(16), R.randrange(16)]) for _ in range(32))

def align():
    while len(body) % 16:
        body.append(0)

paras = []
smp_hdr_pos = []
for s in samples:
    align(); paras.append(len(body) // 16); smp_hdr_pos.append(len(body)); body += bytes(80)
for p in patterns:
    align(); paras.append(len(body) // 16)
    body += struct.pack('<H', len(p) + 2) + p
for s, pos in zip(samples, smp_hdr_pos):
    align(); dp = len(body) // 16
    body += s['data']
    h = bytearray(80)
    h[0] = s['type']
    h[1:13] = b'sample.raw'.ljust(12, b'\0')
    h[13] = (dp >> 16) & 0xFF; h[14] = dp & 0xFF; h[15] = (dp >> 8) & 0xFF
    struct.pack_into('<III', h, 16, s['n'], s['ls'], s['le'])
    h[28] = s['vol']; h[30] = s['pack']; h[31] = s['flags']
    struct.pack_into('<I', h, 32, s['c5'])
    struct.pack_into('<H', h, 40, s['gus'])
    h[48:76] = b'sample'.ljust(28, b'\0')
    h[76:80] = b'SCRS'
    body[pos:pos + 80] = h
struct.pack_into('<%dH' % len(paras), body, para_pos, *paras)
open(out, 'wb').write(bytes(body))
print(kind)
