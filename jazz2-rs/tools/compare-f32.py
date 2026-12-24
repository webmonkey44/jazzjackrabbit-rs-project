#!/usr/bin/env python3
"""Compares two raw interleaved stereo float32 renders: tools/compare-f32.py A.f32 B.f32 [RATE]
Prints the frame counts, the max abs difference, the first differing frame and per-second peak errors."""
import sys, struct, array
a = array.array('f'); a.frombytes(open(sys.argv[1], 'rb').read())
b = array.array('f'); b.frombytes(open(sys.argv[2], 'rb').read())
rate = int(sys.argv[3]) if len(sys.argv) > 3 else 44100
print(f'frames: {len(a)//2} vs {len(b)//2}')
n = min(len(a), len(b))
first = None; maxd = 0.0; per_sec = {}
for i in range(n):
    d = abs(a[i] - b[i])
    if d > 1e-6 and first is None:
        first = i
    if d > maxd:
        maxd = d
    s = (i // 2) // rate
    if d > per_sec.get(s, 0.0):
        per_sec[s] = d
print(f'max abs diff {maxd:.3g}', f'first diff at frame {first//2} ({first//2/rate:.3f} s) ch {first%2}: {a[first]:.6f} vs {b[first]:.6f}' if first is not None else 'identical')
print('per-second peak diff:', ' '.join(f'{per_sec[s]:.2g}' for s in sorted(per_sec)))
