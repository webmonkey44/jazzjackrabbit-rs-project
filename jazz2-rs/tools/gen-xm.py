#!/usr/bin/env python3
"""Writes synthetic FastTracker 2 modules for differential testing of crates/modplay against libopenmpt.

    tools/gen-xm.py OUT.xm SEED [kind]

kind: 'ft2' (FastTracker v2.00 header: FT2 mix levels and ramping), 'clone' (FT2 clone / ModPlug detection),
'mpt' (OpenMPT-saved, with extension chunks and random play behaviours), 'old' (XM 1.02/1.03 layout),
'oldmpt' (ModPlug Tracker 1.0 alpha/beta: original mix levels, upgrade path), 'other' (unknown tracker),
'any' (default: chosen from the seed).
GEN_KEEP=0,3 keeps only the listed channels' pattern data.
"""
import os, random, struct, sys

out, seed = sys.argv[1], int(sys.argv[2])
kind = sys.argv[3] if len(sys.argv) > 3 else 'any'
R = random.Random(seed)
if kind == 'any':
    kind = R.choice(['ft2', 'ft2', 'clone', 'mpt', 'old', 'oldmpt', 'other'])
KEEP = [int(x) for x in os.environ['GEN_KEEP'].split(',')] if os.environ.get('GEN_KEEP') else None

def chance(p):
    return R.random() < p

num_channels = R.randint(2, 16)
num_ins = R.randint(1, 6)
num_pats = R.randint(1, 4)
orders = [R.randrange(num_pats) for _ in range(R.randint(1, 8))]
if kind in ('oldmpt', 'clone') and chance(0.3):
    orders.insert(R.randrange(len(orders) + 1), R.choice([0xFE, 0xFF]))
if chance(0.1):
    orders.append(num_pats + 3)    # missing pattern
version = R.choice([0x0102, 0x0103]) if kind == 'old' else 0x0104
no_random = kind == 'mpt'          # random play behaviours may route waveforms through libopenmpt's PRNG

# --- samples / instruments
def waveform(n, b16, stereo):
    chans = []
    for c in range(2 if stereo else 1):
        amp = (R.randint(2000, 30000) if b16 else R.randint(20, 120))
        shape = R.choice(['saw', 'square', 'noise', 'tri'])
        per = R.randint(8, 200)
        vals = []
        for i in range(n):
            ph = (i % per) / per
            if shape == 'saw': v = (2 * ph - 1) * amp
            elif shape == 'square': v = amp if ph < 0.5 else -amp
            elif shape == 'tri': v = (4 * abs(ph - 0.5) - 1) * amp
            else: v = R.randint(-amp, amp)
            vals.append(int(v))
        chans.append(vals)
    return chans

def delta_bytes(vals, b16):
    out = bytearray(); prev = 0
    for v in vals:
        d = v - prev; prev = v
        out += struct.pack('<H', d & 0xFFFF) if b16 else bytes([d & 0xFF])
    return bytes(out)

def adpcm_bytes(n):
    table = bytes(R.randrange(256) for _ in range(16))
    return table + bytes(R.randrange(256) for _ in range((n + 1) // 2))

def make_sample():
    n = R.randint(16, 3000)
    b16 = chance(0.4)
    stereo = chance(0.15) and kind in ('mpt', 'other')
    adpcm = not b16 and not stereo and chance(0.1)
    fl = 0
    r = R.random()
    if r < 0.4: fl |= 0x01
    elif r < 0.7: fl |= 0x02
    elif r < 0.75: fl |= 0x03
    if b16: fl |= 0x10
    if stereo: fl |= 0x20
    ls = R.randrange(n); ll = R.randint(0, n - ls)
    mul = (2 if b16 else 1) * (2 if stereo else 1)
    if adpcm:
        data = adpcm_bytes(n)
    else:
        chans = waveform(n, b16, stereo)
        data = b''.join(delta_bytes(c, b16) for c in chans)
    length = n * mul
    if b16 and chance(0.05): length += 1          # odd 16-bit length
    if chance(0.05): data = data[:len(data) * 3 // 4]
    hdr = struct.pack('<III', length, ls * mul, ll * mul)
    hdr += bytes([R.randint(0, 64) if chance(0.9) else R.randint(65, 255),
                  R.randrange(256), fl, R.randrange(256), R.randint(-24, 24) & 0xFF, 0xAD if adpcm else 0])
    hdr += b'smp'.ljust(22, b' ')
    return hdr, data

def env(maxv):
    n = R.randint(0, 12) if chance(0.7) else 0
    pts = []
    t = 0
    for i in range(12):
        if i < n:
            pts += [t, R.randint(0, maxv) if chance(0.95) else R.randint(0, 255)]
            t += R.randint(1, 60)
            if chance(0.03): t = R.randint(0, 20)   # non-monotonic ticks
        else:
            pts += [0, 0]
    sus = R.randrange(max(n, 1)) if chance(0.9) else R.randint(0, 20)
    ls = R.randrange(max(n, 1)); le = R.randint(ls, max(n - 1, ls))
    if chance(0.05): le = R.randint(0, 20)
    flags = (0x01 if chance(0.8) else 0) | (0x02 if chance(0.5) else 0) | (0x04 if chance(0.5) else 0)
    return struct.pack('<24H', *pts), n, flags, sus, ls, le

instruments = []
ins_type = R.randrange(256)
for i in range(num_ins):
    ns = R.choice([0] + [R.randint(1, 4)] * 6)
    smap = bytes(R.randrange(ns + (1 if chance(0.1) else 0)) if ns else 0 for _ in range(96))
    venv, vn, vf, vs, vls, vle = env(64)
    penv, pn, pf, ps, pls, ple = env(63)
    vibtype = R.choice([0, 1, 2, 3] + ([] if no_random else [4]))
    x = smap + venv + penv + bytes([vn, pn, vs, vls, vle, ps, pls, ple, vf, pf,
                                    vibtype, R.randrange(256), R.randint(0, 15), R.randint(0, 63)])
    x += struct.pack('<H', R.choice([0, R.randrange(0x1000), R.randrange(0x10000)]))
    midi = chance(0.1)
    x += bytes([1 if midi else 0, R.randrange(16) if midi else 0]) + struct.pack('<HH', 0, R.randrange(37)) + bytes([0]) + bytes(15)
    assert len(x) == 230
    samples = [make_sample() for _ in range(ns)]
    t = ins_type if kind == 'ft2' or chance(0.8) else R.randrange(256)
    if kind == 'oldmpt':
        size = R.choice([245, 263])
    elif ns == 0:
        size = R.choice([29, 33, 263])
    else:
        size = 263
    instruments.append((size, t, x, samples))

# --- patterns
def effect():
    c = R.choice(list(range(0x10)) + [16, 17, 20, 21, 25, 27, 29, 33, 34, 35] + ([32, 36, 37, 38] if chance(0.05) else []))
    p = R.randrange(256)
    if c == 0x0B: p = R.randrange(len(orders) + 1)
    elif c == 0x0D: p = R.choice([0, R.randint(0, 0x40), R.randrange(256)])
    elif c == 0x0F: p = R.choice([R.randint(1, 0x1F), R.randint(0x20, 0xFF), 0])
    elif c == 0x0E:
        x = R.randrange(16); y = R.randrange(16)
        if x in (4, 7) and y & 3 == 3 and no_random: y &= ~1
        p = (x << 4) | y
    elif c == 33:
        x = R.choice([1, 2, 1, 2, 5, 6, 7, 9, 0xA])
        y = R.randrange(16)
        if x == 5 and y & 3 == 3 and no_random: y &= ~1
        if x == 9 and y == 9: y = 8                 # X99 = S99 (reverb), not ported
        p = (x << 4) | y
    elif c == 35: p = R.randrange(0x90)
    return c, p

VOLS = list(range(0x10, 0x51)) + list(range(0x60, 0x100))
patterns = []
for _ in range(num_pats):
    rows = R.choice([16, 32, 64, R.randint(1, 256 if version != 0x0102 else 256)])
    cells = []
    for r in range(rows):
        row = []
        for ch in range(num_channels):
            if not chance(0.35):
                row.append((0, 0, 0, 0, 0))
                continue
            note = R.choice([R.randint(1, 96)] * 10 + [97, R.randint(98, 255)]) if chance(0.6) else 0
            ins = R.randint(1, num_ins + (1 if chance(0.05) else 0)) if chance(0.6) else 0
            if chance(0.02): ins = 0xFF
            vol = R.choice(VOLS) if chance(0.3) else R.choice([0, 0, R.randrange(0x10)])
            cmd, par = effect() if chance(0.4) else (0, 0)
            row.append((note, ins, vol, cmd, par))
        cells.append(row)
    patterns.append((rows, cells))

P = random.Random(seed * 7919 + 1)   # packing choices (separate so GEN_KEEP does not change the rest)

def pack(cells):
    out = bytearray()
    for row in cells:
        for ch, (note, ins, vol, cmd, par) in enumerate(row):
            if KEEP is not None and ch not in KEEP:
                note = ins = vol = cmd = par = 0
            if P.random() < 0.15 and note < 0x80:
                out += bytes([note, ins, vol, cmd, par])
                continue
            mask = 0x80
            body = b''
            for v, bit in ((note, 1), (ins, 2), (vol, 4), (cmd, 8), (par, 16)):
                if v or P.random() < 0.05:
                    mask |= bit; body += bytes([v])
            out += bytes([mask]) + body
    return bytes(out)

def pattern_bytes(rows, cells):
    data = pack(cells) if any(any(c != (0, 0, 0, 0, 0) for c in row) for row in cells) or chance(0.5) else b''
    if version == 0x0102:
        return struct.pack('<IBBH', 8, 0, rows - 1, len(data)) + data
    return struct.pack('<IBHH', 9, 0, rows, len(data)) + data

# --- header
song = b'generated xm'
if kind == 'clone' and chance(0.5):
    song_name = song.ljust(20, b'\0')
else:
    song_name = song.ljust(20, b' ')
if kind in ('ft2', 'old'):
    tracker = b'FastTracker v2.00   '
elif kind == 'clone':
    tracker = R.choice([b'FastTracker v2.00   ', b'Fasttracker II clone'])
elif kind == 'oldmpt':
    tracker = b'FastTracker v 2.00  '
elif kind == 'mpt':
    v = R.choice(['1.17.02.54', '1.20.00.00', '1.22.07.19', '1.22.07.18', '1.26.00.00', '1.28.03.00', '1.30.00.00', '1.31.01.00'])
    tracker = (b'OpenMPT ' + v.encode()).ljust(20, b' ')
else:
    tracker = R.choice([b'MilkyTracker 1.02.00', b'MilkyTracker        ', b'MadTracker 2.0\0     ', b'Sk@le Tracker\0      ',
                        b'*Converted MOD-File*', b'Something else      '])
flags = (0x01 if chance(0.7) else 0) | (0x1000 if chance(0.1) else 0)
hdr = b'Extended Module: ' + song_name + b'\x1a' + tracker
hdr += struct.pack('<HIHHHHHHHH', version, 276, len(orders), R.randrange(len(orders) + 1), num_channels, num_pats, num_ins,
                   flags, R.choice([R.randint(1, 31), 0]) if chance(0.95) else 0, R.choice([R.randint(32, 255), 0, R.randint(1, 31)]))
hdr += bytes(orders).ljust(256, b'\0')
body = bytearray(hdr)

def instrument_bytes(size, t, x, samples):
    full = struct.pack('<I', size) + b'instrument'.ljust(22, b' ') + bytes([t]) + struct.pack('<HI', len(samples), 40 if samples else R.choice([0, 40])) + x
    hdrpart = full[:size].ljust(size, b'\0')
    out = bytearray(hdrpart)
    for h, d in samples:
        out += h
    if version == 0x0104:
        for h, d in samples:
            out += d
    return bytes(out)

if version == 0x0104:
    for rows, cells in patterns:
        body += pattern_bytes(rows, cells)
    for ins in instruments:
        body += instrument_bytes(*ins)
else:
    for ins in instruments:
        body += instrument_bytes(*ins)
    for rows, cells in patterns:
        body += pattern_bytes(rows, cells)
    for size, t, x, samples in instruments:
        for h, d in samples:
            body += d

if kind == 'mpt':
    if chance(0.3):
        cfg = bytearray(153 * 32)
        def put(i, s):
            cfg[i * 32:i * 32 + len(s)] = s
        put(9, b'F0F000z'); put(10, b'F0F001z')
        for i in range(16):
            put(25 + i, b'F0F001%02X' % (i * 8))
        n = R.choice([len(cfg), len(cfg) - 100])
        body += b'MIDI' + struct.pack('<I', n) + bytes(cfg[:n])
    ext = b'XTPM'
    def field(code, size, vals):
        return code + struct.pack('<H', size) + b''.join(vals)
    ext += field(b'..OF', 4, [struct.pack('<I', R.randint(0, 2000)) for _ in range(num_ins)])
    ext += field(b'..MF', 1, [bytes([R.choice([0, 1, 0xFF])]) for _ in range(num_ins)])
    ext += field(b'..RV', 2, [struct.pack('<H', R.choice([0, 0, 500, 2000])) for _ in range(num_ins)])
    body += ext
    songx = b'STPM'
    def sfield(code, data):
        return code + struct.pack('<H', len(data)) + data
    songx += sfield(b'.BPR', struct.pack('<I', R.choice([4, 3, 6])))
    songx += sfield(b'..MT', struct.pack('<I', R.choice([0, 0, 1, 2])))
    songx += sfield(b'.MMP', struct.pack('<I', R.choice([0, 1, 2, 3, 4, 5])))
    if chance(0.7):
        bits = R.getrandbits(117)
        # kMODSampleSwap (bit 85): mixer-side sample swap reads past the buffer end in libopenmpt when formats differ
        fmts = {s[0][14] & 0x30 for i in instruments for s in i[3]}
        if len(fmts) > 1:
            bits &= ~(1 << 85)
        songx += sfield(b'.FSM', bits.to_bytes(15, 'little'))
    body += songx

open(out, 'wb').write(bytes(body))
print(kind)
