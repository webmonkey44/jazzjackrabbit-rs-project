#!/usr/bin/env python3
"""List unported functions whose callees are all ported (or none), smallest first.
Ported = the binary's hook table (JAZZ_PORT_LIST=1)."""
import json, re, glob, sys
F = {f['name']: f for f in json.load(open('analysis/v13/functions.json'))}
import subprocess, os
out = subprocess.run(['./target/release/jazz'], timeout=10, env=dict(os.environ, JAZZ_PORT_LIST='1'), capture_output=True, text=True).stdout
done = {l.split()[0] for l in out.splitlines() if l.startswith('seg')}
tot = sum(f['insns'] for f in F.values())
pd = sum(F[n]['insns'] for n in done if n in F)
print('ported %d/%d funcs, %d/%d insns (%.1f%%)' % (len([n for n in done if n in F]), len(F), pd, tot, 100 * pd / tot))
seg10 = lambda n: n.startswith('seg10_')
rdy = []
for n, f in F.items():
    if n in done: continue
    pend = [c for c in f['callees'] if c not in done and c in F and c != n and not seg10(c)]
    if not pend:
        rdy.append((f['insns'], n, len(f['callers']), f['indirect']))
lim = int(sys.argv[1]) if len(sys.argv) > 1 else 40
for i, n, c, ind in sorted(rdy)[:lim]:
    print('%-12s insns=%4d callers=%d%s' % (n, i, c, ' INDIRECT' if ind else ''))
