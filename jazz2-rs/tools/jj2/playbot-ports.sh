#!/bin/bash
# playbot-ports.sh ROUND_DIR LOCKSTEP GAME_DIR: the bot's routes played in both ports.
# Every JJ2-side report of the round that has an input (exits, problems, conversions) is replayed in the
# C++ build and in the Rust port with all events on (lockstep player, seed 1, fixed step); the two traces
# must match frame for frame. Output: ROUND_DIR/ports/reports.jsonl, one line per route:
#   {"kind":"port_same"|"port_divergence"|"port_error","level":...,"frames":N,"input":...,"detail":...}
D=$1; L=$2; G=$3; O="$D/ports"; mkdir -p "$O"; : > "$O/reports.jsonl"
EV=$(seq -s, 1 600)
for ph in learn-jj2 play; do [ -f "$D/$ph/reports.jsonl" ] && sed "s#^#$ph\t#" "$D/$ph/reports.jsonl"; done |
python3 -I -c '
import sys, json, os
seen = set()
for l in sys.stdin:
    ph, _, l = l.partition("\t")
    try: d = json.loads(l)
    except ValueError: continue
    inp = d.get("input")
    det = d.get("detail")
    jj1 = det == "jj1" or (isinstance(det, dict) and det.get("game") == "jj1") or d["kind"].startswith("jj1")
    if not inp or jj1 or not d.get("frame"): continue
    key = (d["level"], ph, inp)
    if key in seen: continue
    seen.add(key)
    print(d["level"], d["frame"] + 120, ph + "/" + inp, sep="\t")
' | while IFS=$'\t' read -r level frames inp; do
	[ -f "$D/../STOP" ] && break
	path="$D/$inp"; [ -f "$path" ] || continue
	out=$(cd "$O" && LOCKSTEP_EVENTS=$EV timeout 600 nice -n 15 "$L" player "$G" "$level" "$frames" "$path" 2>&1 | tail -3 | tr '\n' ' ')
	case "$out" in
		same*) kind=port_same ;;
		*panicked*|*"not implemented"*|"") kind=port_error ;;
		*) kind=port_divergence ;;
	esac
	python3 -I -c 'import json,sys; print(json.dumps({"kind":sys.argv[1],"level":sys.argv[2],"frames":int(sys.argv[3]),"input":sys.argv[4],"detail":sys.argv[5].strip()[:400]}))' \
		"$kind" "$level" "$frames" "$inp" "$out" >> "$O/reports.jsonl"
done
echo "ports: $(grep -c port_same "$O/reports.jsonl") same, $(grep -c port_divergence "$O/reports.jsonl") diverge, $(grep -c port_error "$O/reports.jsonl") errors"
