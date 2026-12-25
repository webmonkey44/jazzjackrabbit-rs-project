Jazz Jackrabbit 2 - Rust port of Jazz2 Resurrection Extended (v0.5)
====================================================================

The game's data files are NOT included. You need your own copy of Jazz
Jackrabbit 2 (version 1.2x).


Running
-------

Make a folder for the game with a folder named Source in it, and copy
the JJ2 files (the *.j2l, *.j2t, *.j2e, Anims.j2a, *.j2b ... files of
your JJ2 folder) into Source. Put jazz2-rs (Windows: jazz2-rs.exe) in
the game folder and start it there. On the first start it imports the
files from Source into Cache, as Jazz2 Resurrection does.

  jazz2-rs                      intro, then the main menu
  jazz2-rs prince/01_castle1    straight into a level
  jazz2-rs --dir GAME_FOLDER    the game folder from somewhere else
  jazz2-rs --help               every option

Online:
  jazz2-rs --connect HOST[:PORT]   join a JJ2 or JJ2+ server (original
                                   movement, as JJ2 players have)

The imported files stay in the game folder. Settings and progress go to
Jazz2.config in your config folder (Linux ~/.config/jazz2-extended-rs,
Windows %APPDATA%\jazz2-extended-rs), or in the game folder when a
Jazz2.config is already there (portable use).


Jazz Jackrabbit 1 levels (work in progress)
-------------------------------------------

The game converts the levels of Jazz Jackrabbit 1 (v1.3, Holiday Hare)
into JJ2 levels and plays them:

  jazz2-rs --converter               a window that finds your JJ1 folder
  jazz2-rs --convert-jj1 JJ1_FOLDER  the same from the command line

The converted levels run, but they do not yet play exactly like Jazz 1.
jj1to2 (jj1to2.exe) is the same converter on its own.


Debug log
---------

A copy of the program named jazz2-rs-debug (Windows: jazz2-rs-debug.exe)
writes jazz2-rs-debug-log.txt next to itself: the start-up details, every
message, a backtrace when the game panics, and how it ended. Send that
file with a bug report.


Also in this package
--------------------

  playbot          plays levels by itself and reports broken ones
  jjadmin          (Linux) runs and watches game servers, with a web
  jjadmin-console  page and an SSH console; see the docs in the
                   source repository

Linux: x86-64, glibc 2.17 or newer; SDL is built in. Windows: 64-bit,
Windows 8 or newer.

Source, documentation and licence (GPL-3.0):
https://github.com/webmonkey44/jazzjackrabbit-rs-project
