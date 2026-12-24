# JJ2 1.24 network protocol (and JJ2+ notes)

Working reference for the server stage (`SERVER-TODO.md`). Sources:
- **[D]** our decompile `jazz2-re/decompiled/Jazz2.decomp.clean.c` of the 1.24 `Jazz2.exe`, plus constants read from the exe.
- **[W]** Jazz2Online wiki pages "TCP Protocol" and "UDP Protocol" (written against 1.23, with parts marked unverified there), and the J2O
  article "jazz 2 udp checksum algorithm".
- **[C]** confirmed from captures of the real games (item 2; `tools/jj2capture.sh`, set `~/.cache/jazz4sdl/captures/set1`).

Anything without a tag is a guess. Byte order is little-endian throughout (x86).

## Captures: what is confirmed [C]
Set1 = Battle1, one client moving, shooting and chatting, all four pairings of plain 1.24 / JJ2+ 6.6d.
- The UDP checksum (as documented below) is right on every one of more than 7000 datagrams.
- 1.24 ↔ 1.24 matches this document exactly: 0x0F → 0x10 (26 bytes, no tail) → 0x0E → 0x12 → 0x13, then 0x1A → 0x18;
  chat `len 1B socket 20 text`; event packets 07 with records straight after the seq byte.
- **A JJ2+ server talks plain 1.24 to a plain client.** 0x10 still carries the 23-byte JJ2+ tail (1.24 ignores it).
  Events use plain records; server chat uses JJ2+ colour codes (`§1|...`); state records are 11 bytes (who + 10).
- **A JJ2+ client on a plain 1.24 server** sends its JJ2+ hellos (TCP 0x3F, UDP 0x09), which are ignored, then plays
  in plain format (16-byte 0x01). In set1 the 1.24 server dropped it with reason 9 (timeout) after 30 s while UDP
  still flowed; still open.
- **JJ2+ ↔ JJ2+** (the extended format, item 3):
  - TCP long form: `[00][u16 length of what follows these 3 bytes][id]…` (seen for chat:
    `00 0800 1b 01 00 "hello"`; the separator is 00 instead of 20).
  - TCP 0x3F hello both ways right after 0x10 (c2s `20 03 06 00 06 00`, s2c `06 00 06 00 00 00 00 80 07`; contains
    6.6 = the JJ2+ version).
  - 0x0E and 0x12 player records are longer (the fur/extra layout differs).
  - Extra server TCP ids after 0x13 / 0x1A: 41, 44, 45, 49, 4A, 4C, 51, 52, 55, 5B.
  - UDP 0x09: right after 0x10 the client sends `09 00` and then `09 01 <4 bytes>`; the 4 bytes are bytes 4-7 of
    the 0x10 tail, which looks like it binds the UDP address to the TCP session. Every second the server sends
    `09 seq 00 token:u32` and the client echoes the token (latency).
  - Event packets 07/08 have a u32 after the seq byte (3, 0x10, ...), then the records.
  - State records are one byte longer: client 11 (17-byte 0x01), server 12 (18-byte 0x02); the extra byte comes first.
- Plain 1.24 client state record, 10 bytes: `[0] ?` `[1] flags` `x:u16` (bit 15 facing right) `y:u16` (bit 15 flag)
  `anim` (7 bits + flag) `frame` (6 bits + 2 bits) `vx:i8` `vy:i8`. Example standing: `00 00 20 84 12 0a 3d 00 00 00` =
  x 1056 facing right, y 2578, anim 61.
- Event 07 (shot), 8 bytes: `07 id:u16 (player << 10 | bullet counter) flags (weapon low 5 bits, 0x20 right) x:u16 y:u16`,
  e.g. `07 0104 20 4a05 9a0a` = player 1 bullet 1, blaster right, at (1354, 2714).
- Our `jj2net` client (plain 1.24) joins both the real 1.24 server and the JJ2+ server; both show it by name
  next to the host and announce "Bot left the game" when it leaves (captures r1-r3).
- Host shots and hits (JJ2+ host, plain client watching; capture h4/g4): the host's shots come as event 07
  (`0000 20 e009 cb0f` = player 0 bullet 0, blaster right, at 2528,4043). A hit on a player comes as event 0C
  `obj:u16 b flags`: obj 0x8000+ = a player's bullet; b = victim (low 5 bits) | its health now << 5 (`0080 81 03`
  = player 1 hit, 4 hearts left). State flags byte: bit 1 while shooting, bit 3 in the air. Our game applies 0C to
  its own player (online.rs `hit`).
- Default keys in these installs: Ctrl = jump, Space = fire. Plain 1.24 under Wine takes no movement or fire keys
  without a window manager (DirectInput), only typed chat; JJ2+ takes them. 1.24 host-side tests use a
  virtual gamepad instead: tools/vpad.py (uinput; Wine's SDL bus). Capture p3: the 1.24 host ran, shot (event 07
  `0000 20 d809 ca0f`) and hit our game's player (0C `0080 81 07`), the same layouts as JJ2+.
- Strategy: a client that speaks plain 1.24 can join both 1.24 and JJ2+ servers (JJ2+ servers fall back), and a server
  that speaks plain 1.24 takes both kinds of client. The JJ2+ extensions come on top (item 3).

## Ports and timing [D]
| what | value |
|---|---|
| game server, TCP + UDP | 10052 (exe 0x4c95ec) |
| list server queries (game client) | 10053 |
| ListMyServer (servers announce themselves) | 10054 (other list ports per [W]: 10055 status, 10056 ServerNet, 10057 ASCII list) |
| client drops the server after silence | 10000 ms (exe 0x4c95f4) |
| version string | `"1.24  "`; the 4 bytes on the wire are `"24  "` (1.23 sends `"21  "`) [D][W] |
| most clients per server | 15 UDP connection slots (index 1..15; slot 0 is the host) [D] |

## Two channels
- **TCP**: reliable lobby and control packets: join, level, player list, chat, downloads, kick.
- **UDP**: player positions every tick, game events, and connectionless server-list ping/query/password.

### TCP framing [D][W]
`[u8 length (whole packet, header included)][u8 id][payload]`. There is no checksum. Most ids are 0x0D..0x1B.

### UDP framing [D][W]
`[u8 a][u8 b][u8 id][u8 seq or arg][payload]`. The packet is shorter than 4 bytes = dropped.
- **Checksum** over bytes 2..end: `a = 1; b = 1; for each byte: a += byte; b += a;`, then each is reduced mod 251. The exe
  (`Net_sub_483220(0x101, ...)`) reduces in blocks of up to 0x16AA bytes, which gives the same result. Byte 0 = a, byte 1 = b.
  A bad checksum means the packet is dropped. The [W] examples check out: `63 E9 0A 03 73 65 78` (the password "sex").
- **Sequence** (byte 3 on "private" packets, types 1/2/7/8): a per-connection u8 counter, incremented on every send
  (`Client_SendPrivatePacket` / `Server_SendPrivatePacket`). The receiver only counts lost or out-of-order packets for stats
  and processes everything. There are no acks and no resends on UDP.
- The server matches a UDP packet to a client by its source address (the sockaddr's first 14 bytes); the client's UDP port
  comes from the TCP join (0x0F).

## Join sequence [D][W]
1. Client: TCP connect to port 10052, send **0x0F join request**.
2. Server: **0x10 server details** (your socket id, level file, CRCs, mode). The client checks the level and tileset CRCs and
   downloads the files when needed (0x15 → 0x14).
3. Client: **0x0E joining details** (its local players).
4. Server: **0x12 player list** to the joiner, and **0x11 join notification** to everyone else ("st_SC_JOINPLAYERS should
   not be sent to the joining client!" is a fatal handshake error in the client).
5. Server: **0x17 player state sync**, then **0x13 game start** (the client switches from the loading screen to the level;
   client state 4 → 5).
6. Meanwhile the client sends UDP **0x05** to the server every 1 s until the server sees it (`Client_SendJoin` /
   `Client_SendJoin2`). This opens NAT and tells the server the UDP source address.
7. In game: UDP 0x01 / 0x02 positions, 0x08 / 0x07 events; TCP chat (0x1B), level cycle (0x16), events sync (0x18).

## TCP packets
| id | dir | layout | src |
|---|---|---|---|
| 0x0D | S→C | `08 0D reason socket ver[4]`. reason: 1 full, 2 version, 3 ?, 4 handshake error, 5 shareware, 6 download error, 7 connection lost, 8 winsock, 9 timeout, 0A server stopped, 0B kicked, 0C banned. When `socket` is someone else's, the client prints "%s was kicked off" / "was BANNED" for that player and keeps playing. | D W |
| 0x0E | C→S | `len 0E n` + n × `{playerId, teamChar, fur[4], name\0}` | W |
| 0x0F | C→S | `09 0F udpPort:u16 ver[4] nLocal` (udpPort = the client's local UDP port; 0 = no UDP, as for list scripts) | D W |
| 0x10 | S→C | `len 10 socket nLocal nameLen name[nameLen] levelCrc:u32 tilesetCrc:u32 mode maxScore` + a JJ2+ tail (see JJ2+) | W (client handler `Client_sub_484750`) |
| 0x11 | S→C | `len 11 socket n` + n player records (as in 0x0E) | D W |
| 0x12 | S→C | `len 12 n` + n × `{socket, playerId, teamChar, fur[4], name\0}`; may be split over several packets | D W |
| 0x13 | S→C | `02 13` game start | D W |
| 0x14 | S→C | file data. First: `len 14 part:u16 parts:u16 nameLen name`; then `len 14 part:u16 data` | W unverified, `Client_DownloadFile` |
| 0x15 | C→S | `len 15 nameLen name` download request | W unverified |
| 0x16 | S→C | `len 16 levelCrc:u32 tilesetCrc:u32 nameLen name` level cycle (client exit reason 6) | D W |
| 0x17 | S→C | `len 17 player a:u32 b:u32 c:u8 d:u32 e:u32`. Sets the player's two u32 state fields, a count (the same field event 0x16 sets), and the two global values that event 0x1E also carries (CTF team scores?). Called "end of level" in [W]; really a state sync sent on join | D |
| 0x18 | S→C | `len 18 ?:u8 counter:u16 bits[≤32]` generator/trigger states, one bit each (client state 5 only, `Client_sub_484370`) | D W |
| 0x19 | S→C | `02 19` server stopped (reason 10, exit reason 8) | D W |
| 0x1A | C→S | `02 1A` ask for an events update (unverified) | W |
| 0x1B | both | `len 1B fromSocketAndTeam 20 text` (socket = low nibble, team = high nibble) | D W |

teamChar: char = bits 0-1 (0 Jazz, 1 Spaz, 2 Bird, 3 Lori/Frog), team = bit 4 (0 blue, 1 red) [W].
Game modes (0x10 `mode`; low bits of the pong flags): 0 single, 1 coop, 2 battle, 3 race, 4 treasure, 5 CTF [W].

## UDP packets
| id | dir | layout | src |
|---|---|---|---|
| 0x01 | C→S | player states: `a b 01 seq mask ticks` + one 10-byte record per local player in game (mask = bit per local player). Sent every `0x5adc60` ms × 4 normally, ×1 when a player moves fast (\|speed\| > 0x8000) | D |
| 0x02 | S→C | player states: `a b 02 seq n ticks` + n × 11-byte record (the 10-byte client record with the player index first). If the first 2 bytes after the header are `00 CC`, the client resets all remote players first (a level start marker) and the records follow | D |
| 0x03 | C→S | ping: `a b 03 idx time:u32 ver[4]`. JJ2+ list probers add 3 bytes; JJ2+ 6.6 answers with a plain pong (2026-12-23) | D W C |
| 0x04 | S→C | pong: `a b 04 idx time:u32 flags`. time = the ping's time minus the server's handling delay, so the client gets the round trip. flags = mode (low 4 bits) \| 0x20 passworded \| 0x40 version differs (or the ping is shorter than 9 bytes) \| 0x80 always | D |
| 0x05 | C→S | query `a b 05 idx`; also the join hello (`idx` 0). JJ2+ clients and list probers send `05 idx 01` and get the extended reply (other trailing bytes: plain reply). JJ2+ ignores `idx` and answers 0 | D W C |
| 0x06 | S→C | query reply. Seen from the 1.24 host (captures p3, g1): `a b 06 idx t:u32 ver[4] players ? mode max nameLen name flags`, e.g. `00 06000000 "24  " 01 01 02 10 07 "unknown" 80`; t grows between captures (uptime-like, 6 and 2), `?` was 1, max 0x10, flags 0x80 / 0xA0 (0x20 = passworded, as in the pong). The host answers the join hello (0x05 idx 0) with it too | C W | JJ2+ 6.6, captured 2026-12-23: plain tail after the name is `00 00 21`; the extended reply (to `05 idx 01`) has after the name `00 00 maxScore score[4]`, then per player `name 00 team socket` (`?` = player count here), then the level file name and one byte that changes with packet length (unset memory). The web lists (list.digiex.net live.json) take ping, players, scores and level from it; a server that answers neither is shown "silent" with no ping.
| 0x07 | S→C | game events (below), `a b 07 seq records…` | D |
| 0x08 | C→S | game events (below), `a b 08 seq records…` | D |
| 0x09 | S→C | ignored by the client | D |
| 0x0A | C→S | password `a b 0A len text` (len 1..14; compared case-insensitively) | D W |
| 0x0B | S→C | password reply `a b 0B ok`; ok 1 → the client continues, 0 → refused. A server without a password always answers 1 | D W |

### Player-state record (types 1/2) [D, offsets to be confirmed from captures]
The server record is 11 bytes: `who` then the client's 10 bytes.
- `who`: player index in the low 5 bits, 3 state bits in the high bits (the same field events 0x0C/0x0F set).
- 1 byte of flags (bit 6, bit 7) and a byte the player struct stores at +0x598.
- `x:u16` in pixels (bit 15 = facing right), `y:u16` in pixels (bit 15 = a player flag).
- `anim`: a 7-bit offset into the character's animation set (bit 7 = a flag).
- `frame`: 6 bits (top 2 bits = a 2-bit state).
- `xspeed:i8`, `yspeed:i8` in units of 1/4 pixel (×0x4000 fixed point).

The receiver moves the shown position 1/8 of the way to the received one each tick.

### Game event records (types 7/8) [D]
Event packets hold records back to back from byte 4, up to 250 bytes per packet. A record's first byte has the event type in
its low 6 bits. Its size (type byte included) is fixed per type (table `0x4f2398`, set in `Net_sub_4809c0`):

| type | size | meaning (client handler `Client_HandleGamePacket`) |
|---|---|---|
| 01 | 4 | `obj:u16 b`: player (low 5 bits) picks up an object; bits 5-6 give the amount (1, -1, -101) |
| 02 | 4 | unused (no handler on either side) |
| 03 | 2 | unused |
| 04 | 3 | unused |
| 05 | 2 | unused |
| 06 | 2 | unused |
| 07 | 8 | shot: `u16` with the player in bits 10-14 (low 10 bits = bullet net id), `b` = weapon (low 5 bits) \| 0x20 direction \| 0x40 ? \| 0x80 powered up, then 3 more bytes; spawns the bullet |
| 08 | 13 | unused |
| 09 | 2 | `b`: player (low 5 bits), character (bits 5-6: 0 Jazz, 1 Spaz, 2 Lori) — morph |
| 0A | 3 | `player value`: sets a per-player byte (+0x42 in the player struct; health?) |
| 0B | 5 | `obj:u16 player value`: object state 10 + that per-player byte |
| 0C | 5 | `obj:u16 b flags`: player (low 5 bits of b) touches obj; obj ≥ 0x8000 = a player's bullet; flags bit 1 clears the byte above, bit 0 sets the object to state 10 |
| 0D | 2 | player (low 5 bits): a 350-tick countdown step, with sound 0x9b when it runs out |
| 0E | 5 | `victim valueV attacker valueA`: hit/kill; sets the per-player kill state, 70 ticks invulnerable; prints via `NetGame_fn_4833f0` |
| 0F | 3 | `b obj`: player (low 5 bits) touches player bullet `obj + 0x8000`; the high 3 bits go to the state field |
| 10 | 3 | unused |
| 11 | 3 | `obj:u16`: free object |
| 12 | 3 | `obj:u16`: object state 3, +0x3e = 0xff |
| 13 | 3 | `obj:u16`: break object, state 10 |
| 14 | 3 | `obj:u16`: break and free object |
| 15 | 4 | `obj:u16 ?`: object becomes an inactive placeholder |
| 16 | 5 | `obj:u16 player count`: as 0x15 and sets the player's count field |
| 17 | 3 | `obj:u16`: object state 10 |
| 18 | 4 | `obj:u16 player`: player touches obj, state 10 |
| 19 | 5 | `obj:u16 target:u16`: object gets a target (a player bullet id or an object) |
| 1A | 4 | `obj:u16 bits`: OR bits into object field +0x64 |
| 1B | 10 | `u32` (player = low 5 bits, rng seed = bits 5-15, net-id base = bits 16-25, count = bits 26-30), `x:u16 y:u16 dir`: drops `count` gems/coins with the shared RNG |
| 1C | 11 | `obj:u16 u16(player, seed) u16(base, count) x:u16 y:u16 ?`: bursts an object into pieces (sound 0x69) |
| 1D | 4 | `obj:u16 b`: CTF flag state (bits 5-6: 0 at base, 1 dropped, 2 carried by player low 5 bits) |
| 1E | 5 | `blueFlag redFlag scoreBlue scoreRed`: CTF state, flag bytes = carrier (low 5 bits) \| 0x20 carried; prints score messages |
| 1F | 3 | C→S: `player count`, sets the player's count field (the same one 0x16 / 0x17 set) |
| 20 | 7 | `obj:u16 x:u16 y:u16`: create or move a networked pickup |

Server side (`NetActionCheck_481400`, for UDP 0x08 from a known client) [D]:
- Applies 01, 07, 09, 0F, 11-19, 1D, 1F the same way the client does. For 0F it rewrites the state bits from its own copy
  of the player.
- Relays the record unchanged (0F with the server's state bits) to every other client in game (state 5), but only for
  01, 0F, 11-19 and only when the object id was found. 07 (shots), 09 (morph), 1D and 1F are applied but not relayed here;
  the server sends its own records for those.
- 0A, 0B, 0C, 1B, 1C from a client are ignored (server-only events).
- Any other type stops reading the packet (the rest is dropped).
- The server trusts these records: pickups, hits and kills are taken as the client reports them. This needs checks in our
  server (fair play, hardening), but the wire format must stay as it is.

Object net ids [D, `Object_sub_480ae0`]: level objects get `(y>>5)*levelWidth + x*1024 + …` & 0x7fff; objects created at run
time get 0x8000 + a running 10-bit counter; a player's bullets get `(player + 32) * 1024 + counter`. The table `*0x5f390c`
maps a local object slot to its net id.

## JJ2+ extensions (stage 3)
Known so far only from [W]:
- 0x10 server details: after `maxScore`, JJ2+ servers append about 29 bytes: 16 bytes of a level-unique checksum, 4 bytes,
  a 5-byte JJ2+ version, and the music file CRC (u32).
- 0x12 looks different to JJ2+ clients.
- A "plus details" packet exists. A client that joins with the name "§|" (a GIP/list script) gets only the player list and
  that packet.
- The rest (JJ2+ own ids, AngelScript `jjSendPacket` / `onReceive`, server settings, anti-cheat checks) is to be read from
  `plus.dll` and captures against the real JJ2+ 6.6d under Wine.

### JJ2+ server ↔ JJ2+ client handshake (captures c2, c3; replayed by `jj2net::server`, s6/s7: the real client plays)
- 0x10 tail (23 bytes): `nonce[8] 06 00 06 00 01 musicCrc:u32 00 00 00 00 00 01`. The nonce differs per server
  session; the client sends its first 4 bytes back in 0x1A and its last 4 in UDP 0x09 (`[n] nonce[4..8]`) to bind
  its UDP address. Plain 1.24 clients get the tail too and ignore it.
- Client 0x3F `20 03 06 00 06 00`; server 0x3F `06 00 06 00 00 00 00 00 80 07`.
- JJ2+ 0x0E entry: `id teamChar x fur[4] ext[6] name\0` (x and ext unknown; the c2 client sent `01` and
  `11 01 0a 0d 00 00`). JJ2+ 0x12 entry: `socket id teamChar x fur[4] ext[6] 00 name\0`. Duplicate names get a
  digit appended by the server ("Player 1" → "Player 12").
- After the player list: 0x5B `00 00`, 0x13, 0x49 `00 ff ff 01 1a 00` (byte 4 differed between sessions), 0x51.
- The client's 0x1A (4 nonce bytes) is answered with 0x44 `00 20 00 03 00 00 00 01 00 00 00 00 02 03 00 00 00`,
  0x4C (18 bytes, byte 9 = 1), 0x41 `00 20 00 00 00 00`, 0x52 `00`, 0x55 `20 03 58 02`, 0x45 `01 80fc0a00 80fc0a00`,
  0x4A `02 00 maxScore 00 00 00 03`, then 0x18 parts (generator states) ending with 0x18 `00`. Without these the
  client stays on "Waiting for server data...".
- UDP: the client repeats `09 [n]` until the server's UDP reaches it; the server sends `09 seq 00 rand[4]` every
  second and the client echoes `09 seq' 00 rand[4]` (latency). The server's UDP seq is one counter per client for
  states, events and these pings. JJ2+ ↔ JJ2+ states carry one more byte per player (after `who`; 0 for the host);
  server event packets carry u32 3 after the seq, the client's carry 0x10.

### Hits and kills are decided by the server (captures k1-k3, real JJ2+ 6.6d host, 2026-12-23)
Probe: a real JJ2+ client stands still; our `jj2client --hunt --gap 32` stands next to it and sends shot events
(07) only. The victim's client never reports anything (no 0F): the server spawns the bullet from the 07 record
in its own game, checks it against the players' relayed positions and the level, and tells everyone:
- 0C `bulletId:u16 victim|health<<5 03` for each hit (bullet id = (shooter + 32) << 10 | counter). Blaster: 1
  damage; health 5 → 4 → 3 → 2 → 1; at most one hit per 4 s (invulnerable after a hit).
- The killing hit: 0E `victim 00 attacker roasts` (the attacker's new roast count) right before the 0C with
  health 0. The victim respawns with 5; the next hit came about 7 s later.
- On join the server sends 0E `p 00 ff 00` for every player (roasts 0, no attacker).
- It relays the 07 to the other clients itself (JJ2+ clients get the Plus form).
So a JJ2 server has to run the game: bullets with level collision and weapon ranges (a blaster shot from 125 px
away missed), players' hitboxes at their relayed positions, health, invulnerability, roasts, respawn.

### End of a game and level cycle (capture k4, real JJ2+ 6.6d host, battle to 10, 2026-12-23)
At the winning roast (0E `victim 00 attacker 0a`), in this order: JJ2+ chat "X is on a RAMPAGE!" (cosmetic),
JJ2+ 0x4D `01 09 000000`, the 0E, chat (socket 0) "X wins the game", JJ2+ 0x47 `00000000`, the player list
again (0x12) and a player sync. 4.3 s later: JJ2+ 0x45, then 0x16 level cycle `levelCrc tilesetCrc name\0`
(battle2.j2l: 96b65f66 / df6ad8c5) to every client. A JJ2+ client answers with its update request (0x1A) and
gets the same reply as on join (0x44 ... 0x4A, then 0x18). Our host (`jazz2-rs --host a,b,c`) sends the chat,
then after 4.3 s the cycle and 0E `p 00 ff 00` resets; the real JJ2+ client loads the next level and plays on
(captures h8). Plain clients take the same 0x16.

## Public JJ2 lists (TCP 10054; j2lsnek, the list server the mirrors run)
The game server connects and sends 42 bytes: port u16 LE, name 30 bytes, 3 unused, players, max players, flags
(bit 0 private, bits 1-5 list mode 1 battle 2 treasure 3 ctf 4 race 5 coop ..., bit 7 JJ2+ only), version
"24  ". No answer on success; errors are "/!\ GURU MEDITATION /!\ text" and a close (more than 2 servers per
address, relisting too fast). Updates are 2 bytes: [0 players] [1 mode] [3 max] [4 private] [5 plus only]
([2 name32] for the name). The list sends a lone 0 after 32 s of silence; a closed connection delists. Mirrors
share listings, so one registration is enough. Client side: 10057 ASCII list (one line per server), 10053
binary list (`07 'LIST' 01 01`, then per server len, IPv4 reversed, port LE, name). `jj2net::listserver`;
checked live 2026-12-23: the s390x server shows on list.jj2.plus.

## Open questions
- Byte 0 of the state record, the 0x06 query reply layout, the 0x17 fields (need captures with scores and a second
  player who moves).
- Why the 1.24 server dropped the JJ2+ client (set1 v124-plus, reason 9).
- Captures still to make: death and respawn, level cycle (0x16), CTF, download (0x14/0x15), password (0x0A/0x0B),
  kick and ban.
- Which byte in event 07 (shot) holds what (bytes 4-7 go to `Obj_fn_427bb0` through the stack).
- Where the server makes its own 07/09/0E/1B/1C/1E records (the `NetActionCheck_480cb0` / `_480f50` / `_4812c0` senders).
- The 0x10 JJ2+ tail and the 0x12 JJ2+ variant.
- Whether 1.24 clients and JJ2+ clients can share a server unchanged ("both" servers, see the map compatibility memory).

### Race pregame (real JJ2+ 6.6d server, 2026-12-24)
JJ2+ race servers start every level with a 30 s pregame (track preview). During it the 0x02 records carry
junk x/y for every player, plain and JJ2+ alike: small values such as (0,0), (1,0), (0,5), (46,22) while
the sender stands at (320,600). Nothing in the record marks it (flags bit 0 is set in battle too; the
top 3 `who` bits are health). Plain clients only learn of it from chat: on join
`§1|Game is currently STARTED during |||Pregame`, then a countdown and `§1|GO!`; from then on the
records hold real positions. The real JJ2+ client draws the others where the junk puts them (names at
the screen edge), and so does our game client. jj2client and the game client's netlog skip sightings
between the two chat lines. Captures: ~/.cache/jazz4sdl/captures/plus-race-states-2026-12-24.jsonl
(moving sender), plus-race-pregame-2026-12-24.jsonl (standing senders, 65 s, through GO).

