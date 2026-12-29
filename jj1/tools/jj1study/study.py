#!/usr/bin/env python3
"""Geometry and hazard study: the same probes in the original JJ1 code and
in the converted level, per standing spot.

Probe (one spot): phases drop, right, drop, left, drop, jump. Each drop
warps the player above the spot with speeds and hurt timers cleared.
  python3 study.py run WORLD LEVEL [--jobs N] [--step 8]
  python3 study.py report WORLD LEVEL
"""
import json, os, subprocess, sys, tempfile
from concurrent.futures import ProcessPoolExecutor
import truth, level

ROOT = level.ROOT
LOCK = os.environ.get('JJ1STUDY_LOCK') or os.path.expanduser('~/.cache/jazz4sdl/rs-target2/release/lockstep')
DEV = ROOT + '/jj2/test/linux-dev'
OUT = os.path.expanduser('~/.cache/jazz4sdl/jj1study/results')
DX, DY = 12, 10                        # JJ2 xPos/yPos = JJ1 E184/E188 + (DX, DY)
# scaled levels (jj1to2 --scale): JJ2 x = (x + 12) * S, y = (y + 31) * S - 21
# (the engine's jj1ToPX / jj1ToPY); S = 1 is DX, DY above
SCALE = 1.0


def to_jj2(x, y):
    return (x + 12) * SCALE, (y + 31) * SCALE - 21


def from_jj2(x, y):
    return x / SCALE - 12, (y + 21) / SCALE - 31
SETTLE, WALK, JUMPF = 24, 36, 48
# Player-model differences measured by the study (JJ1 minus conversion), not
# conversion errors: JJ1 tests a right wall at column +8 (x+32), the JJ2
# hitbox is centred, so the converted player stops 8 px further right.
MODEL_WALL = {'left': 0, 'right': -8}
SETS = {
    'base': [('drop', SETTLE), ('right', WALK), ('drop', SETTLE), ('left', WALK), ('drop', SETTLE), ('jump', JUMPF)],
    'move': [('drop', SETTLE), ('jumpright', JUMPF), ('drop', SETTLE), ('jumpleft', JUMPF), ('drop', SETTLE), ('down', SETTLE)],
    # shot tiles stay shot for later spots of a batch, in both games alike
    'shoot': [('drop', SETTLE), ('fireright', 40), ('right', WALK), ('drop', SETTLE), ('fireleft', 40), ('left', WALK)],
}
PHASES = SETS['base']
FIRE_SC, DOWN_SC = 0x2E, 0x50
START = 30                              # first warp frame
JUMP_SC = 0x2D
NO_ACTORS = True


def reset(f):
    z = 0x10000
    # E20Ah: the airboard off (w17 starts on one; the JJ2 side has none without
    # events). With actors the JJ2 side takes the board at the start too: keep it.
    offs = (0xE46C, 0xE46E, 0xE1FC, 0xE1EE, 0xE1F4, 0xE204, 0xE202) + ((0xE20A,) if NO_ACTORS else ())
    return [(f, o, z) for o in offs] + [(f, 0xE1C8, 24 | z)]


def schedule(spots, phases=None):
    """Per spot: [(phase, first frame, frames)] and the warp frames."""
    plan = []
    f = START
    for (x, y) in spots:
        ph = []
        for name, n in (phases or PHASES):
            ph.append((name, f, n))
            f += n
        plan.append(((x, y), ph))
    return plan, f


def jj1_batch(world, lvl, spots, game=None):
    plan, end = schedule(spots)
    pokes, keys = [], []
    for (x, y), ph in plan:
        for name, f, n in ph:
            if name == 'drop':
                pokes += truth.warp_pokes(f, x, y) + reset(f)
            elif name in ('right', 'left'):
                k = truth.RIGHT if name == 'right' else truth.LEFT
                keys += [(f, k, 1), (f + n - 1, k, 0)]
            elif name == 'jump':
                keys += [(f, JUMP_SC, 1), (f + 20, JUMP_SC, 0)]
            elif name in ('jumpright', 'jumpleft'):
                k = truth.RIGHT if name == 'jumpright' else truth.LEFT
                keys += [(f, k, 1), (f + n - 1, k, 0), (f + 2, JUMP_SC, 1), (f + 22, JUMP_SC, 0)]
            elif name == 'down':
                keys += [(f, DOWN_SC, 1), (f + n - 1, DOWN_SC, 0)]
            elif name in ('fireright', 'fireleft'):
                k = truth.RIGHT if name == 'fireright' else truth.LEFT
                keys += [(f, k, 1), (f + 2, k, 0)]
                for t in range(f + 6, f + n - 2, 6):
                    keys += [(t, FIRE_SC, 1), (t + 2, FIRE_SC, 0)]
    env = None
    if NO_ACTORS:
        # SpawnFromCell returns at once; actors spawned during the load are
        # cleared at the first warp
        env = {'JAZZ_CODE_PATCH': '5:4682=c20400'}
        pokes += [(START, 0xD52C + 2 * i, 0x10000) for i in range(24)]
    st = truth.run(world, lvl, end + 2, pokes=pokes, keys=keys, tag='w%dl%d' % (world, lvl), extra_env=env, game=game)
    return [(s.x, s.y, s.hp, s.uw(0xE666)) for s in st]


def jj2_batch(name, spots):
    plan, end = schedule(spots)
    lines = []
    for (x, y), ph in plan:
        for nm, f, n in ph:
            if nm == 'drop':
                lines.append('@0 %d %d %d' % ((f,) + tuple(round(v) for v in to_jj2(x, y))))
            elif nm in ('right', 'left'):
                lines.append('%d %d %s' % (f, f + n - 2, nm))
            elif nm == 'jump':
                lines.append('%d %d jump' % (f, f + 19))
            elif nm in ('jumpright', 'jumpleft'):
                d = nm[4:]
                lines.append('%d %d %s' % (f, f + 1, d))
                lines.append('%d %d %s,jump' % (f + 2, f + 21, d))
                lines.append('%d %d %s' % (f + 22, f + n - 2, d))
            elif nm == 'down':
                lines.append('%d %d down' % (f, f + n - 2))
            elif nm in ('fireright', 'fireleft'):
                lines.append('%d %d %s' % (f, f + 1, nm[4:]))
                for t in range(f + 6, f + n - 2, 6):
                    lines.append('%d %d fire' % (t, t + 1))
    fd, p = tempfile.mkstemp(suffix='.txt', dir=truth.WORK)
    os.write(fd, ('\n'.join(lines) + '\n').encode()); os.close(fd)
    env = dict(os.environ, JAZZ2_ANGEL='1')
    env.pop('LOCKSTEP_EVENTS', None)
    if not NO_ACTORS:
        env['LOCKSTEP_EVENTS'] = 'all'
    r = subprocess.run([LOCK, 'rplayer', DEV, 'unknown/' + name, str(end + 2), p],
                       capture_output=True, text=True, env=env, timeout=600)
    os.unlink(p)
    out = [None] * (end + 2)
    for line in r.stdout.splitlines():
        w = line.split()
        if len(w) < 7 or w[3] != 'P':
            continue
        fr = int(w[0])
        if 0 <= fr < len(out):
            jx, jy = from_jj2(float(w[4]), float(w[5]))
            out[fr] = (jx, jy, int(w[6]), 0)
    return out


def measure(tr, ph, hurt_cmp):
    """Outcome of each phase from a per-frame (x, y, hp, exit) list."""
    res = []
    for name, f, n in ph:
        seg = [s for s in tr[f + 1:f + n] if s is not None]
        if len(seg) < n - 3:
            res.append(None)
            continue
        x0, y0 = seg[0][0], seg[0][1]
        hurt = next((i for i, s in enumerate(seg[1:]) if hurt_cmp(seg[i][2], s[2])), None)
        last = seg[-1]
        hp = seg[hurt + 1] if hurt is not None else None   # first frame with less health
        hb = seg[hurt] if hurt is not None else None       # the frame before it
        res.append(dict(p=name, x=round(last[0], 1), y=round(last[1], 1),
                        hx=hb and round(hb[0], 1), hy=hb and round(hb[1], 1),
                        hx1=hp and round(hp[0], 1), hy1=hp and round(hp[1], 1),
                        dx=round(last[0] - x0, 1), miny=round(min(s[1] for s in seg) - y0, 1),
                        still=abs(seg[-1][1] - seg[-4][1]) < 0.5, hurt=hurt,
                        xstill=abs(seg[-1][0] - seg[-6][0]) < 0.5,
                        exit=any(s[3] for s in seg)))
    return res


def run_batch(args):
    global PHASES, NO_ACTORS
    world, lvl, name, spots = args[:4]
    game = args[6] if len(args) > 6 else None
    if len(args) > 4:
        PHASES, NO_ACTORS = SETS[args[4]], not args[5]
    a = jj1_batch(world, lvl, spots, game)
    b = jj2_batch(name, spots)
    plan, _ = schedule(spots)
    out = []
    for (xy, ph) in plan:
        out.append(dict(spot=xy,
                        jj1=measure(a, ph, lambda p, q: q < p),
                        jj2=measure(b, ph, lambda p, q: q < p)))
    return out


def rejj2_batch(args):
    """Conversion side only, for spots whose original results are kept."""
    global PHASES, NO_ACTORS, SCALE, DEV
    name, spots, pset, actors = args[:4]
    if len(args) > 4:
        SCALE, DEV = args[4], args[5]
    PHASES, NO_ACTORS = SETS[pset], not actors
    b = jj2_batch(name, spots)
    plan, _ = schedule(spots)
    return [measure(b, ph, lambda p, q: q < p) for (xy, ph) in plan]


def jj2_name(world, lvl, prefix='jj1'):
    return '%sw%02dl%d' % (prefix, world, lvl)


def main():
    cmd, world, lvl = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    opt = dict(zip(sys.argv[4::2], sys.argv[5::2]))
    game = opt.get('--game', ROOT + '/jazz/hhp94')
    prefix = opt.get('--prefix', 'jj1')
    os.makedirs(OUT, exist_ok=True)
    pset, actors = opt.get('--set', 'base'), opt.get('--actors', '0') == '1'
    suffix = ('' if pset == 'base' else '.' + pset) + ('.actors' if actors else '')
    path = '%s/%s%s.json' % (OUT, jj2_name(world, lvl, prefix), suffix)
    global PHASES, NO_ACTORS
    PHASES, NO_ACTORS = SETS[pset], not actors
    if cmd == 'run':
        m, w, h = level.blocks(game, world, lvl)
        sp = level.spots(m, w, h, int(opt.get('--step', 8)))
        if '--limit' in opt:
            sp = sp[:int(opt['--limit'])]
        per = int(opt.get('--batch', 24))
        batches = [(world, lvl, jj2_name(world, lvl, prefix), sp[i:i + per], pset, actors, game) for i in range(0, len(sp), per)]
        res = []
        with ProcessPoolExecutor(int(opt.get('--jobs', 6))) as ex:
            for r in ex.map(run_batch, batches):
                res += r
        json.dump(res, open(path, 'w'))
        print(path, len(res), 'spots')
    if cmd == 'rejj2':
        res = json.load(open(path))
        per = int(opt.get('--batch', 24))
        sp = [tuple(r['spot']) for r in res]
        batches = [(jj2_name(world, lvl, prefix), sp[i:i + per], pset, actors) for i in range(0, len(sp), per)]
        out = []
        with ProcessPoolExecutor(int(opt.get('--jobs', 6))) as ex:
            for r in ex.map(rejj2_batch, batches):
                out += r
        for r, b in zip(res, out):
            r['jj2'] = b
        json.dump(res, open(path, 'w'))
    if cmd == 'rescale':
        # the kept original results against a scaled conversion, written
        # to <jj2prefix>wWWlL...json (the original file stays)
        n, d = opt.get('--scale', '3/2').split('/')
        sc = float(n) / float(d)
        dev = opt.get('--dev', os.path.expanduser('~/.cache/jazz4sdl/scaled-dev'))
        jp = opt.get('--jj2prefix', 'jj1s')
        res = json.load(open(path))
        per = int(opt.get('--batch', 24))
        sp = [tuple(r['spot']) for r in res]
        batches = [(jj2_name(world, lvl, jp), sp[i:i + per], pset, actors, sc, dev) for i in range(0, len(sp), per)]
        out = []
        with ProcessPoolExecutor(int(opt.get('--jobs', 6))) as ex:
            for r in ex.map(rejj2_batch, batches):
                out += r
        for r, b in zip(res, out):
            r['jj2'] = b
        path = opt.get('--out') or '%s/%s%s.json' % (OUT, jj2_name(world, lvl, jp), suffix)
        json.dump(res, open(path, 'w'))
    if cmd in ('run', 'report', 'rejj2', 'rescale'):
        ex = report(jj2_name(world, lvl, prefix), path, game, world, lvl)
        if '--examples' in opt:
            for k, v in sorted(ex.items()):
                print('   ', k, v)



def cell_tiles(game, world, lvl):
    """JJ1 level cells: (x, y) -> (tile, event) from jj1to2 cells."""
    import re
    f = '%s/LEVEL%d.%03d' % (game, lvl, world)
    out = subprocess.run([level.J, 'cells', f, '0', '0', '256', '64'], capture_output=True, text=True).stdout
    g = {}
    for line in out.splitlines():
        m = re.match(r'\s*(\d+):(.*)', line)
        if not m:
            continue
        for x, (t, e) in enumerate(re.findall(r'([0-9a-f]{2})/([0-9a-f]{2})', m.group(2))):
            g[(x, int(m.group(1)))] = (int(t, 16), e)
    return g


def classify(s, tol=4):
    """Mismatch kinds for one spot."""
    out = []
    for i, (a, b) in enumerate(zip(s['jj1'], s['jj2'])):
        if a is None or b is None:
            if (a is None) != (b is None):
                out.append(('missing', i))
            continue
        p = a['p']
        if (a['hurt'] is None) != (b['hurt'] is None):
            out.append(('hurt-jj1' if a['hurt'] is not None else 'hurt-jj2', i))
        if p == 'drop':
            if a['still'] and b['still'] and abs(a['y'] - b['y']) > tol:
                out.append(('floor', i, a['y'] - b['y']))
            elif a['still'] != b['still']:
                out.append(('fall-jj1' if not a['still'] else 'fall-jj2', i))
        elif p in ('left', 'right'):
            if 'xstill' in a and 'xstill' in b:
                # stopped: x unchanged over the last frames (on a wall, or stuck)
                ba, bb = a['xstill'] and a['still'], b['xstill'] and b['still']
            else:
                ba, bb = abs(a['dx']) < 16, abs(b['dx']) < 16
            if ba != bb:
                out.append(('wall-jj1' if ba else 'wall-jj2', i, a['dx'], b['dx']))
            elif ba and bb and abs(a['x'] - b['x'] - MODEL_WALL[p]) > tol:
                out.append(('wallpos', i, a['x'] - b['x']))
        elif p in ('jumpright', 'jumpleft'):
            if a['still'] and b['still'] and abs(a['y'] - b['y']) > 16:
                out.append(('jumpland', i, a['y'] - b['y']))
            elif a['still'] != b['still']:
                out.append(('jumpland-fall', i))
        elif p == 'down':
            fa = a['y'] - (s['jj1'][i - 1] or a)['y']      # drop through: y gained
            fb = b['y'] - (s['jj2'][i - 1] or b)['y']
            if (fa > 16) != (fb > 16):
                out.append(('down-jj1' if fa > 16 else 'down-jj2', i, fa, fb))
        elif p in ('fireright', 'fireleft'):
            pass
        elif p == 'jump':
            ca, cb = a['miny'] > -30, b['miny'] > -30
            if ca != cb:
                out.append(('ceiling-jj1' if ca else 'ceiling-jj2', i, a['miny'], b['miny']))
    return out


def report(name, path, game, world, lvl):
    import collections
    res = json.load(open(path))
    tiles = cell_tiles(game, world, lvl)
    kinds = collections.Counter()
    by_tile = collections.defaultdict(collections.Counter)
    examples = collections.defaultdict(list)
    blk = level.blocks(game, world, lvl)[0]

    def floor_at(col, y):
        by = (int(y) + 0x20) >> 2
        for d in range(0, 12):
            if (col, by + d) in blk:
                return by + d
        return None

    for s in res:
        x, y = s['spot']
        ks = []
        for k in classify(s):
            if k[0] == 'floor':
                a = s['jj1'][k[1]]
                c3 = (int(a['x']) >> 2) + 3
                f3, f6 = floor_at(c3, a['y']), floor_at(c3 + 3, a['y'])
                if f3 != f6:
                    k = ('floor-slope',) + tuple(k[1:])     # JJ1 sinks until both feet touch
            ks.append(k)
        for k in ks:
            ph = s['jj1'][k[1]] or s['jj2'][k[1]]
            # the tile under the feet (drop) or beside the body (walls)
            px, py = ph['x'], ph['y']
            if k[0] in ('wall-jj1', 'wall-jj2', 'wallpos'):
                cx = int(px + (30 if ph['p'] == 'right' else 8)) >> 5
                cy = int(py + 16) >> 5
            elif k[0].startswith('ceiling'):
                cx, cy = int(px + 20) >> 5, int(py - 8) >> 5
            else:
                cx, cy = int(px + 20) >> 5, int(py + 0x22) >> 5
            t = tiles.get((cx, cy), (-1, '--'))
            kinds[k[0]] += 1
            key = '%s jj1tile %02x/%s' % (k[0], t[0], t[1])
            by_tile[k[0]]['%02x/%s' % (t[0], t[1])] += 1
            if len(examples[key]) < 3:
                examples[key].append((x, y, cx, cy) + tuple(k[2:]))
    n = len(res)
    bad = sum(1 for s in res if [k for k in classify(s)])
    print('%s: %d spots, %d agree (%.1f%%), %d differ' % (name, n, n - bad, 100.0 * (n - bad) / max(n, 1), bad))
    for k, c in kinds.most_common():
        print('  %-12s %5d  tiles: %s' % (k, c, ', '.join('%s x%d' % kv for kv in by_tile[k].most_common(8))))
    return examples


if __name__ == '__main__':
    main()
