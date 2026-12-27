"""JJ1 level geometry from the converter's view of the original files
(jj1to2 grid --pixels: 4x4-pixel blocks, '.' = free)."""
import os, re, subprocess
ROOT = os.path.expanduser('~/reverse/jazz14Sdl')
J = ROOT + '/jj2/jazz2-extended-rs/target/release/jj1to2'


def blocks(game, world, level):
    out = subprocess.run([J, 'grid', game, str(world), str(level), '0', '0', '255', '63', '--pixels'],
                         capture_output=True, text=True).stdout
    m = set(); y = -1; r = 0; w = 0
    for line in out.splitlines():
        mm = re.match(r'\s*(\d+) (.*)', line)
        if mm and '|' in line:
            y = int(mm.group(1)); r = 0; body = mm.group(2)
        elif line.startswith('     ') and '|' in line:
            r += 1; body = line.strip()
        else:
            continue
        cells = body.split('|')[:-1]
        w = max(w, len(cells))
        for x, c in enumerate(cells):
            for i, ch in enumerate(c):
                if ch != '.':
                    m.add((x * 8 + i, y * 8 + r))
    return m, w, (y + 1)


def spots(m, wcells, hcells, step=8):
    """Player x (E184) and a drop y: the 16-pixel body (x+12..x+27) free
    for 32 rows above a floor found within 3 cells below the warp."""
    out = []
    H = hcells * 8
    for x in range(0, wcells * 32 - 32, step):
        cols = range((x >> 2) + 3, (x >> 2) + 7)
        free_run = 0
        for by in range(H):
            if all((c, by) not in m for c in cols):
                free_run += 1
                continue
            if free_run >= 9:      # 36 px of air above this floor block
                top = by * 4 - 0x20 - 4          # feet 4 px above the floor
                out.append((x, top - 8))
            free_run = 0
    return out
