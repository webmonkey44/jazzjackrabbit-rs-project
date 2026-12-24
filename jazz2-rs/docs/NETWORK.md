Networking in Jazz2 Resurrection Extended
=========================================

This document describes the multiplayer code of both trees: what each part
does, the interfaces between the parts, and how the hybrid bridge lets JJ2
and Resurrection players share one game. Byte layouts of the JJ2 protocol are
in PROTOCOL.md; this file only repeats what is needed to follow the design.

Trees:

  C++   jj2/jazz2-resurrection-extended   (Sources/Jazz2/Multiplayer, Main.cpp)
  Rust  jj2/jazz2-extended-rs             (crates/enet, resnet, jj2net, resbridge)


1. Two protocols
----------------

The game speaks two unrelated protocols.

JJ2 1.24 / JJ2+
  The original game's protocol. TCP for joining, chat and reliable events;
  UDP for player state. Port 10052. JJ2+ servers accept plain 1.24 clients
  and add their own packets on top. The Rust tree implements both ends in
  crates/jj2net. The C++ tree does not have it yet (see section 8).

Resurrection
  Jazz2 Resurrection's own protocol over ENet (reliable channel 0,
  unreliable channel 1). Default port 7438. The C++ tree has the full game
  (client, server, game modes). The Rust tree has the transport, the
  handshake and an in-game packet codec (crates/enet, crates/resnet), enough
  for tools and the bridge, but not a playable client or server yet.

Since 2026-12-23 both trees speak the Resurrection protocol version 3.9.0,
the version of the official 3.9.0 release. Official clients and servers can
therefore join ours and the other way round.


2. Resurrection protocol 3.9.0
------------------------------

Every ENet packet is one type byte followed by the payload. Payloads use the
C++ MemoryStream encoding: LEB128 for variable unsigned integers, zigzag plus
LEB128 for signed ones, fixed-size values little-endian. Little-endian is
enforced on every CPU, so the big-endian s390x build talks to x86 builds.

The connection handshake:

  connect data   0xDEA00000 | multiplayer protocol number
  client Auth    "J2R ", VarU64 version, uuid[16], password, name, device id,
                 user id, fur colour
  server         checks  min <= version <= max, name, ban list, password
  AuthResponse   u8 flags, server id[14], u16 port,
                 and when flags & 0x01: VarU64 min, VarU64 max

Versions are packed as major << 48 | minor << 32 | patch. The range is new in
3.9.0. A 3.8.x server sends no range, and a 3.9.0 client then disconnects by
itself with IncompatibleVersion, because a 3.8.0 server let in any 3.8.x
client while speaking only the 3.8.0 wire.

The server's range comes from NCINE_PROTOCOL_VERSION_MIN/_MAX in
Sources/Main.h (Rust: resnet::PROTOCOL_VERSION_MIN/_MAX). Both default to the
version itself. Widen them only if the older wire is still understood.

The same range is announced in two more places so clients can grey out
servers they cannot join:

  LAN discovery reply   ..., u16 WebSocket port (0 if none), [u8 ws flags],
                        VarU64 min, VarU64 max
  public list JSON      "v": version, "vmin": min, "vmax": max

Other 3.9.0 wire changes, all handled in both trees:

  PlaySfx (85)     a u8 SfxFlags after the actor id (Exclusive, Looping).
                   We send 0 and play every sound once.
  StopSfx (94)     new; stops an Exclusive sound. Ignored here.
  remoted lights   bit 15 of the near radius marks a ring light, followed
                   by a u16 ring radius. We read and skip it; our encoder
                   caps the near radius at 32767 so it never sets the bit.
  118              renamed SyncMinimapTrack upstream, same layout.

Levels are streamed in upstream's new level format (version 1), which
3.9.0 clients require. It differs from our cache layout in two places: a
u16 version after the file type, and an author string after the display
name. Multiplayer/LevelWire.cpp (Rust: resnet::level_wire) converts at the
network edge only:

  server   converts its cached level when the level starts and announces
           the size and CRC of the converted bytes
  client   stores the download exactly as received, so the CRC matches on
           the next visit, and converts it back when the level loads

Coming in, the X-ray and blur-behind layer renderers become default
layers, and levels with embedded tile sets are refused. Data after the
compressed body (MLLE weapons, original JJ2 data) passes through unchanged;
upstream readers ignore it. Tile sets need no conversion: both sides use
tile set format version 2 with the same image encoding (upstream's LZ4
variant is only built for consoles).


3. Rust crates
--------------

All crates use std only (miniz_oxide for raw deflate is the one exception,
already used by the game). They build for Windows 7 with rust9x.

crates/enet
  A port of the ENet state machine on std sockets, IPv4 and IPv6. Used by
  resnet. Interop is tested against a C++ peer built from the tree's enet.h.

crates/resnet
  codec     Reader/Writer for the MemoryStream encoding. Every read is
            bounds checked; lengths are capped before anything is allocated.
  packets   handshake packets (Auth, AuthResponse, ValidateAssets,
            StreamAsset, LoadLevel), packet type numbers, Reason codes.
  client    Client::connect(addr, name, password, uuid), then poll() returns
            ClientEvent: Connected, Authenticated, LoadLevel, Packet, ...
            The asset check is answered automatically. A server whose
            version range leaves us out is refused here.
  server    Server::bind(config, assets, level) runs the handshake, streams
            the required assets and sends LoadLevel. Per-IP limit, auth
            timeout, packet size and rate caps.
  game      read_server(type, payload) decodes the in-game packets the
            bridge needs (actors, UpdateAllActors, damage, respawn, chat,
            roasts). write::* builds the client's packets (LevelReady,
            PlayerReady, PlayerUpdate, KeyPress, ChangeWeapon, AckWarped,
            Chat). UpdateAllActors is inflated with a size cap.

  Binaries: resprobe (joins a server and reports what it sees), resserver
  (a handshake-only server; it streams the raw .j2l, so a real client gets
  as far as loading the level). Examples: hostile (bad handshakes, each must
  be kicked with the right reason), rawfuzz, resplayer (a scripted player).

crates/jj2net
  tcp, udp     the JJ2 codec. Packets that do not match a known layout
               decode to Raw, so encode(decode(x)) == x for every packet.
  client       Session::connect(addr, players), poll() -> Incoming. Plain
               1.24 dialect, which 1.24 and JJ2+ servers both accept.
  server       Server::bind(ServerConfig), poll() -> ServerEvent (Joined,
               Left, Chat, Events, Tcp). Handles the join sequence, the
               JJ2+ handshake, relaying of states and events, ping and query.
               "Virtual players" are players with no client behind them,
               fed by the program that owns the server: add_virtual(),
               remove_virtual(), send_virtual_states(), virtual_chat().
               The bridge uses them for Resurrection players.
  listserver   registration with the public JJ2 lists (TCP 10054):
               Server::list_publicly(hosts). Two servers per IP at most.
  upnp         SSDP discovery and IGD port mapping (Forward::start), lease
               renewed at half time, removed on drop.

  Hardening defaults (ServerConfig): 3 connections per IP, 30 s to finish
  joining, 256 KB unsent data per client, 400 UDP datagrams per second per
  address, capped names and chat with control characters removed. A client's
  events may only name its own players.

Game binary (crates/jazz2)
  jazz2-rs --connect HOST[:PORT]   joins a JJ2 / JJ2+ server.
  jazz2-rs --host a,b,c [--mode battle] [--max-score 10] [--list]
      runs a headless JJ2 host. Unlike a relay it decides hits itself, as
      the 1.24 host does (0x0C hit, 0x0E kill, one hit per 4 s), announces
      the winner and cycles to the next level with 0x16.
  Both play with the original (non-Reforged) movement whatever the
  setting says: it is what JJ2 and JJ2+ players have, so Reforged's would
  be an edge over them.


4. C++ tree
-----------

Main.cpp (GameEventHandler) does the handshake for both client and server.
Multiplayer/MpLevelHandler.cpp is the in-game protocol. NetworkManager wraps
ENet; ServerDiscovery does LAN discovery and the public list
(https://de4th.dev/jazz2/servers); UpnpForward maps the server port.

Changes against upstream are recorded, one row each, in
DELIBERATELY INACCURATE BUGS.md (identical copy in both trees). In short:
length caps on every field a peer sends, no control characters in names,
safe asset paths (no "..", no absolute paths), varints stop at the type
width, little-endian on every CPU.

Two server-side rules were added for the bridge and are also right for
ordinary clients:

  - A player's first update in a level may move it from one multiplayer
    start to another (within 64 px of a start). The anti-cheat used to
    reject that as a teleport.
  - After a respawn, or a warp to a start (round start), the client may
    acknowledge at any start position, not only at the one the server
    picked.


5. The hybrid bridge (crates/resbridge)
---------------------------------------

Goal: JJ2 and JJ2+ clients play in a Resurrection game, with no second
simulation and no trust in either kind of client.

    JJ2 / JJ2+ clients                         Resurrection clients
           |  TCP+UDP 10053                            |  ENet 7440
           v                                           v
      +-----------+  one Resurrection client per  +------------------+
      | resbridge | ----------------------------> | Resurrection     |
      | (jj2net   |  JJ2 player, plus one         | server (C++),    |
      |  server)  |  observer connection          | the authority    |
      +-----------+ <---------------------------- +------------------+

The Resurrection server is the only authority. It runs the physics,
anti-cheat, hit rules, scores and the playlist. The bridge only translates.

JJ2 player -> Resurrection
  When a JJ2 client joins, the bridge opens an ordinary Resurrection
  connection for each of its players, named after the player. To the server
  it is a normal client.

    JJ2 state (x, y, facing)  -> PlayerUpdate, at most every 33 ms
    event 07 (a shot)         -> ChangeWeapon if needed, then Fire pressed,
                                 released 50 ms later
    chat                      -> Chat

  The shot is only a key press. Whether a bullet appears, and whether it
  hits, is decided by the server.

Resurrection -> JJ2 player
    LevelSetProperty GameMode -> the JJ2 server's mode (race, treasure,
                                 CTF, coop; team variants as the plain mode)
    PlayerTakeDamage          -> 0x0C hit with the new health
    roast (PeerSetProperty)   -> 0x0E kill with the attacker's roast count
    PlayerRespawn,            -> remembered as a pending warp, see below
    PlayerMoveInstantly
    disconnect                -> the JJ2 client is dropped (KICKED)

  Warps: after a respawn or warp the server ignores the player's updates
  until it gets AckWarped. A JJ2 client does not know about this and simply
  respawns where it wants. The bridge acknowledges once the JJ2 player is
  near the target (160 px), has visibly respawned (moved more than 150 px,
  or appeared at a start after the server said it died, which can happen
  before the respawn packet arrives), or after a deadline (8 s for a
  respawn, 100 ms for a move: JJ2 cannot be moved, see below).

  The bridge remembers where each JJ2 player last appeared: its first
  state, or the first after a jump of more than 150 px. That is a start
  position, and it is what the bridge reports:

    first update in a level  -> the start, so the server's start-to-start
                                rule accepts it
    respawn ack              -> the start, even if the player ran on

  While an ack is pending the updates go on: the server drops them after
  a warp, and takes them after a bump (a bump needs no ack; pausing kept
  the server's copy where other players bumped it again).

  JJ2 cannot move a client. If a warp is not followed (a round start),
  the bridge acks at the server's target. Then, for up to 1 s after any
  spawn, it moves the server's copy towards the real JJ2 position in
  steps of at most 500 px per update. The server takes up to 600 px plus
  speed per update. The speed sent is worked out from positions and kept
  under the server's limit (31 per axis). Without this the server held
  the player where the JJ2 client wasn't: Resurrection players saw it
  frozen, and every later update was refused as a teleport.

Resurrection players -> JJ2 clients
  An observer connection named "[JJ2 bridge]" joins the game but never
  spawns. From its view of the game:

    each player actor   -> a virtual JJ2 player, states every 33 ms
    animation           -> the JJ2 animation and frame, found through the
                           player metadata's .jj2 source
    chat                -> JJ2 chat from that virtual player
    new level           -> JJ2 level cycle (0x16); the JJ2 server is bound
                           to the first level the game loads

  Players the bridge itself created are recognised by name and index and
  are not shown twice.

Limits of the current bridge:
  - Battle mode only. A JJ2 server has one game mode, so the hybrid's
    playlist holds JJ2 battle levels only.
  - Resurrection bullets are not shown to JJ2 clients yet (event 07).
  - Aiming up and other weapons' special moves are not translated.
  - The JJ2 client must have the level. Downloads (0x14/0x15) are not done.

Running it:

  jazz2 /headless /server hybrid.json           (port 7440)
  resbridge --res 127.0.0.1:7440 --dir GAME_DIR --port 10053 --list \
            --name "Jazz2 Extended hybrid"

  Not 7439: every Resurrection server binds UDP 7439 for LAN discovery,
  so a game server there only works if it starts first.

  GAME_DIR is a folder with the JJ2 levels and Anims.j2a. --v4-only turns
  off the IPv6 listener, --no-upnp the port mapping, --password is the
  Resurrection server's password.


6. Public servers and lists
---------------------------

  JJ2 lists       list.jj2.plus, list.digiex.net, list.pukenukem.com
                  (TCP 10054 register, 10057 ASCII and 10053 binary lists)
  Resurrection    https://de4th.dev/jazz2/servers (JSON, HTTPS)

Only IPv4 endpoints are advertised for now. IPv6 listeners are on for
testing. The Resurrection server's ServerAddressOverride pins the advertised
address.

The public test servers run on the s390x host, see tools/s390x/servers.sh and
monitor.sh. The JJ2 server is jazz2-rs --host, the Resurrection server is the
C++ dedicated server, the hybrid is both plus resbridge.


7. Testing
----------

  cargo test -p resnet -p jj2net -p enet     unit tests, fuzzing included
  resprobe HOST:PORT                         handshake against any server
  examples/hostile HOST:PORT                 13 hostile handshakes
  jj2/tools/jj2capture.sh                    real JJ2+ under Wine, in a
                                             private network namespace,
                                             with a logging relay

Interop that has been checked: against an official 3.9.0 build (upstream
tag 3.9.0, built locally), in both directions: each side's client joins
the other side's server, downloads the level, loads it and is synced. Also
our C++ and the official client against resserver; the real JJ2+
6.6d and 1.24 clients against jj2net::server and the Rust host; a JJ2+
client, a Rust JJ2 client and a Resurrection bot hitting each other through
the bridge.


8. What is not in both trees yet
--------------------------------

  - The JJ2 / JJ2+ stack exists only in Rust (SERVER-TODO item 7).
  - The Resurrection game protocol (MpLevelHandler) exists only in C++;
    Rust has the handshake and the parts the bridge reads (item 11c).
  - LAN discovery and the de4th list exist only in C++ (item 11d).


9. Web management (crates/jjadmin)
----------------------------------

jjadmin is an optional service on top of the servers. Each server stays an
ordinary program that runs without it; jjadmin starts, stops, restarts and
configures them, and shows their logs on a web page.

  jjadmin jjadmin.conf --set-password   store the admin password (hashed)
  jjadmin jjadmin.conf --check          print each server's command line
  jjadmin jjadmin.conf                  run (web page on 127.0.0.1:8080)

The config lists server instances (see crates/jjadmin/jjadmin.example.conf).
"depends" makes one server need another: starting the hybrid bridge starts
its Resurrection server first, stopping that server stops the bridge. A
server marked autostart is restarted after a crash, waiting 2 s, doubling
up to a minute. Logs go to server.log in each server's folder.

JJ2 servers have a form (name, port, levels, mode, score, password, lists,
UPnP). Others have an argument line and one editable config file. There
are no cheat or debug settings. Which program runs, and in which folder,
can only be changed in jjadmin.conf: from the web page or the console it
would let an admin login run any program as the jjadmin user.

Live control. jjadmin gives each server a pipe as stdin and sets
JJADMIN_STATUS to DIR/jjadmin-status.json. The server reads one console
command per line and writes its state to that file every 2 s. Both game
servers do this:

  C++ (Resurrection, hybrid)  the existing console commands (/info,
      /players, /set, /kick, /next, /skip, /playlist, /alert, ...) plus
      /ban PLAYER [reason], /unban KEY, /bans. Commands now run on the
      main thread; they used to run on the stdin thread, racing the game.
  Rust JJ2 host               /info, /players, /next, /level, /set kills|
      name|level, /kick, /ban, /unban, /bans, /alert; other text is chat.

Players are named as "#N" (player index; socket for JJ2) or by name.
Bans hold the player ID and address (address only on JJ2) for the running
session; to keep them, add them to server.json (BannedUniquePlayerIDs,
BannedIPAddresses). "/set cheats" and "/exit" are refused (fair play; a
server that quits looks like a crash to the supervisor).

The status file has the level, mode, round state and time left, limits,
playlist, bans, and per player: index, name, team, score, kills, deaths,
laps, treasure, idle time, load state, health, lives, position, address,
player ID, ping, jitter, packet loss and traffic (Resurrection) or the time
since last heard (JJ2). The web page shows it live, with kick, ban, kill,
level, mode, playlist, settings, message and console controls; replies are
read back from the server's log.

Console. jjadmin-console is a Cisco IOS style command line over a Unix
socket (control = jjadmin.sock in [admin], mode 0600, or 0660 with
control_group):

  jjadmin> show servers                 jjadmin# kick res #2
  jjadmin> show players res             jjadmin# ban res Alice griefing
  jjadmin> enable                       jjadmin# level res battle2
  jjadmin# show players res detail      jjadmin# set res kills 20
  jjadmin# monitor res                  jjadmin# configure terminal
  jjadmin(config)# server jj2           jjadmin(config-server-jj2)# no list
  jjadmin(config-server-res)# json MaxPlayerCount 16   (then: do reload res)

Words may be shortened while unique, ? lists what may follow, Tab
completes (server and player names too), arrows walk the history, "do"
runs an exec command from config mode. Before "enable" it can only look,
and player addresses and IDs are left out. Live commands are not saved;
config mode saves at once and applies at the next restart, except "json"
plus "reload SERVER", which applies server.json live.

The console can have its own SSH port through the system's sshd:
"jjadmin-console --ssh-example" prints a Match block that forces the
console for one user on one port, without shells or forwarding. Where
sshd is socket-activated (Debian/Ubuntu ssh.socket), Port lines are
ignored; run a second sshd instead, as the s390x host does:
"sshd -D -f /etc/ssh/sshd_config_jjadmin" from its own unit, with Port,
AllowUsers, ForceCommand and DisableForwarding in that file. The main
sshd is not touched, so a mistake cannot lock out normal logins.

Security: password login (salted, iterated SHA-256), session cookie
(HttpOnly, SameSite=Strict), a CSRF token in every form, 5 failed logins
lock an address out for 5 minutes (the console socket counts as one
address), request size limits and a 20 s limit per request. The live page
builds its tables with textContent only (player names come from strangers),
and jjadmin-console shows control characters from the servers as "?".
Fair play: the web page and console refuse "/set cheats", cheat switches
in args and AllowCheats in server.json. Args set there may not name paths
outside the server's folder; other paths go in jjadmin.conf. There is no
TLS: keep the default 127.0.0.1 and use an SSH tunnel from elsewhere:

  ssh -L 8080:127.0.0.1:8080 server-host

If jjadmin is killed or upgraded, the servers keep running; the next
jjadmin takes them over (jjadmin.pid in each folder) and watches them by
pid. Their console works again after their next restart, as the stdin
pipe went with the old jjadmin. Starts, stops and exits go to events.log
next to the config.


10. Reporting a network bug
--------------------------

One problem per report. Start with one line that says what goes wrong, then:

  - which programs and versions: server and client, tree (C++ or Rust),
    and for Resurrection the protocol version (resprobe prints it)
  - how to reproduce, as commands, smallest case first
  - what you expected and what happened instead
  - the relevant part of the server log and, if possible, a capture
    (jj2capture.sh for JJ2, the ENet log otherwise)

Leave out guesses about the cause unless you checked them; say what you
checked. If a fix changes how the original engine behaves, it gets a row in
DELIBERATELY INACCURATE BUGS.md in the same change.
