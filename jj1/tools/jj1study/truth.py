#!/usr/bin/env python3
"""Ground truth from the original JJ1 code (port binary, JAZZ_PORT=none).

run(world, level, frames, pokes, keys) starts LAMEPLAY world level headless,
applies DGROUP pokes and key events at logic frames, and returns one State
per logic frame: player block, camera, actor table (48 slots of 2Ah bytes).

pokes: [(frame, off, val)]   val > 0xFF writes a word
keys:  [(frame, scancode, down)]
"""
import os, struct, subprocess, tempfile

ROOT = os.path.expanduser('~/reverse/jazz14Sdl')
BIN = os.environ.get('JJ1_BIN', ROOT + '/target/release/jazz')
GAME = os.environ.get('JJ1_GAME', ROOT + '/jazz/hhp94')
WORK = os.path.expanduser('~/.cache/jazz4sdl/jj1study')
SPANS = [(0xC530, 0xC560), (0xD52C, 0xDD3C), (0xE170, 0xE260), (0xE420, 0xE470), (0xE660, 0xE670)]
SPANSTR = ','.join('%x-%x' % s for s in SPANS)
REC = sum(b - a for a, b in SPANS)
RIGHT, LEFT, UP, DOWN = 0x4D, 0x4B, 0x48, 0x50
JUMP, FIRE, RUN = 0x2C, 0x2D, 0x2A   # z? x?  checked by keys.py probe


class State:
    def __init__(self, raw):
        self.raw = raw

    def _off(self, o):
        p = 0
        for a, b in SPANS:
            if a <= o < b:
                return p + o - a
            p += b - a
        raise KeyError(hex(o))

    def b(self, o):
        return self.raw[self._off(o)]

    def w(self, o):
        return struct.unpack_from('<h', self.raw, self._off(o))[0]

    def uw(self, o):
        return struct.unpack_from('<H', self.raw, self._off(o))[0]

    @property
    def x(self): return self.w(0xE184)
    @property
    def y(self): return self.w(0xE188)
    @property
    def hp(self): return self.w(0xE1C8)

    def actors(self):
        out = []
        for i in range(48):
            if self.b(0xD52C + i) == 0:
                continue
            a = 0xD55C + i * 0x2A
            out.append(dict(slot=i, cls=self.b(a + 0x0A), hp=self.b(a + 9),
                            x=self.w(a + 0x26), y=self.w(a + 0x28),
                            cx=self.b(a + 0x20), cy=self.b(a + 0x21),
                            raw=bytes(self.raw[self._off(a):self._off(a) + 0x2A])))
        return out


def warp_pokes(frame, x, y):
    """Place the player at pixel x, y (JJ1 coordinates) at a logic frame."""
    return [(frame, 0xE184, x | 0x10000), (frame, 0xE186, (x >> 2) | 0x10000),
            (frame, 0xE188, y | 0x10000)]


def run(world, level, frames, pokes=(), keys=(), tag='t', difficulty_enters=2, extra_env=None, game=None):
    os.makedirs(WORK, exist_ok=True)
    d = tempfile.mkdtemp(prefix=tag + '.', dir=WORK)
    try:
        os.makedirs(d + '/save')
        inf = os.path.join(ROOT, 'save', 'SOUNDCRD.INF')
        if os.path.exists(inf):
            subprocess.run(['cp', inf, d + '/save/'])
        lines = ['# jazz input log v1 start_unix=811000000']
        for i in range(difficulty_enters):
            t = 2 + 2 * i
            lines += ['%d 1c' % (t * 10**9), '%d 9c' % (t * 10**9 + 8 * 10**7)]
        for f, sc, down in sorted(keys):
            lines.append('f %d 0 %02x' % (f, sc if down else sc | 0x80))
        # end time: menu (6 s) + frames at 60/s + slack
        lines.append('end %d' % int((7 + frames / 60 * 1.6) * 1e9))
        open(d + '/in.log', 'w').write('\n'.join(lines) + '\n')
        pk = ','.join('%d:%x=%s' % (f, o, ('%04x' % (v & 0xFFFF)) if v > 0xFF else '%02x' % v)
                      for f, o, v in pokes)
        env = dict(os.environ, JAZZ_PORT='none', JAZZ_DUMP_SPANS=SPANSTR, JAZZ_POKES=pk)
        if extra_env:
            env.update(extra_env)
        arg = ('/' if world % 2 == 1 else '') + 'LAMEPLAY %d %d' % (world, level)
        subprocess.run([BIN, '--game', game or GAME, '--save', d + '/save', '--card', 'sb16', '--mute',
                        '--args', arg, '--replay', d + '/in.log', '--logic-dump', d + '/dump'],
                       env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=600)
        raw = open(d + '/dump', 'rb').read()
        return [State(raw[i:i + REC]) for i in range(0, min(len(raw), frames * REC), REC)]
    finally:
        subprocess.run(['rm', '-rf', '--', d])
