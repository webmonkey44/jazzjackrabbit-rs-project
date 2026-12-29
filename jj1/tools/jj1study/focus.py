"""Re-run chosen spots (base set) and say where each hurt happened.
usage: focus.py KIND [JOBS]   (KIND as in classify, e.g. hurt-jj1)"""
import json, glob, collections, os, sys
from concurrent.futures import ProcessPoolExecutor
import study


def main():
    kind = sys.argv[1]; jobs = int(sys.argv[2]) if len(sys.argv) > 2 else 2
    todo = collections.defaultdict(list)
    for p in sorted(glob.glob(study.OUT + '/jj1w[0-9][0-9]l[0-9].json')):
        name = os.path.basename(p)[:-5]
        for s in json.load(open(p)):
            if any(k[0] == kind for k in study.classify(s)):
                todo[name].append(tuple(s['spot']))
    batches = []
    for name, sp in todo.items():
        w, l = int(name[4:6]), int(name[7])
        for i in range(0, len(sp), 24):
            batches.append((w, l, name, sp[i:i + 24], 'base', False))
    print(sum(len(v) for v in todo.values()), 'spots,', len(batches), 'batches', flush=True)
    out = []
    with ProcessPoolExecutor(jobs) as ex:
        for b, r in zip(batches, ex.map(study.run_batch, batches)):
            for s in r:
                s['level'] = b[2]
            out += r
    json.dump(out, open(study.OUT + '/focus-' + kind + '.json', 'w'))
    print('done')


if __name__ == '__main__':
    main()
