#!/usr/bin/env python3
"""compare-traces.py ENGINE ORIGINAL [--baseline] [--top N]

Python version of the physics probe's Tools/CompareTraces.ps1 (same score):
per scenario, the sorted speeds each run visits (px/s) compared at 64
quantiles; the median difference is the scenario's speed error. Also prints
travel and rise per scenario. Traces may be .csv or .csv.gz.

The engine's speeds are px per 60 Hz frame; the original's are px per tick at
70.021 Hz (both 60 with --baseline, for two engine runs).
"""
import gzip, math, sys


def read(path):
    op = gzip.open if path.endswith(".gz") else open
    out = {}
    with op(path, "rt") as f:
        next(f, None)
        for line in f:
            p = line.strip().split(",")
            if len(p) < 6 or p[0] == "scenario":
                continue
            try:
                out.setdefault(p[0], []).append((float(p[1]), float(p[2]), float(p[3]), float(p[4]), float(p[5])))
            except ValueError:
                continue
    return out


def main():
    a = sys.argv[1:]
    base = "--baseline" in a
    top = 12
    if "--top" in a:
        top = int(a[a.index("--top") + 1])
    files = [x for x in a if not x.startswith("--") and not x.isdigit()]
    eng, org = read(files[0]), read(files[1])
    er, orr = 60.0, (60.0 if base else 70.021)
    rows = []
    for name in sorted(set(eng) & set(org)):
        e, o = eng[name], org[name]
        es = sorted(math.hypot(r[3], r[4]) * er for r in e)
        os_ = sorted(math.hypot(r[3], r[4]) * orr for r in o)
        d = []
        for i in range(64):
            q = i / 63
            d.append(abs(es[round(q * (len(es) - 1))] - os_[round(q * (len(os_) - 1))]))
        err = sorted(d)[32]
        et = max(r[1] for r in e) - min(r[1] for r in e)
        ot = max(r[1] for r in o) - min(r[1] for r in o)
        eri = e[0][2] - min(r[2] for r in e)
        ori = o[0][2] - min(r[2] for r in o)
        rows.append((name, err, et, ot, eri, ori))
    errs = sorted(r[1] for r in rows)
    n = len(rows)
    print(f"Compared {n} scenarios present in both traces.")
    if n:
        print(f"Median speed-distribution error: {errs[n // 2]:.1f} px/s")
        print(f"Scenarios within 25 px/s: {sum(1 for r in rows if r[1] <= 25)} / {n}")
    only_e = sorted(set(eng) - set(org))
    only_o = sorted(set(org) - set(eng))
    if only_e:
        print("only in engine:", " ".join(only_e))
    if only_o:
        print("only in original:", " ".join(only_o))
    print(f"\nWorst {top} by speed error:")
    print(f"{'scenario':24} {'err':>7} {'travel e':>9} {'travel o':>9} {'rise e':>8} {'rise o':>8}")
    for r in sorted(rows, key=lambda r: -r[1])[:top]:
        print(f"{r[0]:24} {r[1]:7.1f} {r[2]:9.1f} {r[3]:9.1f} {r[4]:8.1f} {r[5]:8.1f}")
    if "--all" in a:
        for r in rows:
            print("ROW", *[f"{v:.1f}" if isinstance(v, float) else v for v in r])


if __name__ == "__main__":
    main()
