"""The study's probes on winjazz64-sim (WinJazz64's JJ1 simulation)."""
import os, subprocess, tempfile, json, sys
import study, truth
SIM = os.path.expanduser('~/.cache/jazz4sdl/winjazz64-sim/winjazz64-sim')


def sim_batch(game, world, lvl, spots, phases, actors=False, difficulty=1):
    plan, end = study.schedule(spots, phases)
    lines = ['n %d' % (end + 2)] + ([] if actors else ['a 0'])
    for (x, y), ph in plan:
        for nm, f, n in ph:
            if nm == 'drop':
                lines.append('w %d %d %d' % (f, x, y))
            elif nm in ('right', 'left'):
                lines.append('k %d %d %s' % (f, f + n - 2, nm))
            elif nm == 'jump':
                lines.append('k %d %d jump' % (f, f + 19))
            elif nm in ('jumpright', 'jumpleft'):
                d = nm[4:]
                lines.append('k %d %d %s' % (f, f + n - 2, d))
                lines.append('k %d %d jump' % (f + 2, f + 21))
            elif nm == 'down':
                lines.append('k %d %d down' % (f, f + n - 2))
            elif nm in ('fireright', 'fireleft'):
                lines.append('k %d %d %s' % (f, f + 1, nm[4:]))
                for t in range(f + 6, f + n - 2, 6):
                    lines.append('k %d %d fire' % (t, t + 1))
    d = tempfile.mkdtemp(dir=truth.WORK)
    try:
        open(d + '/s.txt', 'w').write('\n'.join(lines) + '\n')
        subprocess.run([SIM, game, 'LEVEL%d.%03d' % (lvl, world), str(difficulty), d + '/s.txt', d + '/t.csv'],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=600)
        rows = open(d + '/t.csv').read().splitlines()[1:]
    finally:
        subprocess.run(['rm', '-rf', '--', d])
    out = [None] * (end + 2)
    for p, r in enumerate(rows):
        c = r.split(',')
        if p + 1 < len(out):
            out[p + 1] = (int(c[1]), int(c[2]), int(c[8]), int(c[33]) > 0)
    return [study.measure(out, ph, lambda a, b: b < a) for (xy, ph) in plan]


if __name__ == '__main__':
    name, pset = sys.argv[1], (sys.argv[2] if len(sys.argv) > 2 else 'base')
    w, l = int(name[4:6]), int(name[7])
    path = study.OUT + '/' + name + ('' if pset == 'base' else '.' + pset) + '.json'
    res = json.load(open(path))
    sp = [tuple(r['spot']) for r in res]
    sims = []
    for i in range(0, len(sp), 24):
        sims += sim_batch(study.ROOT + '/jazz/hhp94', w, l, sp[i:i + 24], study.SETS[pset])
    same = 0; diffs = {}
    for r, s in zip(res, sims):
        bad = []
        for i, (a, b) in enumerate(zip(r['jj1'], s)):
            if a is None or b is None:
                continue
            if (a['hurt'] is None) != (b['hurt'] is None) or abs(a['x'] - b['x']) > 2 or abs(a['y'] - b['y']) > 2:
                bad.append((i, a['p'], (a['x'], a['y'], a['hurt']), (b['x'], b['y'], b['hurt'])))
        if bad:
            diffs[tuple(r['spot'])] = bad
        else:
            same += 1
    print('%s %s: sim = original on %d of %d spots (%.1f%%)' % (name, pset, same, len(res), 100.0 * same / len(res)))
    for k, v in list(diffs.items())[:8]:
        print('  ', k, v[:2])
