"""Spots where the original hurts and the conversion does not (base set):
what the original's hurt test points (x+10/+20, y/+27) touch."""
import json, glob, collections, os, sys
import study
game = study.ROOT + '/jazz/hhp94'
cnt = collections.Counter(); ex = collections.defaultdict(list); lv = collections.Counter()
for p in sorted(glob.glob(study.OUT + '/jj1w[0-9][0-9]l[0-9].json')):
    name = os.path.basename(p)[:-5]; w, l = int(name[4:6]), int(name[7])
    res = json.load(open(p)); tiles = None
    for s in res:
        for k in study.classify(s):
            if k[0] != 'hurt-jj1':
                continue
            if tiles is None:
                tiles = study.cell_tiles(game, w, l)
            a = s['jj1'][k[1]]
            pts = {((int(a['x']) + dx) >> 5, (int(a['y']) + dy) >> 5) for dx in (10, 20) for dy in (0, 27)}
            evs = sorted({tiles.get(c, (0, '??'))[1] for c in pts})
            key = '7e' if '7e' in evs else 'no7e:' + ','.join(evs)
            cnt[(key, a['p'])] += 1; lv[(name, key == '7e')] += 1
            if len(ex[key]) < 4:
                ex[key].append((name, s['spot'], a['p'], a['x'], a['y']))
for k, c in cnt.most_common(30):
    print('%5d %-24s %s' % (c, k[0], k[1]))
print()
for k, v in ex.items():
    print(k, v)
