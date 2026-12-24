#!/usr/bin/env python3
"""Gives the JJ2+ constants of the C++ oracle's JJ2PlusDefinitions.h the values the real JJ2+ (6.6d) has, as its own
scripts printed them (jj2plus-enums.txt). BEHAVIOR values are left alone: there they are addresses in the game."""
import re, os, sys
T = os.path.dirname(os.path.abspath(__file__))
D = os.path.join(T, "../../jazz2-resurrection-extended/Sources/Jazz2/Scripting/")
real = dict(l.split() for l in open(os.path.join(T, "jj2plus-enums.txt")) if l.strip())
want, ns, lits = {}, "", 0
src = open(D + "LevelScriptLoader.cpp").read()
def reg(m):
    global ns, lits
    if m[1] is not None:
        ns = m[1]; return m[0]
    key = (ns + "::" if ns else "") + m[3]
    if ns == "BEHAVIOR" or key not in real: return m[0]
    v = m[4].strip()
    if re.fullmatch(r"-?\d+", v):
        if int(v) != int(real[key]): lits += 1; return m[2] + real[key] + ")"
        return m[0]
    if v in want and want[v] != real[key]: print("CONFLICT", v, want[v], real[key], key)
    want.setdefault(v, real[key]); return m[0]
new = re.sub(r'SetDefaultNamespace\("(\w*)"\)|(RegisterEnumValue\("\w+", "(\w+)", )([^)]*(?:\([^)]*\))?[^)]*)\)', reg, src)
open(D + "LevelScriptLoader.cpp", "w").write(new)
h = open(D + "JJ2PlusDefinitions.h").read(); done = set()
def enum(m):
    body = m[2]
    def one(c):
        if c[2] in want: done.add(c[2]); return f"{c[1]}{c[2]} = {want[c[2]]}"
        return c[0]
    return m[1] + re.sub(r"(^\s*|,\s*)([A-Za-z_]\w*)(?:\s*=\s*[^,\n}]+)?", one, body, flags=re.M) + "}"
h2 = re.sub(r"(\benum\b(?:\s+class)?\s*\w*\s*(?::\s*[\w:]+\s*)?\{)([^}]*)\}", enum, h)
open(D + "JJ2PlusDefinitions.h", "w").write(h2)
print(len(want), "constants,", len(done), "set in enums,", lits, "literals; not in an enum:", sorted(set(want) - done)[:40])
