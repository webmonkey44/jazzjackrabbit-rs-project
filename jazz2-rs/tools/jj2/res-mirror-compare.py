#!/usr/bin/env python3
# res-mirror-compare.py OUT_DIR
#
# Compares what each client got from the C++ server (OUT_DIR/cpp) and from
# the Rust server (OUT_DIR/rs), see res-mirror.sh.
#
#  join:    everything up to and including the client's own spawn
#           (CreateControllablePlayer) must be the same, line for line;
#  types:   the packets after it, counted by type (play depends on timing,
#           so only the counts and the kinds are compared);
#  formats: for each type, the payload lengths seen in each (a packet the
#           Rust server writes differently shows up here).
import collections
import os
import sys

out = sys.argv[1]
failed = False


def load(path):
    try:
        with open(path) as f:
            return [l.rstrip("\n") for l in f]
    except OSError:
        return None


def kind(line):
    p = line.split(" ")
    return p[0] if p[0] == "LoadLevel" else p[1]


def mask_blink(line):
    # a player's draw flag blinks while it is invulnerable; when a joiner
    # is synced depends on the wall clock, so the bit is left out
    p = line.split(" ")
    if len(p) == 3 and p[1] == "CreateRemoteActor":
        b = bytearray.fromhex(p[2])
        if len(b) > 1 and b[0] < 0x80:
            b[1] &= ~0x04
            p[2] = b.hex()
    return " ".join(p)


def varint_end(b, i):
    while b[i] & 0x80:
        i += 1
    return i + 1


def mask_pos(line):
    # where moving actors are when a later joiner is synced depends on the
    # wall clock too: their positions are left out
    p = line.split(" ")
    if len(p) == 3 and p[1] == "CreateRemoteActor":
        b = bytes.fromhex(p[2])
        i = varint_end(b, 0) + 1
        j = varint_end(b, varint_end(b, i))
        p[2] = b[:i].hex() + "[xy]" + b[j:].hex()
    return " ".join(p)


MASK_POS = False
# what only happens where a player walks (see the types after the spawn)
PATH_TYPES = {"PlayerActivateSpring", "PlayerChangeWeapon", "PlayerPush", "PlayerTakeDamage", "PlayerWarpIn",
              "PlayerMoveInstantly", "CreateDebris", "AdvanceTileAnimation", "PlayCommonSfx", "SetTrigger"}


def sort_runs(lines):
    # a joiner gets the actors in _remotingActors order, a hash map keyed by
    # pointer in the C++: runs of actor creations are compared as sets
    out, run = [], []
    for l in lines + [None]:
        if l is not None and kind(l) in ("CreateRemoteActor", "CreateMirroredActor"):
            run.append(mask_pos(mask_blink(l)) if MASK_POS else mask_blink(l))
            continue
        out += sorted(run)
        run = []
        if l is not None:
            out.append(l)
    return out


def join_part(lines):
    for i, l in enumerate(lines):
        if kind(l) == "CreateControllablePlayer":
            return lines[: i + 1], lines[i + 1 :]
    return lines, []


for who in ("alice", "bob"):
    a = load(os.path.join(out, "cpp", who + ".dump"))
    b = load(os.path.join(out, "rs", who + ".dump"))
    print(f"== {who}")
    if a is None or b is None:
        print("  missing dump:", "cpp" if a is None else "rs")
        failed = True
        continue
    # UpdateAllActors carry the moment's positions: left out of the join comparison
    ja, pa = join_part([l for l in a])
    jb, pb = join_part([l for l in b])
    # the first joiner meets a level nothing has moved in yet; later ones do not
    MASK_POS = who != "alice"
    ja_ = sort_runs([l for l in ja if kind(l) != "UpdateAllActors"])
    jb_ = sort_runs([l for l in jb if kind(l) != "UpdateAllActors"])
    if ja_ == jb_:
        print(f"  join: same ({len(ja_)} packets)")
    else:
        failed = True
        n = next((i for i, (x, y) in enumerate(zip(ja_, jb_)) if x != y), min(len(ja_), len(jb_)))
        print(f"  join: differs at packet {n + 1} (cpp {len(ja_)}, rs {len(jb_)})")
        for i in range(max(0, n - 1), min(n + 3, max(len(ja_), len(jb_)))):
            x = ja_[i] if i < len(ja_) else "-"
            y = jb_[i] if i < len(jb_) else "-"
            mark = " " if x == y else "!"
            print(f"   {mark} cpp {x[:150]}")
            print(f"   {mark} rs  {y[:150]}")
    ca = collections.Counter(kind(l) for l in pa)
    cb = collections.Counter(kind(l) for l in pb)
    print("  types after the spawn (cpp / rs):")
    for k in sorted(set(ca) | set(cb)):
        mark = " " if (ca[k] > 0) == (cb[k] > 0) else "!"
        if mark == "!" and k in PATH_TYPES:
            # the clients play by the clock, not by frames: after the round-start warp (random spawn
            # points from a random state the play has moved on) the paths part, and with them these
            mark = "~"
        if mark == "!":
            failed = True
        print(f"   {mark} {k:28} {ca[k]:6} / {cb[k]:<6}")
    # payload lengths per type (hex chars / 2), as sets
    la = collections.defaultdict(set)
    lb = collections.defaultdict(set)
    for src, dst in ((pa, la), (pb, lb)):
        for l in src:
            p = l.split(" ")
            if len(p) >= 3 and p[1] not in ("UpdateAllActors", "PeerSetProperty", "ChatMessage"):
                dst[p[1]].add(len(p[-1]) // 2)
    odd = [k for k in sorted(set(la) & set(lb)) if la[k] != lb[k]]
    for k in odd:
        print(f"   formats {k}: cpp {sorted(la[k])[:8]} rs {sorted(lb[k])[:8]}")

print("RESULT:", "differ" if failed else "same")
sys.exit(1 if failed else 0)
