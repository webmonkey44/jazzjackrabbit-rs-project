#!/bin/bash
# Server/client matrix (SERVER-TODO 19): the same short battle on every server with the clients it takes,
# each client writing what it sees (netlog), then tools/netmatrix-check.py compares the sides.
#
#   tools/netmatrix.sh OUT_DIR [SECONDS] [SCENARIO...]
#
# Scenarios (default: all):
#   res-cpp     C++ Resurrection server        2 resplayers
#   res-rs      Rust Resurrection server       2 resplayers
#   jj2-rs      Rust JJ2 host                  Rust game client (playbot moves) + jj2client
#   hybrid-cpp  C++ Resurrection + resbridge   resplayer + Rust game client + jj2client
#   hybrid-rs   Rust Resurrection + resbridge  resplayer + Rust game client + jj2client
#   plus-on-jj2rs   Rust JJ2 host              real JJ2+ client (Wine) + jj2client
#   plus-on-hybrid  Rust Resurrection + bridge real JJ2+ client (Wine) + resplayer + jj2client
#   plus-server     real JJ2+ server (Wine)    Rust game client + jj2client
#   v124-alone      Rust JJ2 host              plain JJ2 1.24 client (Wine) alone: must stay to the end
# The plus-* and v124-* scenarios need the JJ2+ install in ~/.cache/jazz4sdl/jj2plus-real and an X display; the whole run
# then goes into a private network namespace (loopback only, no internet), as JJ2 1.24 only uses port 10052.
# Env: MODE (battle, ctf, race, treasure; default battle: the map and mode everywhere), GAME (game folder, default test/linux-dev), RS_DIR (Rust release folder), CPP_BIN, MODEL (playbot model).
# MODE=race with plus-server: give SECONDS >= 60; JJ2+ race levels start with a 30 s pregame.
# Ports 17460-17462 and 10080 on localhost.

set -u
J=$(cd "$(dirname "$0")/.." && pwd)
OUT=${1:?usage: netmatrix.sh OUT_DIR [SECONDS] [SCENARIO...]}
SECS=${2:-45}
shift $(( $# >= 2 ? 2 : 1 ))
SCEN=${*:-res-cpp res-rs jj2-rs hybrid-cpp hybrid-rs}
GAME=${GAME:-$J/test/linux-dev}
RS_DIR=${RS_DIR:-$HOME/.cache/jazz4sdl/rs-game/release}
CPP_BIN=${CPP_BIN:-$J/jazz2-resurrection-extended/build/jazz2}
MODEL=${MODEL:-$HOME/.cache/jazz4sdl/playbot/model.txt}
MODE=${MODE:-battle}
case $MODE in
# (START: a start position in the map for jj2client, tile x * 32, tile y * 32 - 8 as the servers spawn)
battle) LEVEL=battle1 RES_MODE=battle PLUS_FLAG=-battle PLUS_LEVEL=Battle1 START=1056,2424 ;;
ctf) LEVEL=sharectf RES_MODE=ctf PLUS_FLAG=-capture PLUS_LEVEL=Sharectf START=2912,568 ;;
race) LEVEL=race1 RES_MODE=race PLUS_FLAG=-race PLUS_LEVEL=Race1 START=32,696 ;;
treasure) LEVEL=treasur1 RES_MODE=treasurehunt PLUS_FLAG=-treasure PLUS_LEVEL=Treasur1 START=4160,120 ;;
*) echo "unknown MODE $MODE"; exit 1 ;;
esac
RES_PORT=17460
JJ2_PORT=10080
PLUS=$HOME/.cache/jazz4sdl/jj2plus-real
mkdir -p "$OUT"
case " $SCEN " in
*" plus-"* | *" v124-"*)
	if [ -z "${NETMATRIX_NS:-}" ]; then
		OUT=$(realpath "$OUT")
		exec unshare -rn env NETMATRIX_NS=1 bash -c 'ip link set lo up; ip addr add 10.0.0.2/8 dev lo; exec bash "$0" "$@"' "$0" "$OUT" "$SECS" $SCEN
	fi
	JJ2_PORT=10052
	;;
esac

res_config() {
	cat > "$1" <<EOF
{
	"ServerName": "netmatrix",
	"ServerPort": $RES_PORT,
	"MaxPlayerCount": 8,
	"PreGameSecs": 3,
	"Playlist": [ { "LevelName": "unknown/$LEVEL", "GameMode": "$RES_MODE", "PreGameSecs": 3, "TotalKills": 20, "TotalLaps": 3 } ]
}
EOF
}

wait_for() { # file pattern tries
	local t=0
	while ! grep -aqi "$2" "$1" 2>/dev/null && [ $t -lt "$3" ]; do sleep 0.2; t=$((t + 1)); done
}

start_res() { # cpp|rs dir
	local d=$2
	res_config "$d/srv.json"
	if [ "$1" = cpp ]; then
		mkdir -p "$d/game"
		for x in Cache Content Source; do ln -sfn "$GAME/$x" "$d/game/$x"; done
		cp "$CPP_BIN" "$d/game/jazz2"
		(cd "$d/game" && exec timeout $((SECS + 30)) ./jazz2 /headless /config "$d/game/jazz2.config" /server "$d/srv.json") > "$d/server.log" 2>&1 &
	else
		timeout $((SECS + 30)) "$RS_DIR/jazz2-rs" --dir "$GAME" --headless --mute --res-server "$d/srv.json" > "$d/server.log" 2>&1 &
	fi
	echo $! > "$d/server.pid"
	wait_for "$d/server.log" 'is ready' 300
	sleep 1
}

start_bridge() { # dir
	timeout $((SECS + 20)) "$RS_DIR/resbridge" --res 127.0.0.1:$RES_PORT --dir "$GAME" --port $JJ2_PORT --no-upnp --v4-only > "$1/bridge.log" 2>&1 &
	wait_for "$1/bridge.log" 'JJ2 server on port' 100
	sleep 1
}

resplayer() { # dir name
	RESPLAYER_NETLOG="$1/$2.netlog" timeout $((SECS + 5)) "$RS_DIR/examples/resplayer" 127.0.0.1:$RES_PORT "$2" "$SECS" > "$1/$2.log" 2>&1 &
}

gameclient() { # dir name seed
	local frames=$((SECS * 60))
	"$RS_DIR/playbot" --dir "$GAME" --model "$MODEL" --net-input "$1/$2.input" --frames "$frames" --seed "$3" unknown/$LEVEL 2> "$1/$2.playbot.log"
	JAZZ2_NETLOG="$1/$2.netlog" timeout $((SECS + 10)) "$RS_DIR/jazz2-rs" --dir "$GAME" --headless --mute --name "$2" \
		--connect 127.0.0.1:$JJ2_PORT --input "$1/$2.input" --frames "$frames" > "$1/$2.log" 2>&1 &
}

jj2client() { # dir name
	timeout $((SECS + 5)) "$RS_DIR/jj2client" --server 127.0.0.1:$JJ2_PORT --name "$2" --seconds "$SECS" --pos "$START" --hunt --shots 200 --netlog "$1/$2.netlog" > "$1/$2.log" 2>&1 &
}

# the real JJ2+ (Wine, its own prefix and home); a client joins 127.0.0.1, a server hosts the mode's map
plus_game() { # dir name args...
	local d=$1 n=$2
	shift 2
	(
		. "$PLUS/env.sh"
		export DISPLAY=${DISPLAY:-:1} SDL_GAMECONTROLLER_IGNORE_DEVICES=0x0e8f/0x0012
		local g=${PLUS_GAME:-$PLUS/game} x="-noupdate -nochatlogger"
		[ -f "$g/plus.dll" ] || x=
		cd "$g" && exec timeout $((SECS + 20)) wine Jazz2.exe "$@" $x
	) > "$d/$n.log" 2>&1 &
	echo $! > "$d/$n.pid"
}

plus_stop() {
	(. "$PLUS/env.sh" && wineserver -k) 2>/dev/null
}

server_alive() { # dir
	if kill -0 "$(cat "$1/server.pid" 2>/dev/null)" 2>/dev/null; then echo alive > "$1/server.status"; else echo gone > "$1/server.status"; fi
}

for s in $SCEN; do
	d="$OUT/$s"
	rm -rf "${d:?}"
	mkdir -p "$d"
	echo "== $s"
	case $s in
	res-cpp | res-rs)
		start_res "${s#res-}" "$d"
		resplayer "$d" Alice
		sleep 1
		resplayer "$d" Bob
		;;
	jj2-rs)
		timeout $((SECS + 30)) "$RS_DIR/jazz2-rs" --dir "$GAME" --headless --mute --host $LEVEL --mode $MODE --port $JJ2_PORT --no-upnp --max-score 20 > "$d/server.log" 2>&1 &
		echo $! > "$d/server.pid"
		wait_for "$d/server.log" 'on port' 100
		sleep 1
		gameclient "$d" Bot1 7
		sleep 1
		jj2client "$d" Jay
		;;
	hybrid-cpp | hybrid-rs)
		start_res "${s#hybrid-}" "$d"
		start_bridge "$d"
		resplayer "$d" Alice
		sleep 1
		gameclient "$d" Bot1 7
		sleep 1
		jj2client "$d" Jay
		;;
	plus-on-jj2rs)
		timeout $((SECS + 30)) "$RS_DIR/jazz2-rs" --dir "$GAME" --headless --mute --host $LEVEL --mode $MODE --port $JJ2_PORT --no-upnp --max-score 20 > "$d/server.log" 2>&1 &
		echo $! > "$d/server.pid"
		wait_for "$d/server.log" 'on port' 100
		sleep 1
		plus_game "$d" Plus -connect 127.0.0.1
		sleep 8
		jj2client "$d" Jay
		;;
	plus-on-hybrid)
		start_res rs "$d"
		start_bridge "$d"
		resplayer "$d" Alice
		plus_game "$d" Plus -connect 127.0.0.1
		sleep 8
		jj2client "$d" Jay
		;;
	plus-server)
		plus_game "$d" server -server $PLUS_FLAG $PLUS_LEVEL
		sleep 10
		gameclient "$d" Bot1 7
		sleep 1
		jj2client "$d" Jay
		;;
	v124-alone)
		# client and host in one namespace fight over UDP port 10052 (plain 1.24 binds it too), so this one runs
		# as tools/jj2capture.sh does: the host in a namespace of its own behind a logging relay
		CDIR=$HOME/.cache/jazz4sdl/jj2-124 SERVER_CMD="timeout $((SECS + 2)) $RS_DIR/jazz2-rs --dir $GAME --headless --mute --host $LEVEL --mode $MODE --port 10052 --no-upnp" \
			bash "$J/tools/jj2capture.sh" "$SECS" "$d/cap.jsonl" > "$d/capture.log" 2>&1
		cp "$d/cap.jsonl.server.log" "$d/server.log"
		# joined and still there 5 s before the end (the capture closes the client then)
		end=$(date -d "-5 sec" +%s)
		{
			grep -a " left from " "$d/server.log" | while read -r day tm rest; do
				[ "$(date -u -d "$day $tm" +%s)" -lt "$end" ] && echo "! left early: $day $tm $rest"
			done
			echo "joins: $(grep -a -c " joined from " "$d/server.log")"
		} > "$d/notes.txt"
		echo alive > "$d/server.status"
		continue
		;;
	*)
		echo "unknown scenario $s"
		continue
		;;
	esac
	sleep "$SECS"
	server_alive "$d"
	# a client without a netlog that left before the end (the host logs joins and leaves)
	grep -a " left from " "$d/server.log" 2>/dev/null | sed 's/^/! left early: /' > "$d/notes.txt"
	grep -a -c " joined from " "$d/server.log" 2>/dev/null | sed 's/^/joins: /' >> "$d/notes.txt"
	sleep 8
	case $s in plus-* | v124-*) plus_stop ;; esac
	# what is left of this scenario (servers and bridges run under timeout too)
	for p in $(jobs -p); do kill "$p" 2>/dev/null; done
	wait 2>/dev/null
done
python3 "$J/tools/netmatrix-check.py" "$OUT" $SCEN
