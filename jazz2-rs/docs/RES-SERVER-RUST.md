Rust Resurrection game server (SERVER-TODO 11c / 17)
=====================================================

Goal: the public Resurrection and hybrid servers run a Rust build. The C++
server (MpLevelHandler, about 11k lines) stays the reference. A Rust server
is done when real 3.9.0 clients cannot tell it from the C++ one.

The user confirmed on 2026-12-23 that Rust is the default for operation.


What exists
-----------

- resnet::server: the handshake (connect check, Auth, AuthResponse, asset
  validation and streaming, LoadLevel), hardened. Packets after LoadLevel
  come out as ServerEvent::Packet.
- resnet::game: the in-game codec (UpdateAllActors raw deflate, actor
  create/destroy, damage, respawn, chat), fuzzed. Used by resbridge.
- resnet::level_wire: 3.9.0 level wire layout.
- jazz2-core: the whole level simulation, lockstep-identical to C++ in
  single player. Actors carry metadata path, animation state and frame.
- jazz2/src/host.rs: the JJ2 host. Model for a headless server loop with
  puppets, console commands and the jjadmin status file.
- resnet/examples/resplayer.rs: a scripted Resurrection player for tests.


Design
------

One binary mode, "jazz2 --res-server CONFIG.json", reading the same server
JSON as the C++ build (ServerName, ServerPort, Playlist, limits, bans...),
so jjadmin and the s390x configs work unchanged.

The level runs in jazz2-core, headless, at the fixed 60 fps step. Each peer
owns a remote player actor (RemotePlayerOnServer): the client reports its
position, speed and flags (PlayerUpdate); the server checks them with the
same plausibility limits as C++ (speed 32 per axis, step 600 px plus speed
times elapsed time) and decides everything else: hits, damage, kills,
pickups, round state. Every frame the server sends UpdateAllActors with
what changed, CreateRemoteActor / DestroyRemoteActor as actors come and go.

Rule (user, 2026-12-23): the two servers are mirrors of each other. The
Rust server ports MpLevelHandler function by function, as the single-player
port does, and sends the same packets in the same order with the same
rules. A difference is a bug in one of them; fixes go to both trees.

Verification is differential, as for the single-player port: the same
scripted clients (resplayer, a recorded C++ client) against the C++ server
and against the Rust server, and the packet streams compared after
normalising times and ids. Where C++ has a bug that clients rely on, Rust
keeps it; fixes go to both trees.


Stages
------

[x] 1. Skeleton: --res-server mode, config JSON loader, resnet handshake,
       level load, PlayerReady -> CreateControllablePlayer, PlayerUpdate
       -> remote player (with the checks), UpdateAllActors for players,
       chat, leave. Test: two resplayers see each other move.
[ ] 2. All actors: CreateRemoteActor/DestroyRemoteActor/UpdateAllActors
       for enemies, pickups, platforms; ForceResyncActors; mirrored
       actors; ChangeRemoteActorMetadata. Test: a C++ client sees the
       level as on the C++ server (screenshots + packet diff).
[~] 3. Battle: PlayerKeyPress fire -> server bullets, weapon change,
       PlayerTakeDamage, kills, respawn (PlayerRespawn + AckWarped),
       spawn invulnerability, scores, TotalKills, round flow (pregame,
       ending, results), scoreboard packets, playlist cycling.
[ ] 4. World sync: SyncTileMap, triggers, destructible tile animations,
       springs, sfx (PlaySfx, PlayCommonSfx, StopSfx), debris, level and
       player properties, FadeOut, ShowAlert.
[ ] 5. Other modes: race (checkpoints, RaceRouteGenerator, laps,
       overtime), treasure hunt, capture the flag, team modes and
       team selection, cooperation.
[ ] 6. Operation: server list registration (de4th), LAN discovery,
       UPnP, IPv6, bans, idle kick, console commands and the jjadmin
       status file (same fields as C++), /refresh of the JSON.
[ ] 7. Hybrid: resbridge in front of the Rust server; JJ2 players.
[ ] 8. Deploy on s390x: resurrection, then hybrid, after a soak test.
       Keep the C++ binaries next to them for a fast way back.


Resume notes
------------

Update the stage boxes and add a line here at each stop: what works,
what was last being done, how to run the test.

2026-12-23: stage 1 started. resnet::game_server (server writers: CreateControllablePlayer,
CreateRemoteActor, MarkRemoteActorAsPlayer, DestroyRemoteActor, chat, UpdateAllActors with change
tracking, PackHalf, lights; read_client for every client packet), tests round-trip against
resnet::game. Found and fixed: client ChatMessage needs player index + reserved byte (the bridge
sent text only, so JJ2 chat never reached Resurrection players); checked against the C++ server
with two resplayers. Next: --res-server mode in crates/jazz2 (host.rs as model).


2026-12-23 (later): stage 1 done, stage 3 started.
- jazz2 --res-server CONFIG.json runs the level headless with the C++
  config file. Two resplayers join, see each other move, chat.
- Remote keys: PlayerKeyPress feeds level.inputs[index] (PressedKeysLast
  kept as C++ does; weapon keys masked, they come as ChangeWeapon).
- jazz2-core level/server.rs: OnlinePlayer (PlayerOnServer data) on the
  Player, PlayerEvent queue drained by the server after each frame, and
  ServerHooks::player_died (HandlePlayerDied + BattleMode::DecideRespawn).
  Level::online_server turns off local co-op collisions (CanPlayersCollide).
- Ported: PlayerOnServer::OnHandleCollision (weapon hits, bumps,
  ApplyPlayerBump), CanCauseDamage, TakeDamage, IsAttacking, the delayed
  respawn, server-side stacking (FindPlayerToStandOn, BeingStoodOn), the
  RemotePlayerOnServer notifications (health, ammo, upgrades, shield,
  invulnerability, freeze, morph, weapon change, flare, sugar rush).
- Server: ResolveTeam (free-for-all: own team per player), random spawn
  points, PlayerTakeDamage, deaths/kills/Roasted, PlayerRespawn +
  AckWarped (only when a respawn is pending), ChangeWeapon requests.
  A panic in server mode exits (code 70) so jjadmin restarts it.
- Fixed: Reforged seeker and RF blasts met the player they hit while it
  was out of its slot (Level::with_actor_on_put defers the push).
- Test: scratchpad rs1/run.sh SEED SECONDS (RES_SEED fixes spawn points;
  RES_DEBUG prints shots and players each second). Seeds 2, 3, 6, 7:
  hits, a kill and respawns on both sides.
- Next: other actors to clients (stage 2: shots are not sent yet, so
  clients don't see bullets), scoreboard and round flow (TotalKills ends
  the game, results, playlist cycling), then a real 3.9 client.

Mirror gaps (2026-12-23)
------------------------

Where the Rust server does not yet do what the C++ one does. Each is a bug
to close, then check with the packet diff.

 1. Packet timing: C++ sends from inside the HandlePlayer*() calls; Rust
    queues PlayerEvents and sends them after the frame, so they can land on
    the other side of an UpdateAllActors.
 2. Actors: C++ announces in AddActor() and BeforeActorDestroyed(); Rust
    diffs the actor list after the frame, so an actor made and destroyed
    in one frame is never announced (C++ creates, then destroys it).
 3. Randomness: spawn points and team ties use a server xorshift; C++ uses
    Random() (the level's generator in Rust). Team ties take the first
    smallest team, C++ picks at random.
 4. Level state: Rust is always Running. Missing: WaitingForMinPlayers,
    PreGame countdown, Ending, results, playlist cycling, MaxGameTimeSecs.
 5. Spawn: Rust grants spawn invulnerability on the first spawn and picks
    the spawn point itself; C++ goes through SpawnPlayers / the game mode.
 6. Actor view: the draw flag is always on for non-players, Illuminated is
    always cleared (IsIlluminatedStateRemoted not ported), lights come
    from OnEmitLights rather than OnEmitRemotedLights, mirrored layer 0.
 7. Chat: '/' commands are echoed only; ProcessCommand is not ported.
 8. Status file: a subset of the C++ fields (no ping, loss, points...).
 9. Not ported at all: race, treasure, CTF, team modes, co-op, spectate,
    level change, scripts, bans, idle kick, list registration, LAN
    discovery, UPnP, webhook, reconnect window, carry-over.

Packet diff (2026-12-23): tools/res-mirror.sh CONFIG OUT [SECONDS] runs
the C++ and the Rust server on the same JSON with JAZZ2_SEED=1, joins two
resplayer clients (RESPLAYER_DUMP, resnet::dump normalises the streams)
and compares: the join phase line by line, then packet types and sizes.
Rule (user): mirror literally first, Rust-style rewrites only after the
diff is clean.

Closed so far: required assets (level, tile sets, music; levels compared
inflated, the two deflaters differ), no player of the server's own,
Random() for spawn points and FindSmallestTeam, the PlayerReady spawn
order, the level state flow (PreGame, SynchronizeGameMode, positions in
round, State, SyncTileMap, Weather), connect/disconnect PeerSetProperty,
warp events. AddActor/BeforeActorDestroyed/PlaySfx are now level hooks
(Level::remoting, set by res_server::attach after Initialize) that queue
packets the server sends at its next tick; pending sounds go out after
the frame, as OnBeginFrame does. The core now keeps the renderer's layer,
scale, blend, type, draw and flip-Y flags, set where the C++ sets them,
and every spawn site passes the C++ layer offset (they all passed 0).

State on 2026-12-23 (mirror10, battle1, two bots, 12 s): both joins match
packet for packet; every packet type count and CreateRemoteActor size
matches after the spawn. Left: one "Ledge" sound the bots reach or not
(wall-clock input timing, not code).

Masked in the compare, because they depend on when a joiner is synced:
a player's blink (draw) bit, and actor positions for the second joiner.

One deliberate difference: the update tick uses `<= 0`. The C++ tests
`< 0` with real frame time, just over 1.0 under the 60 fps limiter, so it
sends every 2nd frame; with exact 1.0 steps `< 0` would be every 3rd.

State on 2026-12-24 (mirror21, battle1 then battle2, 5 s pregame, 12 s
rounds, 50 s): RESULT same. Closed since mirror10:

- End of round: CheckGameEnds, EndGame/EndGameWithTeam/EndGameOnTimeOut,
  BuildRoundResults, SyncRoundResults, FadeOut, points, the Ending state,
  the playlist step and ApplyFromPlaylist, the level change (peers back
  to validating, ValidateAssets again, LoadLevel). Byte-identical.
- WaitingForMinPlayers is recounted when a player spawns.
- ShowAlert, chat, positions in round, metadata changes and kill
  messages go to every authenticated peer, as the C++ filters do.
- PlayerActivateSpring, PlayerPush and every SetCurrentWeapon
  (PlayerChangeWeapon) are sent, as RemotePlayerOnServer does.
- PlayCommonSfx, CreateDebris (both kinds), SetTrigger and
  AdvanceTileAnimation: the tile map queues them (TileMap::remote, only
  set on a server) and the server sends them in call order.
- An empty C++ server sleeps 500 ms a frame and nCine smooths the time
  multiplier over four frames (capped at 2.5). The Rust loop now runs a
  frame every 500 ms when the last one ended with no players, serves the
  network in between (res_server::pump, the C++ network thread), and
  runs the level and the server timers with the same filtered
  multiplier (res_server::begin_frame). This fixed the spawn timing, the
  PreGame clock and the actor state bits seen by late joiners.

Not code: the bots play by the clock, so after the round-start warp
(spawn points from Random(), whose state the play has moved on) the
paths part. The compare reports the types that only happen where a
player walks (springs, pickups, pushes, debris) as "~", not failures.
A late joiner's sync can also land one tick apart from another peer's
spawn (rs1 run): a race at tick granularity, not a logic gap.

Next: the other modes (race, treasure, CTF, teams, co-op), spectate,
chat commands, then the same diff on those modes, then operation
(status, jjadmin), hybrid, deploy.

Later on 2026-12-24 (mirror22-24):

- Carry-over on level change (PrepareNextLevelInitialization, the flag
  and WriteCarryOver in CreateControllablePlayer, the inventory sync).
  Server players spawn with Player::spawn_online: no new-game carry, so
  lives start at 0 as in the C++.
- Spectate: the Spectate request, SetPlayerSpectateMode, the spectator
  actor (no collisions, free movement), the spectate property in the
  join sync, and the spectator skips in the standings, CheckGameEnds,
  EndGameOnTimeOut and BuildRoundResults.
- Race: laps on the IncrementLaps warp (2 s guard), UpdateRaceFinishers,
  MarkRaceFinisher (overtime, alerts, the Overtime property, forced
  spectate at the next frame's start as InvokeAsync does),
  IsAnyoneStillRacing, FindRaceWinner, FindBestRaceTeam, the race
  standings (lap penalty plus distance to go), the race order and times
  in the round results, and the overtime timer.
- The race track: BuildRaceCheckpoints, both consolidations,
  CalculateRaceProgress and GenerateRaceRouteFromGeometry
  (res_race.rs, res_race_route.rs). On race1 and race2 the traced
  route, corners and bounds match the C++ log line for line, and
  SyncRaceCheckpoints and SyncRoundResults are byte-identical
  (mirror24, rs3 config: race1 and race2, 1 lap, 10 s overtime).

Not yet seen in a diff: laps and finishers (the bots never finish a
lap). Still open: join cooldown, treasure hunt, CTF, team commands,
co-op checkpoints, chat and admin commands, reconnect state, then
operation, hybrid, deploy.

Later still on 2026-12-24 (mirror25-29, solo runs):

- Join cooldown (JoinCooldownSecs): the frozen spawn, the countdown on
  update ticks, Controllable at expiry. Byte-identical (mirror25).
- Treasure hunt: gem weights, the level total, auto weight, drops on hits
  and on leaving, the exit with enough treasure (mirror27, same).
- Level-exit hook in core (begin_level_change): race warps with
  IncrementLaps, treasure exits, co-op level changes.
- CTF: bases, flags, captures, drops on death, the CTF part of
  SyncTeamScores. Bases byte-identical on sharectf (mirror28).
- Chat commands (ProcessCommand): /info /players /team /kill /vote /yes
  and the admin set (/set ..., /balance, /setteam, /refresh, /reset
  points, /alert, /skip, /next, /playlist, /ip, /ban, /unban, /bans,
  /kick, /kill <name>, /endpoints). Admins, whitelist and bans
  (by ID and by address) come from the config; resnet refuses banned
  addresses at connect. Polls run out in OnEndFrame order.
- Teams: ChangePlayerTeam, RebalanceTeams, locked teams, the switch
  cooldown, the ChangeTeam and ChangeCharacter requests (InvokeAsync),
  the rebalance after a leaver, spectators left out of the team counts.
- Idle kick (IdleKickTimeSecs) and the spawning switch.
- The command replies match the C++ line for line (mirror29). A one
  player run (/setteam, /kill, /team) gives the same packets in the same
  order on both, 444 of them, apart from the wall clock.

Mirror bugs found and fixed on the way:

- Online players with lives 0 (spawn_online) got a game over on death:
  death_end only had the local session branch.
- A warp or respawn has to block position updates at once (C++ parks
  LastUpdated at once); Rust drained it a frame late and rejected the
  next client update as a teleport at every round start.
- HandlePlayerDied's flag drop, respawn and CheckGameEnds now go out in
  the player's event order; actor creations go out before the tile map
  on rollback and before the respawn on death, as AddActor sends them.
- C++: Random().Shuffle() on an empty list read out of bounds, which
  crashed a headless server starting in a team mode. Fixed in
  Random.h (Rust's shuffle was already safe).

Not ported: the cheats themselves (AllowCheats on, a cheat line is
logged and ignored), /endpoints lists only the default-route addresses
(std has no interface list), the /players order follows join order (the
C++ walks a hash map). Co-op, the remaining Handle* hooks and operation
followed (below); left: the hybrid check and the deploy with a soak.

Christmas Eve, last pass (all six mirrors same before it):

- Mode hooks in core: the 80 frame hurt invulnerability online outside
  co-op (180 otherwise), sugar rush only where the mode allows it, gems
  that stay put in treasure hunts (CanEventDisappear).
- The RPC path (remoting actors to Loaded peers): the pole fall and the
  bridge sag, every 3 frames while someone stands on it.
- Bridge: the two player branch was unimplemented!() in Rust, so a
  second player stepping on a bridge would have taken the server down.
  Ported as in the C++, numeric_limits<float>::min() kept.
- The remaining player properties: Modifier (with the decor's remote
  id), Coins (shared in co-op), AmbientLight (on change), and the camera
  calls LimitCameraView (also sent on spawn while held),
  OverrideCameraView and ShakeCameraViewNear.
- Not sent, as in the C++: Lives (1-ups are blocked online,
  PlayerOnServer::AddLives) and FlyCheat (cheats only).
- HandlePlayerDied's remaining parts: no respawn once a level change
  is queued, LimitCameraView(0, 0) on respawn, and the boss gate (no
  one respawns while someone is alive; with no one alive the boss's
  OnPlayerDied runs, the others respawn at the checkpoint, the level
  rolls back and the default music plays).
- HandleBossActivated (the others lose sugar rush and are warped to
  the starter if 128 px or more away) and the area's boss music.
- SetWeather on a change, BeginPlayMusic (jjMusicLoad, boss, rollback)
  and OverrideLevelText (jjHelpStrings) go out as level properties.
- Pickup regeneration settings (both trees): FastAmmoRespawn and
  FastPowerupRespawn (JJ2+'s, a 5 s cap on those generators) and
  PickupRespawnSecs (plain pickups come back in competitive modes;
  0 by default, as JJ2+). Hooks GetGeneratorDelay and
  HandleEventConsumed; the respawns tick in the server's
  ProcessEvents. Scripted pickups match packet for packet (rs8-rs10;
  resplayer RESPLAYER_GOTO walks set points for such tests).
- Reconnect resume: the C++ keeps a dropped player's descriptor
  (ReconnectWindowSecs) but never calls ReclaimDisconnectedPeer, so
  nothing is restored on a reconnect. Rust matches that by doing
  nothing; making resume work is a change for both trees later.
- Rust's warp_flags values differ from the C++ WarpFlags (Freeze and
  SkipWarpIn swapped, IncrementLaps 0x08 vs 0x10). Harmless: they are
  only used by name and never go on the wire.

Co-op and operation:

- Co-op checkpoints (SetCheckpoint): the last checkpoint and its light
  are kept; every player is sent the light as a checkpoint light, and
  joiners spawn there with it. The rollback copy is only taken in a
  local session, as in the C++. Mirror rs11 (castle1, Bob joins after
  Alice took the checkpoint): same.
- Co-op level change: a level exit on a Rust server was dropped (the
  core queued it, the server only read its own queue). Now
  HandleLevelChange takes it, with the FadeOut (_nextLevelTime - 40),
  the end-of-episode playlist step (_enqueuedPlaylistChange) and
  ChangeLevel's next-episode routing. With no playlist and no next
  episode the C++ disposes its network manager and lives on without
  one; Rust stops (ServerStopped to everyone) so jjadmin restarts it.
- HandlePlayerLevelChanging: a living player gets PlayerWarpIn with
  the exit type when a level change begins.
- Script blasts (jjOBJ::blast, TNT): a player-made blast hurts other
  players within 48 px where players are harmful (battle, team battle,
  CTF; HitByBlast with friendly fire and shields), and every pushed
  player is resynced (HandlePlayerPushed).
- jjadmin: the status file has every field of WriteAdminStatus (link
  stats per player, round, playlist, bans). The enet port gained the
  link counters for it (packet loss as enet computes it, data totals).
  The server reads console lines from stdin as Main.cpp does (/exit,
  /quit, admin commands, else chat from "Server").
- C++ crash (hybrid on s390x, 2026-12-23 17:54, SIGSEGV): the server
  thread ran OnPeerDisconnected's player part (erase from _players,
  move the actor out, destroy) while the main thread was in a frame;
  a bridged probe that left right after its spawn hit it. That part
  now runs on the main thread (InvokeAsync), as the packet handlers
  do. Rust's server is single-threaded and never had it.

Order of work: the packet-diff harness first (scripted clients against both
servers, streams normalised for times and peer ids, a test seed for
Random() in both trees), then close gaps 1-3, then the stages above in
order, each closed against the diff before the next.
- Warp acks: the Rust server now sets just_warped on AckWarped and
  skips the teleport check while it is set or the player spectates,
  as the C++ does (_justWarped, isSpectating). It was missing: the
  0x40 warp flag after an ack differed, and the first update after
  an ack could be refused. Both servers now also accept a warp to a
  start (round start) acked at another start, as after a respawn
  (JJ2 clients through the bridge pick their own start).
