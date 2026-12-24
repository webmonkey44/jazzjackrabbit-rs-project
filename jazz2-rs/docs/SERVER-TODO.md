# JJ2 / JJ2+ server stage (stage 2 of full JJ2+ compatibility)

Started 2026-12-23, after the maps/scripts stage (MAPS-SCRIPTS-TODO.md, all done). Goal (user): Resurrection
Extended joins and hosts JJ2+ servers, with BOTH network stacks: its own multiplayer unchanged, plus the original
JJ2 1.24 / JJ2+ protocol, chosen by the server joined. A "both" server accepts either client and plays fair
(memory: map-compat-both-mode, multiplayer-fair-play). Online: server/mode rules only, no optional extras, cheats
or debug switches. Test only against local servers (real JJ2+ under Wine, no network) until the user agrees to
public ones (s390x public-list tests were allowed for our own servers).

Resume rule: open this file, continue at the first item not [x]; tick items as they finish; keep notes in
jj2/NOTES.md ("JJ2 network protocol" section) and the protocol write-up in jj2/PROTOCOL.md.

## Items
- [x] 1. (2026-12-23: PROTOCOL.md; open field offsets listed there for item 2) The JJ2 1.24 wire protocol from the decompile (`jazz2-re/decompiled/Jazz2.decomp.c`, 0x480C00-0x48A000:
  NetStart, Server_Do 0x4890A0, Client_ConnectToServer, Client_Do, Client_HandleServerPacket,
  Client_HandleGamePacket 0x481EC0, NetSendPacket, NetActionCheck_*): transports (TCP join/level/chat, UDP game
  state), port, packet framing, checksums, every packet id with its fields -> PROTOCOL.md.
- [x] 2. (2026-12-23: tools/jj2capture.sh + jj2relay.py + xkeys.py + jj2capset.sh + jj2decode.py; set1 captured; more scenarios listed under PROTOCOL.md open questions, captured when an item needs them) A local capture setup: real JJ2+ 6.6d server + client under Wine on one machine, a logging TCP/UDP relay
  (std-only tool, no installs) between them; captures of join, level change, movement, shooting, chat, death.
- [ ] 3. (next after the game client works in plain mode; known so far in PROTOCOL.md "JJ2+ <-> JJ2+") JJ2+'s extensions (plus.dll disassembly + captures): the version handshake, plus-only packets
  (AngelScript `jjSTREAM` packets, `jjSendPacket`, extra game modes, spectating...). -> PROTOCOL.md.
- [x] 4. (2026-12-23: crates/jj2net tcp.rs/udp.rs, tests/captures.rs on 132 real packets; JJ2+ parts grow with item 3) A protocol codec (Rust, std only) with tests from the captures (encode(decode(x)) == x).
- [ ] 5. (2026-12-23: protocol client jj2net::client + bin jj2client joins the real 1.24 AND JJ2+ servers; the GAME
  joins too: `jazz2-rs --connect HOST[:PORT] --name NAME` loads the server's level (Cache/Episodes/*/NAME.j2l),
  spawns on a multiplayer start (online only), sends its player (pos, facing, JJ2 anim+frame, speed), and draws
  the other players as `actors/puppet.rs` RemotePlayer — checked both ways against the real 1.24 server
  (captures g1/g2). Shots both ways (event 07) and hits on us (0C) work against the JJ2+ server (g3/g4). Left: names over puppets, chat in the HUD, our hits on others, deaths/respawn (0E),
  pickups and generator states (0x18), level cycle (0x16), downloads (0x14/0x15), leaving players, menu entry) Rust client: connect to the local JJ2+ server, join, download/load the level, spawn, move, shoot, chat;
  remote players drawn and simulated from the packets.
- [ ] 6. Rust server: real JJ2+ clients join ours; game modes (battle, CTF, race, treasure...) by the rules.
  - (2026-12-23) Transport/lobby layer `jj2net::server` + bin `jj2server LEVEL.j2l TILESET.j2t` (CRCs = header
    field 0xE2): IPv4 + IPv6 listening, join sequence, player list, join notify, chat, ping/pong, query reply,
    password, positions and events relayed per dialect (JJ2+ extra state byte, events u32 = 3), JJ2+ handshake
    (0x10 tail with session nonce, 0x3F, JJ2+ 0x0E/0x11/0x12, 0x5B/0x49/0x51, 0x1A reply 0x44/0x4C/0x41/0x52/0x55/
    0x45/0x4A/0x18, UDP bind by nonce, 0x09 latency pings), duplicate names get a digit, UPnP TCP+UDP.
    Fair play: a client's event records may only name its own players; server-only types dropped. Hardening:
    per-IP connections, join timeout, send-buffer cap, UDP rate limit, frame caps, cleaned names/chat.
    Checked with real clients in the capture rig (`SERVER_CMD=` in tools/jj2capture.sh): the plain 1.24 client
    (s2) and the JJ2+ 6.6d client (s6) each play Battle1 on it, and both together see each other (s7).
    Unit tests: two clients join/chat/positions/event ownership, IPv6 join, password/ping/query, hostile TCP/UDP
    + per-IP limit, JJ2+ layouts from the capture.
  - Left: the game on top (hits/kills/scores: the 1.24 host decides hits itself, ev0C, so the headless Rust game
    has to host), generator states (0x18 from the level), the meaning of the replayed JJ2+ packets, level cycle,
    downloads (0x14/0x15), list server registration (10054), JJ2+ chat/commands, spectators.
- [ ] 7. C++ (the oracle tree) gets the same stack.
- [ ] 8. Server picker: which stack by the server joined; "both" mode servers.
- [x] 10. (2026-12-23, asked by the user) UPnP for servers and clients. Rust `jj2net::upnp` (std only: SSDP, IGD
  description, SOAP add/remove/external IP, lease 3600 renewed at half, 725 -> permanent, removed on drop):
  the game client maps its UDP port when joining an internet address (`--no-upnp` turns it off); our JJ2
  server (item 6) maps TCP+UDP 10052 with the same `Forward`. C++ `Multiplayer/UpnpForward`: the Resurrection
  server maps ServerPort/UDP (config "UPnP", default true; not ad hoc), a client joining a public IPv4 server
  maps its ENet port. Tested: Rust unit tests (fake router, 5) and both stacks against tools/fake_igd.py over
  real SSDP multicast in a private netns (normal and permanent-only routers). Not yet tried on a real router.
- [ ] 11. (user, 2026-12-23: "The resurrection server needs to be on rust as well") Resurrection's own multiplayer
  in Rust, wire-compatible with the C++ tree so Rust and C++ clients/servers mix:
  a. [x] (2026-12-23) ENet transport: crates/enet (std only, a port of the zpl state machine; IPv4 + native IPv6,
     dual-stack fallback; waiting-data cap). Unit tests (v4, v6, timeout, garbage) and interop with a C++ peer
     built from the tree's enet.h, both directions, IPv4 and IPv6: 50 ordered reliable, 100 KB fragmented,
     unsequenced, connect/disconnect data (crates/enet/examples/interop.rs).
  b. [x] (2026-12-23) The packet layer: crates/resnet (codec = MemoryStream LEB128/zigzag/LE, bounds-checked and
     length-capped; packet ids; Reason; Auth, AuthResponse, ValidateAssets(+Response), StreamAsset, LoadLevel;
     CRC-32). `client::Client` and bin `resprobe` join the C++ dedicated server over IPv4 and IPv6 (auth, asset
     check, the level streamed, LoadLevel, clean leave). `server::Server` (handshake, asset check + streaming,
     LoadLevel; per-IP limit, auth timeout, packet size/rate caps) and bin `resserver`: the real C++ client joins
     it, loads the level and sends LevelReady. `resserver --evil` = hostile asset streams for client tests;
     examples/hostile.rs = hostile handshakes for server tests. Unit tests incl. truncation and random-input fuzz.
  c. Client: join, level load, remote actors/players, chat, scoreboard; then the server side and game modes
     (MpLevelHandler.cpp 10.8k lines, GameModes/*), asset streaming, reconnect window.
  d. Server discovery: LAN broadcast + the public list (https://de4th.dev/jazz2/servers; HTTPS without crates:
     WinHTTP on Windows, libcurl loaded at run time elsewhere).
- [ ] 12. (user, 2026-12-23) Both sides of each stack on its public lists, tested from the PC and s390x:
  - JJ2 stack: list servers (list.jj2.plus / list.digiex.net / list.pukenukem.com; 10057 ASCII list readable, checked
    2026-12-23). Client: browse + join (to do). Server: register — done 2026-12-23 (`jj2net::listserver`,
    `jazz2-rs --host ... --list`, `jj2server --list`; the s390x server is on list.jj2.plus).
  - Resurrection stack: (2026-12-23) both trees speak protocol 3.9.0 (upstream tag 3.9.0, wire diffed against
    3.8.0): version range in AuthResponse (flag 0x01, VarU64 min/max; server checks the range, client refuses a
    server without one), LAN discovery and public list ("vmin"/"vmax"), PlaySfx flags byte, StopSfx 94, ring
    lights. Checked: resprobe vs the C++ server (range 3.9.0), hostile 3.8.1/3.9.1 kicked, the real C++ client
    vs resserver, bridge game on 3.9.0. Levels stream in upstream's level format v1 (LevelWire.cpp /
    resnet::level_wire, converted at the network edge). Checked against an official 3.9.0 build both ways:
    official client joins our server and loads the level; our client joins the official server and loads its
    level; both clients load levels from resserver. See NETWORK.md section 2.
  - Real router UPnP: checked 2026-12-23 (mapping opened, a packet from s390x arrived via the public address,
    mapping gone afterwards).
- [ ] 13. (user, 2026-12-23) Native IPv6 in every mode (JJ2 stack client/server, Resurrection stack, lists, UPnP
  IPv6 pinholes where the router has WANIPv6FirewallControl; this router has not). IPv6 listening on, not advertised
  on public lists yet.
- [ ] 14. (user, 2026-12-23) Severe hardening of both stacks in both trees: parsers bounds-checked and fuzzed,
  per-address connection and rate limits, allocation caps, timeouts, server-side validation of client claims
  (fair play), without changing the wire for well-formed peers.
  - (2026-12-23) C++ Main.cpp handshake: password capped (256), short fields kick (no uninitialized memory in
    names), control characters refused in names; client side: asset count/path/level-name caps, StreamAsset chunk
    without Begin (was a remote crash, confirmed on the old build), negative/oversized chunks, 64 MB asset cap;
    MpLevelHandler `IsSafeRemoteAssetPath()` (was a remote file write via `..`/absolute paths); Stream.cpp varints
    stop at the type width; all multi-byte packet values little-endian (s390x builds now speak the x86 wire).
    Checked: examples/hostile.rs (11 hostile handshakes, each kicked with the right reason, server stays up),
    `resserver --evil` against old/new client. All in DELIBERATELY INACCURATE BUGS.md.
  - (2026-12-23) Rust enet: `rawpeer` (hand-made handshake, then well-framed hostile commands from the connected
    address); test hostile_connected_peer; examples/rawfuzz.rs against the C++ server: 30k datagrams, RSS
    22.7 -> 22.8 MB, still serving (framing proven by a raw Auth being accepted).
  - Left: jj2net (JJ2 stack) fuzz of tcp/udp decoders + server-side limits once item 6 exists; MpLevelHandler
    in-game packets audit (most lengths there were already capped); per-IP limits in the C++ NetworkManager.
- [ ] 15. (user, 2026-12-23, permission given) Public test servers on s390x once good: JJ2+, Resurrection and hybrid
  (triple mode when the map suits all), all on their public lists, monitored for real unknown clients.
  - (2026-12-23) Live in ~/jazz-test/servers on s390x, started/restarted by `servers.sh check` (cron every 2 min
    and @reboot; tools/s390x/servers.sh), hourly `monitor.sh` -> servers/monitor.log (list presence, rss, joins,
    kicks, crashes). Firewall: 10052 tcp+udp, 7438 udp, saved with netfilter-persistent.
    - resurrection: the C++ dedicated server (today's hardened build), public on de4th.dev ("Jazz2 Extended test
      (s390x)", ServerAddressOverride = TEST-HOST:7438 so only IPv4 is advertised; v3.8.1 while the list's
      clients are 3.9.0). Battle/race/treasure playlist of multiplayer maps. Checked: real C++ client from the PC.
    - jj2: `jazz2-rs --host battle1,battle2,battle3,abattle1 --list` (Rust host, server-side hits, game end +
      cycle), public on list.jj2.plus, IPv6 listener on. Checked: real JJ2+ client + jj2client hunter from the PC.
  - 2026-12-23: web lists showed both JJ2 servers "silent" (no ping, no players): the UDP decoder dropped pings
    and queries with trailing bytes, which JJ2+ list probers and browsers always send. Fixed, plus the JJ2+
    extended query reply (05 idx 01: max score, team scores, player names, level; PROTOCOL.md 0x06) with a
    global cap of 40 query replies a second against amplification. Renamed at the user's request to normal
    looking names without the engine: "Carrot Cove |Battle", "Carrot Cove |Battle 2" (hybrid), "Carrot Cove
    All Modes" (Resurrection). Team scores are zero until the host keeps them (CTF).
  - Left: hybrid; host mode race/treasure/CTF rules; JJ2 client list browse.
  - Hybrid plan (2026-12-23): `resbridge` (Rust, std + miniz_oxide): the C++ Resurrection dedicated server stays the
    one authority; the bridge accepts JJ2 / JJ2+ clients with `jj2net::server` and opens one ordinary Resurrection
    client connection (`resnet::Client`) per JJ2 player, so the server simulates them like any other player (its
    anti-cheat, hit rules and scores apply; fair play without a second game). Translation:
    - JJ2 -> Res: state (x, y, facing) -> PlayerUpdate (31: VarU32 player, VarU64 ms, i32 x*512, i32 y*512,
      i16 sx*512, i16 sy*512, VarU32 flags 0x10 left | 0x20 visible); 07 shot -> PlayerChangeWeaponRequest (33:
      VarU32 player, u8 weapon) when needed + PlayerKeyPress (32: VarU32 player, VarU64 keys, bit = PlayerAction,
      Fire = 1<<5, Up = 1<<2) press then release; chat 12 (VarU32 len + text); LevelReady 11 (u8 flags), PlayerReady
      30 (u8 type, u8 team).
    - Res -> JJ2: CreateControllablePlayer 110 (VarU32 index, u8 type, VarI32 health, u8 flags, u8 team, VarI32 x,
      y, u8 carry-over ...), CreateRemoteActor 111 (VarU32 id, u8 flags, VarI32 x y z, VarU32 state, VarU32 len +
      metadata path, VarU32 anim, u16 rot, u16 half sx, sy, u8 renderer, u8 blend, lights), MarkRemoteActorAsPlayer
      116 (VarU32 id, u8 flags, VarU32 len + name, [u32 fur if 0x02], [u8 team if 0x04]), UpdateAllActors 114 (raw
      deflate: VarU32 now, VarU64 frames, VarU32 count<<1|resync, per actor VarU32 id, u8 flags, [0x01: i32 x y
      *512], [0x02: VarU32 anim, u16 rot, u16 sx, u16 sy, u8 renderer], [0x80: u8 n + n*(i16 x, i16 y, u8, u8, u16,
      u16)]), DestroyRemoteActor 113, PlayerTakeDamage 138 (VarU32 index, VarI32 health, i16 push), PlayerRespawn 132,
      ChatMessage 88, LoadLevel 80 -> JJ2 states of the other players (anim: the metadata's jj2 source of the
      AnimState, frames stepped by the bridge), 07 for bullets (Weapon/* actors), 0C/0E for damage and kills,
      chat, 0x16 level cycle.
    - Plain 1.24 clients only use port 10052, so the hybrid takes 10052 from the JJ2-only server when it goes up.
  - (2026-12-23) Built: `crates/resbridge` (bridge), `resnet::game` (in-game codec, raw-deflate UpdateAllActors,
    fuzzed), jj2net virtual players (`add_virtual`, `remove_virtual`, `send_virtual_states`, `virtual_chat`),
    `resnet/examples/resplayer.rs` (scripted Resurrection player). Warps and respawns are acknowledged
    (PlayerAckWarped) once the JJ2 player is there; C++ MpLevelHandler accepts a JJ2 client's own choice of start
    position (first update in a level, or the ack of a respawn: a multiplayer spawn point within 64 px;
    `IsNearMultiplayerSpawnPoint`, `PeerDescriptor::AwaitingRespawnAck`), nothing else. Checked in the rig (y1-y5):
    real JJ2+ client + jj2client hunter + resplayer in one Resurrection game: hits both ways decided by the server,
    respawns, roasts both ways (0E), Resurrection players shown to JJ2 as players. Left: Resurrection bullets
    shown to JJ2 clients (07), JJ2 aiming up, other game modes, the Rust Resurrection server (11c) to replace the
    C++ one behind the bridge.
- [ ] 9. Playbot multiplayer: several bot players in one session, local and online (memory: jj2-playtest-bot).
- [x] 16. (user, 2026-12-23) Web management as a secondary service on top of the base servers: `crates/jjadmin`
  (std only). Supervises instances from jjadmin.conf (dependencies: start needs first, stop dependents first;
  autostart + crash restart with backoff; logs; pid files so a restarted jjadmin stops leftovers). Web page:
  status, start/stop/restart, JJ2 settings form (validated, no cheat settings), args line + one config file
  for others, log tail, /api/status JSON. Password (salted iterated SHA-256), HttpOnly SameSite cookie, CSRF
  tokens, login lockout, size/time limits, 127.0.0.1 by default (no TLS: SSH tunnel). Checked end to end with
  curl: Rust JJ2 host + C++ Resurrection server + bridge (dependency start/stop), validation, takeover.
  Live control (user: "full monitoring and config without restarting ... map skipping, player list, kick
  bans", "detailed high level control", "player IPs and complex details"): servers get a stdin pipe and
  JJADMIN_STATUS; C++ server writes a status JSON every 2 s (players with address, ID, ping, jitter, loss,
  traffic, health, lives, position; level, mode, round state, limits, playlist, bans) and gained /ban,
  /unban, /bans; its stdin commands now run on the main thread. Rust JJ2 host: console commands (/info,
  /players, /next, /level, /set, /kick, /ban, /unban, /bans, /alert) and the same status file; jj2net
  bans by address. Web page: live panel with kick/ban/kill/level/mode/playlist/settings/console.
  jjadmin-console (user: "Cisco IOS like terminal ... hooks into the main service ... optionally ... its own
  ssh port"): IOS-style CLI over a Unix socket (exec/enable/config/config-server modes, ?, Tab,
  abbreviations, do, no, show running-config, monitor); --ssh-example prints an sshd Match block.
  Program/dir can only be changed in jjadmin.conf (else an admin login could run any program).
  Found and fixed while testing: kicking players who had hit each other crashed the C++ server (use after
  free: PlayerOnServer::_lastAttacker released inside the scene update; now released at end of frame).
  Deployed on s390x (all four servers under jjadmin). Console SSH port 2222 there: a second sshd
  (jjadmin-ssh.service) for user jjadmin only, ForceCommand console, no forwarding; main sshd untouched.
  Left:   structured form for Resurrection server JSON (the console's json command covers it for now);
  a restarted jjadmin adopts running servers by pid (their console returns after their next restart).
- [ ] 17. (user, 2026-12-23) Rust is the default version for operation: a Rust Resurrection game server
  (item 11c) so the Resurrection and hybrid public servers can run on Rust; C++ stays the reference.
  Confirmed by the user 2026-12-23. Plan and progress: RES-SERVER-RUST.md.
  2026-12-23: stage 1 (join, sync, movement, chat) done; battle started: hits, kills, respawn work
  between scripted clients. Not yet: actors other than players sent to clients, scoreboard, round flow.
  2026-12-24: packet-diff harness (tools/res-mirror.sh) shows battle mode a mirror of the C++: all
  actors remoted, scoreboard, round end, results, playlist and level change, empty-server timing.
  Later the same day: carry-over, spectate and race mode (laps, finishers, overtime, the track and
  the route generator) mirrored; race1/race2 tracks and results byte-identical to the C++.
  Then: join cooldown, treasure hunt, CTF, chat/admin commands, teams, bans, idle kick mirrored;
  command replies line for line, a solo run packet for packet. Four mirror bugs fixed (online game
  over at lives 0, late warp guard, death event order, creation order) and a C++ crash (empty
  Shuffle in a team mode start). Then the mode hooks (hurt time, sugar rush, treasure gems), the
  RPC path (pole, bridge sag), a server crash in Rust's bridge (two players), and the remaining
  player properties (modifier, coins, light, camera), the boss gate and rollback, boss
  activation, weather, music and level texts. Then co-op (checkpoints and joiners there, the
  level change that Rust used to drop, FadeOut, WarpIn, end of episode), script blasts between
  players, and jjadmin operation (full status file, enet link stats, stdin console): co-op mirrors
  rs11/rs12 same. Next: hybrid check, deploy with a soak.
  Done (user, 2026-12-24): pickup regeneration. JJ2+ only regenerates Generator events (its
  generator logic read from plus.dll: the delay param in seconds, a 35 tick sparkle, FastAmmo/
  FastPowerupRespawn cap ammo (events 33-40) and weapon power-ups at 350 ticks = 5 s); objects
  never deactivate online, so a plain pickup stays taken. Resurrection's generators already
  matched (battle1: 20 s, checked). Added server settings, JJ2+ by default: FastAmmoRespawn,
  FastPowerupRespawn, and PickupRespawnSecs (0 = JJ2+; N brings plain pickups back after N s in
  competitive modes, not within 128 px of a player, not gems in treasure hunts; for maps without
  generators such as JJ1 conversions). Both trees, byte-identical in a scripted run (rs10).
- [ ] 18. (user, 2026-12-23) Hard security and durability checks of jjadmin (web, control socket, console
  over SSH: auth, lockout, CSRF, oversized/slow input, malformed JSON, path tricks, fd/memory exhaustion),
  then run real exploit attempts against the deployed s390x servers (Resurrection, JJ2, hybrid, bridge,
  jjadmin) from the PC: malformed packets, floods within reason, handshake abuse, asset-stream tricks.
  Own servers only; nothing that harms the host or third parties. Fix what is found in both trees.
  2026-12-25, jjadmin half done (local attack runs, all pass): fixed slow-input slot hogging (20 s per
  request), logout form missing its CSRF token (logout always 403), unbounded failed-login table,
  terminal escapes from server logs/chat in jjadmin-console, cheats via args (/cheats) or
  AllowCheats (jset, web file editor), web/console args writing outside the server dir. Left as is:
  16-connection cap can still be filled by one client (127.0.0.1-only service); console auth
  failures share one lockout. Open: deploy, sshd console check and exploit runs on s390x (down
  since 2026-12-24 03:55).
- [ ] 19. (user, 2026-12-23; after item 17) Playbot server/client matrix: a playbot mode that runs the same
  scripted session on each server/client pair (C++ and Rust Resurrection servers, hybrid; Resurrection,
  JJ2+ and bridged JJ2 clients) and compares what each side sees (positions, hits, kills, scores).
  User 2026-12-24: once every Rust server feature is in, deep-test all 4 servers (JJ2+, C++ Res,
  Rust Res, hybrid), the clients, both protocols and the bridge with it.
  Started 2026-12-24: tools/netmatrix.sh runs a short battle on each server with the clients it
  takes (res-cpp, res-rs: 2 resplayers; jj2-rs: Rust game client + jj2client; hybrid-cpp/-rs:
  resplayer + Rust game client + jj2client through resbridge). Every client writes a netlog
  (resplayer RESPLAYER_NETLOG, jj2client --netlog, jazz2-rs JAZZ2_NETLOG); netmatrix-check.py
  checks presence, where A sees B against B's own track (speed and respawn aware), hits, kills
  told to each client, early leaves and server crashes. The Rust game clients play moves from the
  playbot's model (playbot --net-input). Next: real JJ2+ (Wine) as server and client, more modes
  (CTF, race, treasure), longer and more players, s390x servers once reachable.
  Found and fixed with it (2026-12-24): a bridged JJ2 player that ran before its server spawn
  came, respawned at its own start, or ignored a round-start warp stayed out of step for good
  (the server refused every later update as a teleport; Resurrection players saw it frozen).
  The bridge now reports the start it appeared at, acks at the target when a warp isn't followed
  and catches the server's copy up in 500 px steps; both servers accept a warp-to-start acked at
  another start; the Rust server lacked C++'s _justWarped (set on ack, skips one teleport check)
  and the spectator skip. jj2client --hunt now runs (--speed) instead of teleporting, starts at
  a start (--pos) and respawns there. Matrix run 7: all five scenarios ok.
  Open: does JJ2's game start (0x13) send real JJ2+ clients back to a start? Then the bridge
  could make them follow round starts instead of catching the server's copy up.
  Found on the way (2026-12-24):
  - The C++ hybrid on s390x crashed (SIGSEGV) when a bridged probe left right after its spawn: the
    server thread ran OnPeerDisconnected's player part during a frame. Moved to the main thread
    (InvokeAsync); 100 join-and-leave probes pass. Deploy pending (s390x unreachable since ~03:55).
  - Our JJ2 host (dedicated, no player of its own) sent a lone plain client nothing on UDP, so our
    client timed out after 10 s (JJ2+ clients get 0x09 pings). A real 1.24 client alone did drop
    after 10 s even with an empty 0x02 once a second. A capture of the real 1.24 server with one
    client shows 0x02 with only the 00 CC record about 15 times a second, sent first to the port
    the client announced. Ours now does the same (every 70 ms without other states, to the
    announced port until UDP binds); a lone 1.24 client stays (matrix v124-alone).
  - Real-client scenarios in the matrix (Wine, private namespace): plus-on-jj2rs, plus-on-hybrid,
    plus-server, v124-alone. The Rust JJ2 host and the bridge decide hits on a real JJ2+ client
    and every client is told the same kills. Plain 1.24 can't share a namespace with a host on
    port 10052 (it binds that UDP port too), so v124-alone runs through jj2capture.sh.
  - MODE=battle|ctf|race|treasure runs the matrix in that mode (map, Res playlist, JJ2 host mode,
    real JJ2+ server flag, playbot moves). Found with it: the bridge told JJ2 clients "Battle"
    whatever the game ran (now follows LevelSetProperty GameMode); the bridge paused a player's
    updates while waiting for an ack after any server move, so after a bump (race start: all on
    one spot) the server's copy stayed where others bumped it again and again (updates now go on;
    the server drops them only after a real warp); a server move waited 1.5 s for a JJ2 player
    that can't be moved (now 100 ms, then ack at the target and catch up); in CTF the server
    spawns at the team base, the JJ2 client elsewhere, and each rejected update's correction
    pushed the ack deadline out, so it never caught up (the first deadline now stays).
  - Race on a real JJ2+ server (done 2026-12-24): not a format. The 30 s race pregame sends junk
    x/y for everyone until the "GO!" chat (PROTOCOL.md "Race pregame"). jj2client and the game
    client's netlog skip it; race runs with plus-server need SECONDS >= 60. The matrix used -ctf for
    the real JJ2+ server, which started single player; the switch is -capture. Both reruns pass, so
    all 33 scenario/mode pairs pass.
  - jazz2-rs --res-server: JAZZ2_RES_DEBUG=1 logs bumps, warps and dropped updates per player.
  - jazz2-rs --host: JAZZ2_HOST_DEBUG=1 prints the clients, their states, the puppets and their
    boxes once a second, and every shot.
