#!/usr/bin/env python3
"""Checks a tools/netmatrix.sh run: per scenario, from the clients' netlogs (JSON lines),

- presence: every client saw every other client;
- positions: where A saw B against where B said it was at that time (B's own track, interpolated);
  the median and worst error, and the mean offset (a constant offset is a coordinate bug);
- hits: each hit a client took (its health went down) is counted, and the roasts (kills) every
  client was told about are compared between the clients;
- the end: clients that left before the end, and whether the server was still running.

    netmatrix-check.py OUT_DIR [SCENARIO...]

Exit status 1 if a check failed. Limits: POS_MEDIAN_PX, POS_WORST_PX below.
"""
import json
import os
import sys
from bisect import bisect_left

POS_MEDIAN_PX = 96
POS_WORST_PX = 640
# what a client sees of another trails it by up to this much time (one or two hops, update rates): the limits
# grow by the other player's speed times this
LAG_ALLOW_S = 0.3
# a jump in a player's own track larger than this in one state line (a respawn, a server move) makes the
# sightings around it meaningless
JUMP_PX = 900
# a state line older than this is not a sighting (the other player may have gone)
LAG_MS = 1500


def load(path):
    out = []
    with open(path, errors="replace") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                out.append(json.loads(line))
            except ValueError:
                pass
    return out


def own_pos(track, t):
    """B's own position at time t, from its state lines (linear between the two nearest)."""
    times = [x[0] for x in track]
    i = bisect_left(times, t)
    if i == 0:
        return track[0][1] if abs(track[0][0] - t) <= LAG_MS else None
    if i >= len(track):
        return track[-1][1] if abs(track[-1][0] - t) <= LAG_MS else None
    (t0, p0), (t1, p1) = track[i - 1], track[i]
    if t1 - t0 > 2 * LAG_MS:
        return None
    k = (t - t0) / (t1 - t0) if t1 != t0 else 0.0
    return (p0[0] + (p1[0] - p0[0]) * k, p0[1] + (p1[1] - p0[1]) * k)


def jumps(track):
    """Times around which B's own track jumped (respawns, server moves)."""
    out = []
    for (t0, p0), (t1, p1) in zip(track, track[1:]):
        if ((p1[0] - p0[0]) ** 2 + (p1[1] - p0[1]) ** 2) ** 0.5 > JUMP_PX:
            out.append((t0, t1))
    return out


def speed(track):
    """B's median speed (px/s) from its own track."""
    v = []
    for (t0, p0), (t1, p1) in zip(track, track[1:]):
        if t1 > t0:
            v.append(((p1[0] - p0[0]) ** 2 + (p1[1] - p0[1]) ** 2) ** 0.5 * 1000.0 / (t1 - t0))
    v.sort()
    return v[len(v) // 2] if v else 0.0


def check(d):
    logs = {}
    for f in sorted(os.listdir(d)):
        if f.endswith(".netlog"):
            recs = load(os.path.join(d, f))
            if recs:
                logs[recs[0]["src"]] = recs
    problems = []
    lines = []
    if not logs:
        # only clients without netlogs (a real JJ2 client alone): the host's joins and leaves
        notes = os.path.join(d, "notes.txt")
        if not os.path.exists(notes):
            return ["no netlogs"], lines
        for l in open(notes, errors="replace").read().splitlines():
            (problems.append(l[2:]) if l.startswith("! ") else lines.append(l)) if l else None
        if os.path.exists(os.path.join(d, "server.status")) and open(os.path.join(d, "server.status")).read().strip() != "alive":
            problems.append("the server was gone before the end")
        return problems, lines
    names = sorted(logs)
    protos = {n: logs[n][0].get("proto", "?") for n in names}
    lines.append("clients: " + ", ".join(f"{n} ({protos[n]})" for n in names))
    tracks = {n: [(r["t"], tuple(r["me"])) for r in logs[n] if r["kind"] == "state"] for n in names}
    # presence
    for a in names:
        seen = set()
        for r in logs[a]:
            if r["kind"] == "state":
                seen.update(s[0] for s in r.get("seen", []))
        missing = [b for b in names if b != a and b not in seen]
        if missing:
            problems.append(f"{a} never saw {', '.join(missing)}")
    # positions
    for a in names:
        for b in names:
            if a == b or not tracks[b]:
                continue
            errs, dxs, dys = [], [], []
            bad_times = jumps(tracks[b])
            for r in logs[a]:
                if r["kind"] != "state":
                    continue
                for s in r.get("seen", []):
                    if s[0] != b:
                        continue
                    if any(t0 - LAG_MS <= r["t"] <= t1 + LAG_MS for t0, t1 in bad_times):
                        continue
                    p = own_pos(tracks[b], r["t"])
                    if p is None:
                        continue
                    dx, dy = s[1] - p[0], s[2] - p[1]
                    errs.append((dx * dx + dy * dy) ** 0.5)
                    dxs.append(dx)
                    dys.append(dy)
            if not errs:
                continue
            errs.sort()
            med, worst = errs[len(errs) // 2], errs[-1]
            mdx, mdy = sum(dxs) / len(dxs), sum(dys) / len(dys)
            v = speed(tracks[b])
            lim_med, lim_worst = POS_MEDIAN_PX + v * LAG_ALLOW_S, POS_WORST_PX + v * LAG_ALLOW_S
            lines.append(f"{a} sees {b}: {len(errs)} samples, median {med:.0f} px, worst {worst:.0f} px, mean offset {mdx:+.0f},{mdy:+.0f} ({b} moves {v:.0f} px/s)")
            if med > lim_med:
                problems.append(f"{a} sees {b} {med:.0f} px off (median; allowed {lim_med:.0f})")
            elif sum(e > lim_worst for e in errs) >= 2:
                # one sample can fall in a server warp's ack window (round start): only repeats count
                n = sum(e > lim_worst for e in errs)
                problems.append(f"{a} saw {b} more than {lim_worst:.0f} px off {n} times (worst {worst:.0f})")
    # hits and roasts
    for n in names:
        hits = sum(1 for r in logs[n] if r["kind"] == "hit")
        roasts = sorted((r["victim"], r["attacker"]) for r in logs[n] if r["kind"] == "roast")
        lines.append(f"{n}: {hits} hits taken, roasts told: {len(roasts)}")
    # players without a netlog of their own (a real JJ2+ client): what the others saw of them
    others = sorted({o[0] for n in names for r in logs[n] if r["kind"] == "state" for o in r["seen"]} - set(names))
    for o in others:
        seen_by = [n for n in names if any(any(x[0] == o for x in r["seen"]) for r in logs[n] if r["kind"] == "state")]
        hits = {n: sum(1 for r in logs[n] if r["kind"] == "saw_hit" and r.get("who") == o) for n in seen_by}
        killed = {n: sum(1 for r in logs[n] if r["kind"] == "roast" and r.get("victim") == o) for n in seen_by}
        lines.append(f"{o} (no netlog): seen by {', '.join(seen_by)}; hits seen {hits}; killed {killed}")
    notes = os.path.join(d, "notes.txt")
    if os.path.exists(notes):
        for l in open(notes, errors="replace").read().splitlines():
            if l.startswith("! "):
                # (the host's leave lines matter for clients without a netlog; the others say why they left)
                if not any(f" host: {n} left from " in l for n in names):
                    problems.append(l[2:])
            elif l:
                lines.append(l)
    told = {n: sorted((r["victim"], r["attacker"]) for r in logs[n] if r["kind"] == "roast") for n in names}
    counts = {n: len(v) for n, v in told.items()}
    if len(set(counts.values())) > 1:
        # a client that left early hears fewer; only a difference between clients that stayed counts
        stayed = [n for n in names if not any(r["kind"] == "left" and r.get("why") != "end" for r in logs[n])]
        if len({counts[n] for n in stayed}) > 1:
            problems.append("clients were told different kills: " + ", ".join(f"{n} {counts[n]}" for n in stayed))
    # the end
    for n in names:
        for r in logs[n]:
            if r["kind"] == "left" and r.get("why") not in ("end",):
                problems.append(f"{n} left: {r.get('why')}")
    st = os.path.join(d, "server.status")
    if os.path.exists(st) and open(st).read().strip() != "alive":
        problems.append("the server was gone before the end")
    return problems, lines


def main():
    out = sys.argv[1]
    scen = sys.argv[2:] or sorted(x for x in os.listdir(out) if os.path.isdir(os.path.join(out, x)))
    bad = 0
    for s in scen:
        d = os.path.join(out, s)
        if not os.path.isdir(d):
            continue
        problems, lines = check(d)
        print(f"== {s}: {'ok' if not problems else 'PROBLEMS'}")
        for l in lines:
            print("   " + l)
        for p in problems:
            print("   ! " + p)
        bad += bool(problems)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
