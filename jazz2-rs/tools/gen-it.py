#!/usr/bin/env python3
"""Writes synthetic Impulse Tracker modules for differential testing of crates/modplay against libopenmpt.

    tools/gen-it.py OUT.it SEED [kind]

kind: 'plain' (IT 2.14 sample mode), 'inst' (instruments, envelopes, NNAs, filters), 'mpt' (OpenMPT-saved with
extension chunks), 'old' (cmwt < 2.00 instruments), 'any' (default: chosen from the seed).
All content is generated (random waveforms and patterns). Effects whose result depends on libopenmpt's random
generator (random waveforms, swing) are avoided.
"""
import math, random, struct, sys

out, seed = sys.argv[1], int(sys.argv[2])
kind = sys.argv[3] if len(sys.argv) > 3 else 'any'
R = random.Random(seed)
if kind == 'any':
    kind = R.choice(['plain', 'inst', 'mpt', 'old'])

def chance(p):
    return R.random() < p

num_channels = R.randint(2, 12)
num_samples = R.randint(1, 6)
num_ins = R.randint(1, 5) if kind != 'plain' else 0
num_pats = R.randint(1, 4)
orders = [R.randrange(num_pats) for _ in range(R.randint(1, 6))]
if chance(0.2):
    orders.insert(R.randrange(len(orders) + 1), 0xFE)
orders.append(0xFF)

if kind == 'mpt':
    cwtv, cmwt, reserved = 0x5000 | R.choice([0x117, 0x120, 0x126, 0x128, 0x129, 0x130, 0x131]), 0x0214, 0
    if (cwtv & 0xFFF) >= 0x129:
        reserved = R.randrange(0x10000)
    if chance(0.3):
        reserved = struct.unpack('<I', b'OMPT')[0]
elif kind == 'old':
    cwtv, cmwt, reserved = 0x0100, 0x0100, 0
else:
    cwtv, cmwt, reserved = R.choice([(0x0214, 0x0214, 0), (0x0215, 0x0214, 0x1234), (0x1050 + R.randrange(5000), 0x0214, 0)])

flags = 0x01 | (0x04 if num_ins else 0)
if chance(0.6): flags |= 0x08          # linear slides
if chance(0.3): flags |= 0x10          # old effects
if chance(0.3): flags |= 0x20          # compat Gxx
if chance(0.2): flags |= 0x1000        # extended filter range
special = 0x04 if chance(0.5) else 0
if chance(0.3): special |= 0x08        # embedded MIDI config

def env_bytes(offset, kind_):
    if not chance(0.7):
        return bytes(82)
    n = R.randint(2, 8)
    fl = 0x01
    ticks = sorted(R.sample(range(1, 200), n - 1))
    ticks = [0] + ticks
    lpb = R.randrange(n); lpe = R.randint(lpb, n - 1)
    slb = R.randrange(n); sle = R.randint(slb, n - 1)
    if chance(0.5): fl |= 0x02
    if chance(0.5): fl |= 0x04
    if chance(0.2): fl |= 0x08
    if kind_ == 'pitch' and chance(0.4): fl |= 0x80
    b = bytes([fl, n, lpb, lpe, slb, sle])
    for i in range(25):
        if i < n:
            v = R.randint(0, 64) if offset == 0 else R.randint(-32, 32)
            b += struct.pack('<bH', v, ticks[i])
        else:
            b += bytes(3)
    return b + b'\0'

def instrument():
    b = bytearray(554)
    b[0:4] = b'IMPI'
    if cmwt < 0x200:
        b[17] = 0x01 if chance(0.7) else 0  # flags
        n = R.randint(2, 6)
        b[18] = R.randrange(n); b[19] = R.randint(b[18], n - 1)
        b[20] = R.randrange(n); b[21] = b[20]
        b[24:26] = struct.pack('<H', R.randint(0, 128))
        b[26] = R.randint(0, 1); b[27] = R.randint(0, 1)
        b[28:30] = struct.pack('<H', cwtv)
        for i in range(120):
            b[64 + i * 2] = max(0, min(119, i + R.choice([0, 0, 0, -12, 7])))
            b[65 + i * 2] = R.randint(0, num_samples)
        t = 0
        for i in range(25):
            if i < n:
                b[504 + i * 2] = t; b[505 + i * 2] = R.randint(0, 64); t += R.randint(1, 30)
            else:
                b[504 + i * 2] = 0xFF; break
        b[32:58] = b'old instrument'.ljust(26, b'\0')
        return bytes(b)
    b[17] = R.randint(0, 3)        # NNA
    b[18] = R.randint(0, 3)        # DCT
    b[19] = R.randint(0, 2)        # DCA
    b[20:22] = struct.pack('<H', R.choice([0, 8, 32, 128, 256]))
    b[22] = R.randint(-32, 32) & 0xFF if chance(0.3) else 0
    b[23] = R.randint(0, 119)
    b[24] = R.randint(32, 128)
    b[25] = R.randint(0, 64) | (0x80 if chance(0.5) else 0)
    b[28:30] = struct.pack('<H', cwtv)
    b[32:58] = b'instrument'.ljust(26, b'\0')
    b[58] = (R.randint(20, 127) | 0x80) if chance(0.3) else R.randint(0, 127)
    b[59] = (R.randint(0, 127) | 0x80) if chance(0.3) else R.randint(0, 127)
    b[60] = 0; b[61] = 0xFF; b[62] = 0xFF; b[63] = 0xFF
    for i in range(120):
        b[64 + i * 2] = max(0, min(119, i + R.choice([0, 0, 0, -12, 5])))
        b[65 + i * 2] = R.randint(0, num_samples) if chance(0.9) else 0
    b[304:386] = env_bytes(0, 'vol')
    b[386:468] = env_bytes(32, 'pan')
    b[468:550] = env_bytes(32, 'pitch')
    return bytes(b)

def waveform(n, b16, stereo):
    kind_ = R.choice(['sine', 'saw', 'noise', 'square'])
    period = R.randint(8, 200)
    amp = R.uniform(0.2, 1.0)
    chans = []
    for c in range(2 if stereo else 1):
        vals = []
        for i in range(n):
            ph = (i % period) / period
            if kind_ == 'sine': v = math.sin(2 * math.pi * ph)
            elif kind_ == 'saw': v = 2 * ph - 1
            elif kind_ == 'square': v = 1 if ph < 0.5 else -1
            else: v = R.uniform(-1, 1)
            vals.append(int(v * amp * (32767 if b16 else 127)))
        chans.append(vals)
    return chans

def sample_data(n, b16, stereo, cvt, flags_):
    if flags_ & 0x08:
        # compressed: random bit streams in blocks (any stream decodes to something)
        out = b''
        for _ in range(2 if stereo else 1):
            for _ in range(R.randint(1, 3)):
                blk = bytes(R.randrange(256) for _ in range(R.randint(4, 300)))
                out += struct.pack('<H', len(blk)) + blk
        return out
    if not b16 and cvt == 0xFF:
        table = bytes(R.randint(-20, 20) & 0xFF for _ in range(16))
        return table + bytes(R.randrange(256) for _ in range((n + 1) // 2))
    chans = waveform(n, b16, stereo)
    out = b''
    for vals in chans:
        prev = 0
        for v in vals:
            if cvt & 0x04 and not (cvt & 0x08 and b16):    # delta
                d = (v - prev); prev = v
                v = d
            if not (cvt & 0x01):                          # unsigned
                v = v + (32768 if b16 else 128)
            if b16:
                if cvt & 0x08:                            # PTM 8-bit delta to 16
                    out += bytes([R.randrange(256), R.randrange(256)])
                else:
                    out += struct.pack('>H' if cvt & 0x02 else '<H', v & 0xFFFF)
            else:
                out += bytes([v & 0xFF])
    if chance(0.1):
        out = out[:len(out) * 3 // 4]   # truncated sample data
    return out

samples = []
for s in range(num_samples):
    n = R.randint(16, 3000)
    b16 = chance(0.5)
    stereo = chance(0.2)
    f = 0x01 | (0x02 if b16 else 0) | (0x04 if stereo else 0)
    if chance(0.15): f |= 0x08
    cvt = 0x01
    r = R.random()
    if r < 0.15: cvt = 0x00
    elif r < 0.25: cvt = 0x05      # delta
    elif r < 0.3 and b16: cvt = 0x03   # big endian
    elif r < 0.35 and not b16 and not f & 0x08 and not stereo: cvt = 0xFF   # ADPCM
    elif r < 0.4 and b16: cvt = 0x09   # PTM
    if f & 0x08 and chance(0.5): cvt |= 0x04   # IT215
    ls = R.randrange(n); le_ = R.randint(ls + 1, n)
    ss = R.randrange(n); se = R.randint(ss + 1, n)
    if chance(0.6): f |= 0x10
    if chance(0.3): f |= 0x20
    if chance(0.3): f |= 0x40
    if chance(0.2): f |= 0x80
    vib = (R.randint(0, 64), R.randint(0, 32), R.randint(0, 255), R.choice([0, 1, 2, 4])) if chance(0.3) else (0, 0, 0, 0)
    hdr = dict(gvl=R.randint(20, 64), flags=f, vol=R.randint(10, 64), cvt=cvt,
               dfp=R.randint(0, 64) | (0x80 if chance(0.3) else 0), length=n, ls=ls, le=le_,
               c5=R.choice([8363, 22050, 44100, R.randint(2000, 60000)]), ss=ss, se=se, vib=vib)
    samples.append((hdr, sample_data(n, b16, stereo, cvt, f)))

# Pattern data
VOLS = list(range(0, 65)) + list(range(128, 193)) + list(range(65, 125)) + list(range(193, 213))
EFFECTS = 'ABCDEFGHIJKLMNOPQRSTUVWXZ'

def effect():
    c = R.choice(EFFECTS)
    p = R.randrange(256)
    if c == 'A': p = R.randint(1, 12)
    elif c == 'T': p = R.choice([R.randint(32, 255), R.randint(0, 0x1F)])
    elif c == 'B': p = R.randrange(len(orders))
    elif c == 'C': p = R.randint(0, 20)
    elif c == 'S':
        x = R.choice([0x1, 0x2, 0x6, 0x7, 0x8, 0x9, 0xA, 0xB, 0xC, 0xD, 0xE, 0x3, 0x4, 0x5])
        y = R.randrange(16)
        if x in (3, 4, 5) and y & 3 == 3: y &= ~1
        if x == 0x9: y = R.choice([0, 1, 0xE, 0xF, 8])   # S99 (reverb) is not ported
        p = (x << 4) | y
    elif c == 'V': p = R.randint(0, 128)
    elif c == 'M': p = R.randint(0, 64)
    elif c == 'Z': p = R.randrange(0x90)
    return ord(c) - 0x40, p

patterns = []
for _ in range(num_pats):
    rows = R.choice([16, 32, 64, R.randint(1, 100)])
    cells = []
    for r in range(rows):
        row = []
        for ch in range(num_channels):
            if not chance(0.35):
                continue
            note = instr = vol = cmd = None
            if chance(0.6):
                note = R.choice([R.randint(24, 96)] * 8 + [254, 255, 246, 253])
            if chance(0.6):
                instr = R.randint(1, max(num_ins, num_samples) + (1 if chance(0.05) else 0))
            if chance(0.3):
                vol = R.choice(VOLS)
            if chance(0.4):
                cmd = effect()
            row.append((ch, note, instr, vol, cmd))
        cells.append(row)
    patterns.append((rows, cells))

import os
KEEP = [int(x) for x in os.environ['GEN_KEEP'].split(',')] if os.environ.get('GEN_KEEP') else None

def pack_pattern(rows, cells):
    if KEEP is not None:
        cells = [[c for c in row if c[0] in KEEP] for row in cells]
    out = bytearray()
    last = {}
    lastmask = {}
    for row in cells:
        for ch, note, instr, vol, cmd in row:
            lv = last.setdefault(ch, [None, None, None, None])
            mask = 0
            body = b''
            for i, (val, bit) in enumerate([(note, 1), (instr, 2), (vol, 4), (cmd, 8)]):
                if val is None:
                    continue
                if lv[i] == val and chance(0.7):
                    mask |= bit << 4
                else:
                    mask |= bit
                    body += bytes(val) if isinstance(val, tuple) else bytes([val])
                    lv[i] = val
            if mask == 0:
                continue
            if lastmask.get(ch) == mask and chance(0.8):
                out += bytes([ch + 1]) + body
            else:
                out += bytes([(ch + 1) | 0x80, mask]) + body
                lastmask[ch] = mask
        out += b'\0'
    return bytes(out)

# Layout
hdr = bytearray(192)
hdr[0:4] = b'IMPM'
hdr[4:30] = b'generated test song'.ljust(26, b'\0')
hdr[30] = 4; hdr[31] = 16
struct.pack_into('<HHHHHHHH', hdr, 32, len(orders), num_ins, num_samples, num_pats, cwtv, cmwt, flags, special)
hdr[48] = R.randint(64, 128); hdr[49] = R.choice([48, 64, 100, 128]); hdr[50] = R.randint(2, 8); hdr[51] = R.randint(80, 200)
hdr[52] = 128; hdr[53] = 0
struct.pack_into('<HII', hdr, 54, 0, 0, reserved)
for c in range(64):
    hdr[64 + c] = R.choice([32, R.randint(0, 64), 100]) if c < num_channels else (R.choice([32, 0xA0]))
    if chance(0.05): hdr[64 + c] |= 0x80
    hdr[128 + c] = R.randint(32, 64)

body = bytearray(hdr) + bytes(orders)
ptr_pos = len(body)
body += bytes(4 * (num_ins + num_samples + num_pats))
if special & 0x08:
    cfg = bytearray(153 * 32)
    def put(i, s):
        cfg[i * 32:i * 32 + len(s)] = s
    put(0, b'FF'); put(1, b'FC'); put(3, b'9c n v'); put(4, b'9c n 0'); put(8, b'Cc p')
    put(9, b'F0F000z'); put(10, b'F0F001z')
    for i in range(16):
        put(25 + i, b'F0F001%02X' % (i * 8))
    for i in range(16, 32):
        put(25 + i, b'F0F000%02X' % ((i - 16) * 8))
    body += cfg
ptrs = []
for i in range(num_ins):
    ptrs.append(len(body)); body += instrument()
sample_hdr_pos = []
for i in range(num_samples):
    ptrs.append(len(body)); sample_hdr_pos.append(len(body)); body += bytes(80)
for rows, cells in patterns:
    data = pack_pattern(rows, cells)
    ptrs.append(len(body))
    body += struct.pack('<HH4x', len(data), rows) + data
for (h, data), pos in zip(samples, sample_hdr_pos):
    sp = len(body)
    body += data
    s = bytearray(80)
    s[0:4] = b'IMPS'
    s[17] = h['gvl']; s[18] = h['flags']; s[19] = h['vol']
    s[20:46] = b'sample'.ljust(26, b'\0')
    s[46] = h['cvt']; s[47] = h['dfp']
    struct.pack_into('<IIIIIII', s, 48, h['length'], h['ls'], h['le'], h['c5'], h['ss'], h['se'], sp)
    s[76:80] = bytes(h['vib'])
    body[pos:pos + 80] = s
struct.pack_into('<%dI' % len(ptrs), body, ptr_pos, *ptrs)

if kind == 'mpt' and num_ins:
    # instrument extensions
    ext = b'XTPM'
    def field(code, size, vals):
        return code + struct.pack('<H', size) + b''.join(vals)
    ext += field(b'..OF', 4, [struct.pack('<I', R.randint(0, 2000)) for _ in range(num_ins)])
    ext += field(b'..SC', 1, [bytes([0]) for _ in range(num_ins)])
    ext += field(b'..MF', 1, [bytes([R.choice([0, 1, 0xFF])]) for _ in range(num_ins)])
    ext += field(b'..RV', 2, [struct.pack('<H', R.choice([0, 0, 500, 2000])) for _ in range(num_ins)])
    body += ext
    song = b'STPM'
    def sfield(code, data):
        return code + struct.pack('<H', len(data)) + data
    song += sfield(b'.BPR', struct.pack('<I', R.choice([4, 3, 6])))
    song += sfield(b'.MPR', struct.pack('<I', 16))
    song += sfield(b'..MT', struct.pack('<I', R.choice([0, 0, 1, 2])))
    song += sfield(b'.MMP', struct.pack('<I', R.choice([0, 1, 2, 3, 4])))
    song += sfield(b'.APS', struct.pack('<I', R.choice([48, 64, 128])))
    if chance(0.7):
        bits = R.getrandbits(117)
        # kMODSampleSwap (bit 85) swaps samples inside the mixer without reselecting the mix
        # function; libopenmpt then reads past the buffer end when the format differs (UB)
        if len({h['flags'] & 0x06 for h, _ in samples}) > 1:
            bits &= ~(1 << 85)
        song += sfield(b'.FSM', bits.to_bytes(15, 'little'))
    body += song

open(out, 'wb').write(bytes(body))
print(kind)
