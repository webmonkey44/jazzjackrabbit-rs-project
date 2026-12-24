#!/usr/bin/env python3
"""Writes crates/jazz2-core/src/script/samples.rs: the converted sound file of every SOUND::Sample number, read from
the C++ sample mapping (AnimSetMapping::GetSampleMapping() for The Secret Files, the version scripts see)."""
import os, re
HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "../../jazz2-resurrection-extended/Sources/Jazz2/Compatibility/AnimSetMapping.cpp")
s = open(SRC, encoding="utf-8-sig").read()
i = s.index("AnimSetMapping AnimSetMapping::GetSampleMapping(")
s = re.sub(r"//.*", "", s[i:s.index("\n\t}\n", i)])
VERSION = {"BaseGame": 1, "TSF": 2, "HH": 4, "CC": 8, "PlusExtension": 0x100, "SharewareDemo": 0x200, "All": 0xffff}
out, ordinal = [], 0
# the blocks: only `if (isFull) ... else ...` inside the general branch
stack = []
for line in s.split("\n")[1:]:
    t = line.strip()
    if re.match(r"if \(isFull\)", t): stack.append("run"); continue
    if t.startswith("} else {"): stack[-1] = "skip" if stack[-1] == "run" else "run"; continue
    if t.startswith("if (version == JJ2Version::PlusExtension)"): stack.append("skip"); continue
    if t.startswith("} else if (version != JJ2Version::Unknown)"): stack[-1] = "run"; continue
    if t.startswith("if ("): raise SystemExit("unknown condition: " + t)
    if t == "}": stack.pop(); continue
    if "skip" in stack: continue
    m = re.match(r"m\.(\w+)\((.*)\);", t)
    if not m: continue
    name, args = m.group(1), [a.strip() for a in m.group(2).split(",")] if m.group(2) else []
    vers = 0xffff
    if args and "JJ2Version::" in " ".join(args):
        k = next(i for i, a in enumerate(args) if "JJ2Version::" in a)
        vers = 0
        for v in re.findall(r"JJ2Version::(\w+)", args.pop(k)): vers |= VERSION[v]
    if name in ("Add", "DiscardItems") and not vers & VERSION["TSF"]: continue
    if name == "Add":
        category, item = (re.match(r'"([^"]*)"', a).group(1) if '"' in a else None for a in args[:2])
        if category and item: out.append((ordinal, category, item))
        ordinal += 1
    elif name in ("DiscardItems", "SkipItems"): ordinal += int(args[0])
    elif name != "NextSet": raise SystemExit("unknown call: " + t)
text = "//! Written by tools/gen-samples.py from the C++ sample mapping: do not edit.\n\n"
text += "/// `SOUND::Sample` number and its converted file under `Animations/` (without `.wav`)\npub const SAMPLES: [(u16, &str); %d] = [\n" % len(out)
text += "".join(f'    ({n}, "{c}/{i}"),\n' for n, c, i in out) + "];\n"
open(os.path.join(HERE, "../crates/jazz2-core/src/script/samples.rs"), "w").write(text)
print(len(out), "samples, last number", ordinal - 1)
