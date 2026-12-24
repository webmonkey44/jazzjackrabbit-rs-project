#!/bin/bash
# res-mirror.sh CONFIG.json OUT_DIR [SECONDS]
#
# The C++ and the Rust Resurrection servers must be mirrors of each other
# (RES-SERVER-RUST.md). This runs the same server JSON on both, joins the
# same two scripted clients (resplayer Alice, then Bob a second later) and
# keeps what each client received, normalised (resnet::dump), in
# OUT_DIR/{cpp,rs}/{alice,bob}.dump, then compares them.
#
# Both servers run with JAZZ2_SEED=1 and a fresh config, so they start from
# the same random state. Environment:
#   GAME      game folder (Cache, Content, Source)   default jj2/test/linux-dev
#   CPP_BIN   the C++ jazz2                           default the reference build
#   RS_DIR    the Rust release folder (jazz2-rs, examples/resplayer)
#   BOB_DELAY seconds between Alice and Bob joining   default 1 (more for a
#             mid-round join)
#   ALICE_CHAT, BOB_CHAT  chat lines (commands too), '|' between them, sent
#             one every 500 ms after the spawn
#   ALICE_GOTO, BOB_GOTO  "x,y;x,y": walk these points (resplayer RESPLAYER_GOTO),
#             from ALICE_GOTO_AFTER / BOB_GOTO_AFTER seconds on
set -u
CFG=$(readlink -f "$1"); OUT=$(readlink -m "$2"); SECS=${3:-20}
J=$(cd "$(dirname "$0")/.." && pwd)
GAME=${GAME:-$J/test/linux-dev}
CPP_BIN=${CPP_BIN:-$J/jazz2-resurrection-extended/build/jazz2}
RS_DIR=${RS_DIR:-$HOME/.cache/jazz4sdl/rs-game/release}
BOB_DELAY=${BOB_DELAY:-1}
PORT=$(grep -o '"ServerPort"[^,]*' "$CFG" | grep -o '[0-9]*$')
[ -n "$PORT" ] || { echo "no ServerPort in $CFG"; exit 1; }

clients() {
	local d=$1
	# the C++ server takes a few seconds to load: the clients join once the
	# level is ready, so both servers are at the same point
	local t=0
	while ! grep -aqi 'is ready' "$d/server.log" 2>/dev/null && [ $t -lt 60 ]; do
		sleep 0.2
		t=$((t + 1))
	done
	sleep 1
	RESPLAYER_CHAT="${ALICE_CHAT:-}" RESPLAYER_GOTO="${ALICE_GOTO:-}" RESPLAYER_GOTO_AFTER="${ALICE_GOTO_AFTER:-}" RESPLAYER_DUMP=$d/alice.dump timeout $((SECS + 5)) "$RS_DIR/examples/resplayer" 127.0.0.1:$PORT Alice $SECS > $d/alice.log 2>&1 &
	local a=$!
	sleep "$BOB_DELAY"
	# Bob stays 2 s longer than Alice, so he sees her leave
	local bs=$((SECS + 2 - BOB_DELAY))
	RESPLAYER_CHAT="${BOB_CHAT:-}" RESPLAYER_GOTO="${BOB_GOTO:-}" RESPLAYER_GOTO_AFTER="${BOB_GOTO_AFTER:-}" RESPLAYER_DUMP=$d/bob.dump timeout $((bs + 6)) "$RS_DIR/examples/resplayer" 127.0.0.1:$PORT Bob $bs > $d/bob.log 2>&1
	wait $a
}

run() {
	local which=$1 d=$OUT/$1
	mkdir -p "$d"
	if [ "$which" = cpp ]; then
		# the C++ server reads Cache/Content/Source next to it: a folder of links
		mkdir -p "$d/game"
		for x in Cache Content Source; do ln -sfn "$GAME/$x" "$d/game/$x"; done
		cp "$CPP_BIN" "$d/game/jazz2"
		rm -f "$d/game/jazz2.config"
		(cd "$d/game" && JAZZ2_SEED=1 exec timeout $((SECS + 20)) ./jazz2 /headless /config "$d/game/jazz2.config" /server "$CFG") > "$d/server.log" 2>&1 &
	else
		JAZZ2_SEED=1 timeout $((SECS + 20)) "$RS_DIR/jazz2-rs" --dir "$GAME" --headless --mute --res-server "$CFG" > "$d/server.log" 2>&1 &
	fi
	local s=$!
	clients "$d"
	sleep 1
	kill $s 2>/dev/null
	wait $s 2>/dev/null
}

run cpp
run rs
python3 -I "$J/tools/res-mirror-compare.py" "$OUT"
