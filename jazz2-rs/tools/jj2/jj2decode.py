#!/usr/bin/env python3
"""Annotate a jj2relay.py capture by the layouts in jj2/PROTOCOL.md.

    jj2decode.py CAPTURE.jsonl [--no-pos] [--only tcp|udp]

Unknown ids (JJ2+ extensions) are shown as hex. Checks the UDP checksums and the event-record framing, and
reports anything that doesn't fit the documented layout ("!!").
"""
import json, struct, sys

EVENT_SIZE = {1: 4, 2: 4, 3: 2, 4: 3, 5: 2, 6: 2, 7: 8, 8: 13, 9: 2, 10: 3, 11: 5, 12: 5, 13: 2, 14: 5, 15: 3, 16: 3,
              17: 3, 18: 3, 19: 3, 20: 3, 21: 4, 22: 5, 23: 3, 24: 4, 25: 5, 26: 4, 27: 10, 28: 11, 29: 4, 30: 5,
              31: 3, 32: 7}
MODES = {0: "single", 1: "coop", 2: "battle", 3: "race", 4: "treasure", 5: "ctf"}


def checksum(b):
    a = c = 1
    for x in b:
        a = (a + x) % 251
        c = (c + a) % 251
    return a, c


def cstr(b, i):
    j = b.index(0, i) if 0 in b[i:] else len(b)
    return b[i:j].decode("latin-1"), j + 1


def players(b, i, n, with_socket):
    out = []
    for _ in range(n):
        sock = None
        if with_socket:
            sock = b[i]; i += 1
        pid, tc = b[i], b[i + 1]
        fur = b[i + 2:i + 6].hex()
        name, i = cstr(b, i + 6)
        out.append(f"{'s%d ' % sock if sock is not None else ''}p{pid} char{tc & 3} team{(tc >> 4) & 1} fur{fur} {name!r}")
    return out, i


def tcp(b):
    long = b[0] == 0
    h = 3 if long else 1
    pid = b[h]
    p = b[h + 1:]
    tag = "long " if long else ""
    try:
        if pid == 0x0D:
            return f"{tag}disconnect reason={p[0]} socket={p[1]} ver={p[2:6]!r}"
        if pid == 0x0F:
            return f"{tag}join udpPort={struct.unpack_from('<H', p, 0)[0]} ver={p[2:6]!r} local={p[6]}"
        if pid == 0x0E:
            pl, i = players(p, 1, p[0], False)
            rest = p[i:]
            return f"{tag}joining details: " + "; ".join(pl) + (f" !!extra {rest.hex()}" if rest else "")
        if pid == 0x10:
            n = p[2]
            name = p[3:3 + n].decode("latin-1")
            lc, tc = struct.unpack_from("<II", p, 3 + n)
            mode, score = p[11 + n], p[12 + n]
            tail = p[13 + n:]
            return (f"{tag}server details socket={p[0]} local={p[1]} level={name!r} levelCrc={lc:08x} tilesetCrc={tc:08x} "
                    f"mode={MODES.get(mode, mode)} maxScore={score}" + (f" tail[{len(tail)}]={tail.hex()}" if tail else ""))
        if pid == 0x11:
            pl, i = players(p, 2, p[1], False)
            return f"{tag}join notify socket={p[0]}: " + "; ".join(pl) + (f" !!extra {p[i:].hex()}" if p[i:] else "")
        if pid == 0x12:
            pl, i = players(p, 1, p[0], True)
            return f"{tag}player list: " + "; ".join(pl) + (f" !!extra {p[i:].hex()}" if p[i:] else "")
        if pid == 0x13:
            return f"{tag}game start" + (f" !!extra {p.hex()}" if p else "")
        if pid == 0x16:
            lc, tc = struct.unpack_from("<II", p, 0)
            return f"{tag}level cycle levelCrc={lc:08x} tilesetCrc={tc:08x} level={p[9:9 + p[8]].decode('latin-1')!r}"
        if pid == 0x17:
            return f"{tag}player sync player={p[0]} " + p[1:].hex()
        if pid == 0x18:
            return f"{tag}events update {p.hex()}"
        if pid == 0x19:
            return f"{tag}server stopped"
        if pid == 0x1A:
            return f"{tag}update request {p.hex()}"
        if pid == 0x1B:
            return f"{tag}chat socket={p[0] & 15} team={p[0] >> 4} sep={p[1]:02x} text={p[2:].decode('latin-1')!r}"
    except (IndexError, ValueError, struct.error) as e:
        return f"{tag}id {pid:02x} !!bad layout ({e}) {p.hex()}"
    return f"{tag}id {pid:02x} (JJ2+?) {p.hex()}"


def events(p):
    out = []
    i = 0
    while i < len(p):
        t = p[i] & 0x3F
        n = EVENT_SIZE.get(t)
        if not n:
            out.append(f"!!unknown event {t:02x} rest={p[i:].hex()}")
            break
        rec = p[i:i + n]
        if len(rec) < n:
            out.append(f"!!short event {t:02x} {rec.hex()}")
            break
        hi = p[i] >> 6
        out.append(f"ev{t:02x}{'/' + str(hi) if hi else ''}:{rec[1:].hex()}")
        i += n
    return " ".join(out)


def udp(b, d, show_pos):
    ok = checksum(b[2:]) == (b[0], b[1])
    pid = b[2]
    p = b[3:]
    pre = "" if ok else "!!checksum "
    if pid == 1:
        if not show_pos:
            return None
        mask, ticks = p[1], p[2]
        recs = p[3:]
        return f"{pre}states seq={p[0]} mask={mask:02x} ticks={ticks} recs={recs.hex()} ({len(recs)} bytes)"
    if pid == 2:
        if not show_pos:
            return None
        return f"{pre}states seq={p[0]} n={p[1]} ticks={p[2]} {p[3:].hex()}"
    if pid == 3:
        return f"{pre}ping idx={p[0]} {p[1:].hex()}"
    if pid == 4:
        return f"{pre}pong idx={p[0]} {p[1:].hex()}"
    if pid == 5:
        return f"{pre}query idx={p[0]}"
    if pid == 6:
        return f"{pre}query reply {p.hex()}"
    if pid in (7, 8):
        return f"{pre}events seq={p[0]} {events(p[1:])}"
    if pid == 0x0A:
        return f"{pre}password {p[1:1 + p[0]]!r}"
    if pid == 0x0B:
        return f"{pre}password reply ok={p[0]}"
    return f"{pre}udp {pid:02x} (JJ2+?) {p.hex()}"


def main():
    args = sys.argv[1:]
    show_pos = "--no-pos" not in args
    only = args[args.index("--only") + 1] if "--only" in args else None
    path = [a for a in args if not a.startswith("--") and a not in ("tcp", "udp")][0]
    for line in open(path):
        r = json.loads(line)
        if r["dir"] == "note":
            print(f"{r['t']:9.3f} c{r['c']} -- {r.get('note', '')}")
            continue
        if only and r["proto"] != only:
            continue
        b = bytes.fromhex(r["hex"])
        s = tcp(b) if r["proto"] == "tcp" else udp(b, r["dir"], show_pos)
        if s is not None:
            print(f"{r['t']:9.3f} c{r['c']} {r['dir']} {r['proto']} {s}")


if __name__ == "__main__":
    main()
