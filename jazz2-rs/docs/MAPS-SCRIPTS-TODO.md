# Maps and scripts stage: the run to 100%

The user asked on 2026-12-22 for the maps-and-scripts stage of full JJ2+ compatibility to be taken to 100% in one
uninterrupted run, kept so that it can be picked up again after a shutdown. **This file is the state of that run.**
Work top to bottom. Mark an item `[x]` (with the date and a one-line result) as soon as it is done, verified and
noted in NOTES.md, and before starting the next. `[~]` marks the item in progress, with what is done of it so far.

## How each item is done

1. Measure the behaviour in real JJ2+ 6.6d first (probe script `stNNN.j2as` + level copy in
   `~/.cache/jazz4sdl/jj2plus-real/game/`; run `cd ~/.cache/jazz4sdl/jj2plus-real; EXE=Jazz216.exe SHOT=9 ./shot.sh stNNN.j2l -noupdate -windowed`;
   output in `game/stNNN.asdat`, picture in `shot.png`, game image at (2, 21) 640x480). Or read 1.24's code
   (`Jazz2_NonPlus.exe`, decompiles in `~/.cache/jazz4sdl/scratch/jj2plus-re/`) / `plus.dll` with radare2.
   Last probe number used: **st180** (st166-169 on real; st170 = port-only onPlayerDraw picture test in `$S/pd/`) (helper: `~/.cache/jazz4sdl/scratch/angel/probe.sh N`, INPUTS="files").
2. Change C++ (`jazz2-resurrection-extended`) and Rust (`jazz2-extended-rs`) the same way (lockstep must stay identical).
   Original-engine bugs fixed go into `DELIBERATELY INACCURATE BUGS.md` (both copies identical).
3. Build both: `cd jazz2-resurrection-extended/build && ninja && cp jazz2 ../../test/linux-dev/jazz2` and
   `cd jazz2-extended-rs && RUSTFLAGS="-C target-feature=-crt-static" CFLAGS="-isystem $HOME/.cache/jazz4sdl/zig-inc" CARGO_TARGET_DIR=$HOME/.cache/jazz4sdl/rs-game cargo build -q --release -p jazz2`.
4. Run the probe in both ports (copy `Cache/Episodes/angeltest/real128.j2l` (real's st128, fresh conversion with original events; st93 lacks them) to `stNNN.j2l` plus the .j2as there; Rust
   `~/.cache/jazz4sdl/rs-game/release/jazz2-rs --dir . --headless --mute --frames N angeltest/stNNN`, C++
   `bash ~/.cache/jazz4sdl/scratch/angel/cpp.sh angeltest/stNNN N`; both write `Source/stNNN.asdat`). Real = C++ = Rust.
   Remove the probe copies afterwards.
5. Full regression (no source edits while it runs), in the background:
   `S=~/.cache/jazz4sdl/scratch; (bash $S/regress-par.sh > $S/regress.txt 2>&1; bash $S/angel/packs.sh > /dev/null 2>&1; cat $S/regress.txt; F=~/.cache/jazz4sdl/jj2plus-scripts/cpp.txt; echo "verdicts ok: $(grep -cP '\tok$' $F) of $(wc -l < $F)") > $S/regress-full.txt 2>&1`.
   Expected: core 30, t03 identical, golden 0/83, jj1 83, prince 8, monk 6, packs 66, game tests 18, verdicts 69/69.
   A gameplay change also gets a lockstep run with its mode on if it is a mode (`JAZZ2_MODES=...`).
6. NOTES.md entry, tick the item here, `bash tools/s390x/sync.sh --force` (from the repo root).

## Gameplay behaviour

- [x] 1. Ice bullets freeze what they hit (1.24 tests the bullet's freeze byte). 2026-12-22: st137/st138 real = C++ = Rust; regression clean.
- [x] 2. Bullets push still pickups. 2026-12-22: st139 (+ toaster st140/141, preset vars st142) real = C++ = Rust but the toaster's random drift; regression clean.
- [x] 3. Barrels and TNT. 2026-12-23: st143-st153 (barrels vs bullets, TNT object, blast rules, pickup energy 0, KILL state, Rust spring ricochet); Rust = C++; regression clean. Leftover: real sets off a third TNT in st149 for an unknown reason.
- [x] 4. A player's blast hurts other players with PvP on. Done in C++ (BlastPlayers + PlayerOnServer::HitByBlast + MpLevelHandler::ArePlayersHarmful; Rust has no multiplayer); NOTES written; regression clean (with 5); MP run-test left for the server stage.
- [x] 5. `jjOBJ::pathMovement` (Butterfly and Rocket Turtle waypoints; JJ2's own code). Done (plus.dll 0x100941d0; st155/st157; Rust = C++, real to 0.003 px).

## Script API stubs

- [x] 6+7. Image files (user, 2026-12-23: "Add animated png and webp (and the other non avif web standard) to the api without breaking compatibility").
  Measured in real (st158/st159, see NOTES when done): PNG load (palette/grey index direct, tRNS/alpha < threshold -> 0, truecolour -> findNearestColor, failure 1x1), PNG save (8-bit, PLTE 768, no tRNS), GIF save (canvas = hotspot union, full-canvas frames, GCE 0x09 delay=fps literal, transp 0, NETSCAPE loop), GIF load (each image's own pixels, offsets/declared transparency ignored, trimmed by index 0, hot = given + trim, coldX = hotX, gun = hot, frame0 coldY = -height + offset, later frames keep frame0's cold-hot distance, fps = first delay; overwrite from firstFrameToOverwrite else new frames at the end).
  Plan: shared codecs (Rust `script/images/`, C++ `Scripting/Images/`): PNG+APNG (decode/encode), GIF (decode/encode, LZW), WebP (VP8L decode+encode, VP8 lossy decode with tables pulled from libwebp.so by `~/.cache/jazz4sdl/scratch/images/vp8tables.py` -> json, ALPH, ANIM/ANMF), JPEG (baseline+progressive decode), BMP (decode). Loaders sniff content, so only files JJ2+ rejects gain meaning; saves keep JJ2+'s forced .gif/.png; new formats only through a new Extended overload. Oracle: PIL 13 (+ system libwebp). Steps: [x] Rust codecs (`script/images/`, checked: `~/.cache/jazz4sdl/scratch/images/{mkcorpus.py,check.py}` + `IMG_DIR=… cargo test -p jazz2-core decode_dir` / `IMG_OUT=… encode_dir`: all formats = PIL/libwebp exactly except JPEG ±3 (IDCT) and APNG dispose-previous on frame 0 (spec, PIL differs)) [x] Rust API (api.rs `palette_arg`/`picture_file`/`save_picture`/`nearest`/`file_palette`, host.rs jjANIMATION save/load, anims.rs `load_frames`/`frames_for_save`; C++ registrations of `IMAGE::Format` + 2 overloads added, regenerate the Rust table once the C++ bodies replace the noop() stubs) [x] C++ codecs (`Scripting/Images/{Images,ImagesJpeg,ImagesVp8,ImagesWebP,ImagesZlib}.cpp`, in cmake) [x] C++ API (JJ2PlusDefinitions.cpp `ReadScriptPicture`/`SaveScriptPicture`/`FilePalette`, AnimTable `LoadFrames`/`FramesForSave`; Rust table regenerated, 21 stubs) [x] probes real/ports (st158-st165: ports = real; see NOTES) [x] NOTES [x] regression (core 32, golden 0/83, packs 66, verdicts 69/69) + s390x sync.
- [x] 8. `jjPLAYERDRAW` shields (`get_shield`/`set_shield`), `jjPLAYERDRAW::player`. Done 2026-12-23 with the whole
  `onPlayerDraw()` hook (both ports, once a tick after the objects are touched; defaults measured st166/st167; drawn:
  sprite/flare/shields/trail/light, a changed frame/mode/angle/scale/offset as a script sprite). Ports equal on st166-168.
  Approximate: `morphingExplosions` (always false), trail rule (speed >= 4, 45 ticks), negative-invincibility blink.
- [x] 9. `jjUpdateTexturedBG`. Done 2026-12-23: plus.dll 0x1026e340 remakes the textured BG picture from layer 8's
  tiles (cleared when the layer is under 64 tiles; the ports keep "as many as it has"); C++ re-adds the pass to the
  viewport chain (`TileMap::RefreshTexturedBackground()`), Rust bumps `layer_picture_changes`. Picture test st171 in
  `$S/pd/tb.png`. Ports pick up tile changes when the BG is first built after them: check with item 15.
- [x] 10. Morph effect (`morphTo`/`revertMorph` with morphEffect). Done 2026-12-23 (st172/st173 real): into anything but
  the frog, 36 ticks of `morphingExplosions` and one EXPLOSION a tick for 34 ticks (AMMO 71/82/6/7), spawned after the
  objects ran; offsets a shared hash. Ports = real except one spawn real skipped at t70 in the first morph (not the
  second). With it: BEHAVIOR::EXPLOSION/EXPLOSION2 emulated for script objects and `jjAddObject(OBJECT::EXPLOSION)`
  works (was 0) - st175-st177 ports = real.
- [x] 10b. A deleted object keeps its fields. Done 2026-12-23 (st177: rs = cpp = real): `jjObjects[i]` of a gone
  object reads what it was left as until the number is reused (C++ `_slotObjects` / `KeepSlotObject`, Rust
  `Registry::left` + `obj_seen()` for properties and accessors); the engine's own lookups still find nothing.
- [x] 11. `jjMusicLoad`. Done 2026-12-23 (st178, ports = real on all 13 cases): true when the file exists and isn't
  the current music (name, case ignored) unless forceReload; any content; temporary leaves `jjMusicFileName`; the name
  is lower case. Rust `jjMusicStop/Play/Pause/Resume` now reach the mixer (`SoundCmd::MusicControl`); C++
  `jjMusicPause()` paused instead of stopping (resume never worked).
- [x] 12. The script Help menu. Done 2026-12-23 in both: Help in the pause menu of a level with a script; each time,
  the game mode's default page (our own text, tags `gamemode sp` etc.), then `onHelp(array<jjHELPPAGE@>&)`; a table of
  contents (more than one page), pages turned with Left/Right, scrolled with Up/Down; images FLOAT/TOP/side placed,
  animations play; `\1`..`\9` colours (`RecodeString(..., backslashColors)`). C++ `UI/Menu/HelpSection`, Rust
  `menu/help.rs`. Checked with st179 shots (C++ window, Rust headless): same layout. Test hooks: C++/Rust
  `JAZZ2_MENU_INPUT="FRAME:action ..."` (+ Rust `JAZZ2_MENU_SHOT=FILE.ppm`), C++ JAZZ2_INPUT action `menu`.
- [x] 13. Player `curFrame` in C++. Done 2026-12-23 in both: `curAnim`/`curFrame`/`frameID`/`setID` live (twin tables
  `content/rabbit_anims.rs` / `Compatibility/JJ2RabbitAnims.h`, player sets 47/55/61/89 always loaded after the font);
  also `direction` now turns the player and `antiGrav` reads what the script set (st168 vs real).
- [x] 14. The `noop()` stubs. Done 2026-12-23: 19 live left (`grep "noop();" | grep -v //noop`), 15 online-only and
  marked so (isConnecting/Idle/Out/Spectating, deaths, isJailed, isZombie, roasts, laps, lapTimeBest, isAdmin x2,
  jjGameState, jjTeamScore, jjSendPacket) plus the 4 water gradient ones (item 18). Their local values are real JJ2+'s
  in SP (st180: rs = cpp = real, also after a death). Done: PALCOLOR ==, testForGems, jjPlayerCount, jjChat/jjConsole
  (local part), jjBorderWidth/Height 0 (no borders), jjVerticalSplitscreen read back; dead jjOBJ get/set_lightType
  removed (lightType is a property). Rust stub table 18 -> 14.

## Timing, positions, visuals

- [x] 15. `onLevelLoad` timing. Done 2026-12-23 (st181, real vs both): order load (ticks 0), begin (0), then each tick
  `onPlayer()` before `onMain()` (both ports had it the other way: swapped); `jjGameTicks` already matched. Layer 8 tile
  changes in `onLevelLoad` show in the textured BG without `jjUpdateTexturedBG()` in real and both ports (st184; the
  rest of the look is JJ2's 8-bit fade, not copied). Left: real has the player at 0,0 in `onLevelLoad` (ports: start).
- [x] 16. Layer positions. Done 2026-12-23 (st181-st183): 0,0 until the first frame is drawn (`jjGameTicks` < 2) and
  always for layer 8 (textured or not); layers without tiles still have positions. Left: real gives where the layer
  was drawn last (a change shows a tick later), the ports the live value.
- [x] 17. Resolution at load. Done 2026-12-23: the coming view size from `onLevelLoad` on (C++ `UpdateVideoGlobals()`
  from the window size when the view isn't made yet; Rust `LevelLoader::view_size`); `cameraX/Y` 0,0 before the camera
  (real 0,0). C++ headless stays 0x0 (no view).
- [x] 18. Water. Done 2026-12-23: `jjWaterLayer` naming no layer 1-8 (MLLE's 99/999) draws no water (real st1999, both
  ports). Gradient (user OK'd 2026-12-23: desktop GL, D3D11 (run-time HLSL), Metal, Vita Cg, the software renderer and
  Rust; Vulkan too, rebuilt with a locally unpacked glslang and checked on RADV; the consoles keep their fixed tint): `jjSetWaterGradient` (3
  forms; no args = palette 176/207) and `jjResetWaterGradient` tint Resurrection's water from colour 1 at the surface to
  colour 2 at the bottom of the view (uniforms `uWaterColorTop/Bottom`, `ShadersVersion` 15; st190 C++ = Rust ~ real).
  `jjWaterLighting` (levels with a script only): NONE = lighting 100 with water in the level, GLOBAL = as before,
  LAGUNICUS (value 3) = lit above the water, below it `1 - (depth - 512) / 2048` by the player's depth (real st201-st212:
  no change to 500 px, ~half at 1600 px; ports ~0.48 at 1500). Left as a known difference: water drawn between layers
  for `jjWaterLayer` 2-8 (one pack, ezhydro = 7; Resurrection's water is one pass over the scene).
- [x] 19. TILEMENU on the inner surfaces. Checked 2026-12-23 (st192 INNERWINDOW, st193 INNERLAYER, fullSize): the same
  picture as real (placed by the view size); C++ = Rust on 98.8% of the compared area.
- [x] 20. `invincibility`/`blink`. Done 2026-12-23 (st187): negative while blinking counting up, positive with the
  shield counting down, negative writes give blinking protection (they took it away), `blink` its own counter (C++
  `_scriptBlink`, Rust `script_blink`) set with it by spawn/hurt blinking, `extendInvincibility` from |left| and
  positive. rs = cpp; real within 1-2 ticks (frames vs ticks). Left: after a hit real reads 0 for the ~45-tick hurt
  animation, then -210 (Resurrection protects from the hit on).
- [x] 21. Protection after a respawn. Done 2026-12-23 (st136): the death rolled the frame count back and the script's
  ticks (and the water's) with it, so no hook ran until the frames caught up; now moved back with them
  (`OnLevelReload()` / `script_event(Reload)`). The script sees -350 counting up; rs = cpp. Left: the ports respawn
  ~20 ticks sooner than real (Resurrection's death animation).

## Housekeeping

- [x] 22. jazz-otj GC warnings. Done 2026-12-23: a behavior class holding a handle to its preset (Jazz1::Enemy) is a
  cycle through jjOBJ the GC can't see; `~LevelScriptLoader()` now clears the behaviors of presets, script objects,
  natives and kept slots before the engine goes (600 frames: 0 warnings, was 4). C++ only.
- [x] 23. Re-convert. Done 2026-12-23: `Cache/Episodes/secretf` (converted 2026-12-08) moved to `$S/old-secretf` and
  re-converted by the game; st115 on Easter1 now has real's layer speeds (layer 6 0.04/0.01) and positions by real's
  formula at 720x405, rs = cpp. The angeltest fixtures (copies of two base levels) are only compared port to port.
- [x] 24. Final regression 2026-12-23: core 32, t03 identical, golden 0/83 (jj1w30l0 re-hashed for item 21), jj1 83,
  prince 8, monk 6, packs 66, game tests 18, verdicts 69/69, no GC warnings; s390x synced. Open from this list: none
  (item 18 finished 2026-12-23; water between layers stays a known difference).
