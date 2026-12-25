# Reverse-engineering map of JAZZ.EXE v1.3 (Holiday Hare)

JAZZ.EXE is a 16-bit protected-mode NE program (Borland Pascal with the RTM
DOS extender): ten code segments, one data segment (DGROUP).

  names.json            names given to routines (segN_OFF) and globals
                        (g_0xOFF, DGROUP offsets)
  v13/functions.json    every routine found: segment, start and end offset,
                        instruction count, returns, callers and callees,
                        imports, globals, I/O ports and interrupts it uses
  v13/ne_layout.txt     the NE header, segment table and imports
  cd/, sw/              the same routine list for the CD build
                        (FILE0001.EXE) and the shareware build, and
                        vermap.txt: each routine matched to Holiday Hare
                        (same / changed / gone / new; tools/vermap.py)
  cd/extra.txt          what tools/relayout.py needs beyond that: a
                        routine only reached by pointer, a moved variable

The CD build runs in the Holiday Hare layout: tools/relayout.py writes
src/baseline/layout/cd.txt (offsets only) and checks that every shared
routine comes out byte-equal to Holiday Hare.

The disassembly listings are not included: they are the game's own code.
Make them from your copy of JAZZ.EXE:

  tools/nedump.py JAZZ.EXE              NE header and segments
  tools/nedis.py JAZZ.EXE SEG [START] [LEN]
                                        one segment, with relocations named
  tools/drvdis.py DRIVER.MUS [START END]
                                        a MASI sound driver

How a routine went from this map into Rust, and how each one was checked
against the original running beside it, is in ../NOTES.md
("Decompilation workflow", "Verification stack", "Decompile status").
