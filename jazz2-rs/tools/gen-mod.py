#!/usr/bin/env python3
"""Writes synthetic MOD-family modules for differential testing of crates/modplay against libopenmpt.

    tools/gen-mod.py OUT.mod SEED [kind]

kind: 'mk' (ProTracker M.K., Amiga note range), 'wide' (M.K. with notes outside the Amiga range),
'xchn' (xCHN / xxCH multichannel), 'flt' (Startrekker FLT4/FLT8), 'nt' (NoiseTracker magics),
'm15' (15-sample SoundTracker), 'ice' (SoundTracker 2.6 / Ice Tracker), 'pt36' (ProTracker 3.6 IFF),
'vblank' (long M.K. song with slow Fxx tempos: VBlank detection), 'any' (default: chosen from the seed).
GEN_KEEP=0,3 keeps only the listed channels' pattern data.
"""
import os, random, struct, sys

out, seed = sys.argv[1], int(sys.argv[2])
kind = sys.argv[3] if len(sys.argv) > 3 else 'any'
R = random.Random(seed)
if kind == 'any':
    kind = R.choice(['mk', 'mk', 'mk', 'wide', 'xchn', 'xchn', 'flt', 'nt', 'm15', 'ice', 'pt36', 'vblank'])
KEEP = [int(x) for x in os.environ['GEN_KEEP'].split(',')] if os.environ.get('GEN_KEEP') else None

def chance(p):
    return R.random() < p

PERIODS = [1712, 1616, 1524, 1440, 1356, 1280, 1208, 1140, 1076, 1016, 960, 907,
           856, 808, 762, 720, 678, 640, 604, 570, 538, 508, 480, 453,
           428, 404, 381, 360, 339, 320, 302, 285, 269, 254, 240, 226,
           214, 202, 190, 180, 170, 160, 151, 143, 135, 127, 120, 113,
           107, 101, 95, 90, 85, 80, 75, 71, 67, 63, 60, 56]
AMIGA = PERIODS[12:48]

if kind == 'xchn':
    nch = R.choice([2, 3, 5, 6, 7, 8, 9, 10, 12, 16])
    magic = (b'%dCHN' % nch) if nch < 10 else (b'%dCH' % nch)
elif kind == 'flt':
    nch = R.choice([4, 8])
    magic = b'FLT%d' % nch
elif kind == 'nt':
    nch = 4
    magic = R.choice([b'N.T.', b'M&K!', b'FEST'])
elif kind in ('mk', 'wide', 'vblank'):
    nch = 4
    magic = R.choice([b'M.K.'] * 6 + [b'M!K!', b'PATT'])
else:
    nch = 4
    magic = b''
num_samples = 15 if kind == 'm15' else 31
num_pats = R.randint(1, 5)
if kind == 'vblank':
    num_pats = R.randint(2, 4)

# --- samples
samples = []
for i in range(num_samples):
    if chance(0.35):
        samples.append((0, 0, R.choice([0, 0, 64]), 0, 1, b''))
        continue
    words = R.randint(2, 1500 if kind != 'm15' else 2400)
    n = words * 2
    amp = R.randint(20, 120)
    shape = R.choice(['saw', 'square', 'noise', 'tri'])
    per = R.randint(4, 120)
    data = bytearray()
    for j in range(n):
        ph = (j % per) / per
        if shape == 'saw': v = (2 * ph - 1) * amp
        elif shape == 'square': v = amp if ph < 0.5 else -amp
        elif shape == 'tri': v = (4 * abs(ph - 0.5) - 1) * amp
        else: v = R.randint(-amp, amp)
        data.append(int(v) & 0xFF)
    ft = 0 if kind == 'm15' or chance(0.5) else R.randrange(16)
    vol = R.randint(0, 64) if chance(0.95) else R.randint(65, 80)
    if kind == 'm15':
        vol = R.randint(1, 64)
    r = R.random()
    if r < 0.4:
        ls, ll = 0, 1
    elif r < 0.5:
        ls, ll = 0, 0 if kind != 'm15' else 1
    else:
        ls = R.randrange(words); ll = R.randint(1, words - ls + (2 if chance(0.1) else 0))
        if kind == 'm15': ls *= 2
    if chance(0.05):
        data = data[:len(data) // 2]
    samples.append((words, ft, vol, ls, ll, bytes(data)))

# --- patterns
def effect():
    c = R.randrange(16)
    if kind == 'vblank' and c in (0x0B, 0x0D):
        c = 0x0A
    p = R.randrange(256)
    if c == 0x0B: p = R.randrange(len(orders) + 1)
    elif c == 0x0D: p = R.choice([0, R.randint(0, 0x63), R.randrange(256)])
    elif c == 0x0F:
        if kind == 'vblank':
            p = R.choice([R.randint(0x20, 0x63), R.randint(1, 0x1F)])
        else:
            p = R.choice([R.randint(1, 0x1F), R.randint(0x20, 0xFF), 0])
    elif c == 0x0E:
        x = R.randrange(16); y = R.randrange(16)
        if x == 0x0E and kind == 'vblank': y = 0
        p = (x << 4) | y
    elif c == 0x08 and chance(0.5):
        p = R.choice([R.randrange(0x80), 0xA4, R.randrange(256)])
    return c, p

orders = [R.randrange(num_pats) for _ in range(R.randint(1, 12 if kind != 'vblank' else 40))]
if kind == 'vblank':
    for p in range(num_pats):
        if p not in orders: orders.append(p)
patterns = []
for p in range(num_pats):
    rows = []
    for r in range(64):
        row = []
        for ch in range(nch):
            if kind == 'vblank' and r == 0 and ch == 0:
                row.append((0, 0, 0x0F, R.randint(0x20, 0x40)))
                continue
            if kind == 'vblank' and r == 1 and ch == 0:
                row.append((0, 0, 0x0F, R.randint(0x08, 0x1F)))
                continue
            if not chance(0.4):
                row.append((0, 0, 0, 0))
                continue
            period = 0
            if chance(0.6):
                if kind == 'wide' and chance(0.3):
                    period = R.choice(PERIODS[:12] + PERIODS[48:]) + R.choice([0, 0, 1, -1])
                else:
                    period = R.choice(AMIGA)
            ins = R.randint(1, num_samples) if chance(0.6) else 0
            cmd, par = effect() if chance(0.4) else (0, 0)
            if kind == 'm15' and cmd > 2 and cmd not in (0x0B, 0x0C, 0x0D, 0x0E, 0x0F):
                cmd, par = 0, 0
            row.append((period, ins, cmd, par))
        rows.append(row)
    patterns.append(rows)

def pattern_bytes(rows, chans):
    out = bytearray()
    for r in rows:
        for ch in chans:
            period, ins, cmd, par = r[ch]
            if KEEP is not None and ch not in KEEP:
                period = ins = cmd = par = 0
            out += bytes([(ins & 0x10) | ((period >> 8) & 0x0F), period & 0xFF, ((ins & 0x0F) << 4) | cmd, par])
    return bytes(out)

def sample_header(s, name=b'smp'):
    words, ft, vol, ls, ll, data = s
    return name.ljust(22, b'\0') + struct.pack('>HBBHH', words, ft, vol, ls, ll)

restart = R.choice([0, 0, 0, R.randrange(len(orders) + 2), 0x7F, 0x78])
if kind == 'm15':
    restart = R.choice([0, 0x78, R.randint(100, 220)])
order_bytes = bytes(orders).ljust(128, b'\0')
song = b'generated mod'.ljust(20, b'\0')

if kind == 'ice':
    # every pattern = 4 tracks; tracks are shared
    tracks = []
    track_ids = []
    for rows in patterns:
        ids = []
        for ch in range(4):
            tracks.append(pattern_bytes([[r[ch]] for r in rows], [0]))
            ids.append(len(tracks) - 1)
        track_ids.append(ids)
    num_orders = len(patterns)
    body = bytearray(song)
    for s in samples:
        body += sample_header(s)
    body += bytes([num_orders, len(tracks)])
    tl = bytearray(512)
    for p, ids in enumerate(track_ids):
        tl[p * 4:p * 4 + 4] = bytes(ids)
    body += tl
    body += R.choice([b'MTN\0', b'IT10'])
    for t in tracks:
        body += t
    for s in samples:
        if s[0]:
            body += s[5]
    open(out, 'wb').write(bytes(body))
    print(kind)
    sys.exit(0)

body = bytearray(song)
for s in samples:
    body += sample_header(s, b'st-01:smp' if kind == 'm15' and chance(0.5) else b'smp')
body += bytes([len(orders), restart]) + order_bytes
if kind != 'm15':
    body += magic if kind != 'pt36' else b'M.K.'
if kind == 'flt' and nch == 8:
    # FLT8: each logical pattern = two 4-channel patterns; the order list holds even numbers
    body[950 + 2:950 + 130] = bytes(o * 2 for o in orders).ljust(128, b'\0')
    for rows in patterns:
        body += pattern_bytes(rows, range(4)) + pattern_bytes(rows, range(4, 8))
else:
    for rows in patterns:
        body += pattern_bytes(rows, range(nch))
for s in samples:
    if s[0]:
        if kind not in ('m15',) and chance(0.05):
            body += b'ADPCM' + bytes(R.randrange(256) for _ in range(16 + s[0]))
        else:
            body += s[5]

if kind == 'pt36':
    mod = bytes(body)
    info = bytearray(64)
    info[0:8] = b'pt36 gen'
    struct.pack_into('>HHHHHH', info, 32, 31, len(orders), num_pats, R.choice([0, 64, 32]), R.choice([0, 125, 90]), R.choice([0, 0x100]))
    def chunk(sig, data):
        return sig + struct.pack('>I', len(data) + 8) + data
    inner = chunk(b'VERS', b'\0\0\0\0PT3.61') + chunk(b'INFO', bytes(info)) + chunk(b'PTDT', mod)
    body = b'FORM' + struct.pack('>I', len(inner) + 4) + b'MODL' + inner
    # the first chunk's size includes the MODL magic
    body = bytearray(body)
    struct.pack_into('>I', body, 4, len(inner) + 4)
    first_size = struct.unpack_from('>I', body, 16)[0] + 4
    struct.pack_into('>I', body, 16, first_size)
open(out, 'wb').write(bytes(body))
print(kind)
