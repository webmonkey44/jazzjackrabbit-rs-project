#!/bin/bash
# jj2capture.sh SECONDS OUT.jsonl [server args] -- [client args]
# A real JJ2 / JJ2+ server, a logging relay (jj2relay.py -> OUT.jsonl) and a real client, with no internet:
#   namespace B: the server at 10.0.0.2:10052
#   namespace A: the relay at 10.0.0.1:10052 (TCP+UDP) and the client, which joins 10.0.0.1
# (plain 1.24 always uses TCP port 10052, so the relay cannot sit on another port beside the server.)
# Screenshots of the game windows near the end: OUT.win1.png, OUT.win2.png.
# Defaults: server "-server -battle Battle1", client "-connect 10.0.0.1".
# SDIR= / CDIR= choose the game folder of each side (default the JJ2+ install; ~/.cache/jazz4sdl/jj2-124 = plain 1.24).
# CLIENT_CMD=command: run this instead of the game as the client (e.g. our jj2client --server 10.0.0.1).
# SERVER_CMD=command: run this in namespace B instead of the game as the server (e.g. our jj2server); give it
#   its own time limit ("timeout $((T+2)) ..."), nothing stops it otherwise.
# INPUT=script: run "script" in namespace A 8 s after the client starts (e.g. xdotool key presses on its window).
T=${1:-30}; OUT=$(realpath -m "$2"); shift 2
SRV=(); CLI=(); side=s
for x in "$@"; do if [ "$x" = "--" ]; then side=c; elif [ $side = s ]; then SRV+=("$x"); else CLI+=("$x"); fi; done
[ ${#SRV[@]} = 0 ] && SRV=(-server -battle Battle1)
[ ${#CLI[@]} = 0 ] && CLI=(-connect 10.0.0.1)
R=$HOME/.cache/jazz4sdl/jj2plus-real; TOOLS=$(dirname "$(realpath "$0")")
. $R/env.sh; export DISPLAY=${DISPLAY:-:1}
# Wine's SDL bus sees the user's own USB joystick (0e8f:0012) first; hide it so tests get tools/vpad.py's pad
export SDL_GAMECONTROLLER_IGNORE_DEVICES=${SDL_GAMECONTROLLER_IGNORE_DEVICES:-0x0e8f/0x0012}
rm -f "$OUT" "$OUT".win*.png
SDIR=${SDIR:-$R/game}; CDIR=${CDIR:-$R/game}
# JJ2+-only switches; plain 1.24 would read them as part of the level name
SX=; CX=; [ -f "$SDIR/plus.dll" ] && SX="-noupdate -nochatlogger"; [ -f "$CDIR/plus.dll" ] && CX="-noupdate -nochatlogger"
export T OUT TOOLS R SDIR CDIR SX CX INPUT CLIENT_CMD SERVER_CMD
export SRVARGS="${SRV[*]}" CLIARGS="${CLI[*]}"
unshare -rn bash -c '
  ip link set lo up
  unshare -n sleep $((T+30)) & NB=$!; sleep 0.3
  ip link add va type veth peer name vb netns /proc/$NB/ns/net
  ip addr add 10.0.0.1/24 dev va; ip link set va up
  nsenter -t $NB -n sh -c "ip link set lo up; ip addr add 10.0.0.2/24 dev vb; ip link set vb up"
  python3 -I "$TOOLS/jj2relay.py" --bind 10.0.0.1 --listen 10052 --server 10.0.0.2:10052 --log "$OUT" & RELAY=$!
  if [ -n "$SERVER_CMD" ]; then nsenter -t $NB -n bash -c "$SERVER_CMD" > "$OUT.server.log" 2>&1 &
  else (cd "$SDIR" && exec nsenter -t $NB -n wine Jazz2.exe $SRVARGS $SX > "$OUT.server.log" 2>&1) & fi
  sleep 6
  if [ -n "$CLIENT_CMD" ]; then bash -c "$CLIENT_CMD" > "$OUT.client.log" 2>&1 &
  else (cd "$CDIR" && exec wine Jazz2.exe $CLIARGS $CX > "$OUT.client.log" 2>&1) & fi
  if [ -n "$INPUT" ]; then sleep 8; bash -c "$INPUT"; fi
  while [ $SECONDS -lt $((T-1)) ]; do sleep 1; done
  i=0; for id in $(env -u LD_LIBRARY_PATH xwininfo -root -tree | grep "\"Jazz Jackrabbit 2" | awk "{print \$1}"); do
    i=$((i+1)); env -u LD_LIBRARY_PATH import -window $id "$OUT.win$i.png" 2>/dev/null
  done
  wineserver -k; kill $RELAY $NB; wait' 2>&1 | grep -v -E "Bad file descriptor|^$" | tail -5
echo "packets: $(grep -c '"dir": "[cs]2' "$OUT" 2>/dev/null)"
