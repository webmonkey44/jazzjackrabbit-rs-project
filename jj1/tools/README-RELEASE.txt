Jazz Jackrabbit 1 (v1.3) - Rust port
====================================

This program plays Jazz Jackrabbit 1 natively, with the game's own logic
rewritten in Rust and checked against the original.

The game's data files are NOT included. You need your own copy of the
game: the folder with JAZZ.EXE, the LEVEL*, BLOCKS*, SPRITES*, SOUNDS*
and *.PSM files. The sound drivers (MDRV*.MUS) are not needed: they are
part of the Rust code too.

WHICH JAZZ.EXE
--------------

The program is the code of this file, rewritten:

  Jazz Jackrabbit version 1.3, Holiday Hare build
  JAZZ.EXE   239,616 bytes   dated 1995-09-28
  SHA-256    0e6a51b590d99d3063d850b83dc114eb0bacf0382fdc65bbe33c1d39ad56e0d4

These work too:

  Holiday Hare 1995 (GOG "HH95")   JAZZ.EXE       239,616 bytes
  CD-ROM build (GOG main game)     FILE0001.EXE   239,872 bytes
  shareware 1.0                    JAZZ.EXE       227,328 bytes

The added features work on all of them. The shareware runs on the v1.3
engine and looks like the shareware: its six episodes, and an episode it
does not have shows the ordering screen.

With the GOG release start the program in the main game folder: its
JAZZ.EXE is a launcher, and the program loads FILE0001.EXE itself. Other
files are refused at start with a list of the ones above.


Running
-------

The simplest way: copy jazzsdl.exe (Linux: jazzsdl or the AppImage) into your
Jazz Jackrabbit folder and start it there (double-click works). Or point
it at the folder from anywhere:

  Windows:  jazzsdl.exe --game "C:\Games\Jazz"
  Linux:    ./jazzsdl --game ~/games/jazz

In PowerShell or Cygwin, start a program in the current folder with its
path: .\jazzsdl.exe (PowerShell) or ./jazzsdl.exe (Cygwin); plain "jazzsdl.exe"
gives "command not found".

Saved games, high scores and settings go to the folder given with
--save (default: a folder named "save" in the current folder). The game
folder itself is never written to.

  --setup          the original-style setup screen (sound card, keys)
  --fullscreen     start fullscreen (Alt+Enter switches)
  --help           every option (display, aspect, zoom, sound, ...)

Optional extras in the setup screen (all off by default, so the game plays
exactly as the original): Video > Frame Rate "Smooth" (or a rate in Hz)
shows in-between pictures while scrolling, at your monitor's refresh - the
game itself still runs at its own speed, only the picture is smoother;
Input > Special Moves (Jazz 2 moves); Input > Keep Ammo On Death.


Running without JAZZ.EXE (optional)
-----------------------------------

The Rust game only needs the data inside JAZZ.EXE, not its code. To
extract it once:

  jazzsdl --extract "C:\Games\Jazz\JAZZ.EXE" save\jazz.dat

After that the game runs from save\jazz.dat even when the game folder
has no JAZZ.EXE (or use --data FILE). If some rarely used part of the
game still needs the original code, the game stops and says so; run it
with JAZZ.EXE present in that case.


System requirements
-------------------

  jazzsdl-*-win7-x64     Windows 7 64-bit or later
  jazzsdl-*-win10-x64    Windows 10 64-bit or later
  jazzsdl-*-x86_64.AppImage  64-bit Linux with glibc 2.17 or later (most
                      distributions since 2014); X11 or XWayland, ALSA
                      (PulseAudio / PipeWire through their ALSA plugins)
  jazzsdl-*-linux-x64    64-bit Linux with glibc 2.43 or later (built on
                      Debian testing; use the AppImage elsewhere)


Text-mode font
--------------

The built-in text-mode font is Uni2-VGA16 from console-setup
(u_vga16.bdf):

Copyright © 2000, 2001 by Dmitry Bolkhovityanov.  All Rights Reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is fur-
nished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FIT-
NESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.  IN NO EVENT SHALL THE
XFREE86 PROJECT BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CON-
NECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

