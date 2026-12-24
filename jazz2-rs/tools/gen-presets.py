#!/usr/bin/env python3
"""The values the real JJ2+ (6.6d) gives jjObjectPresets[], as its own scripts printed them in a level with every
event (jj2plus-presets.txt), as a table for the C++ oracle and the Rust port. Animations are kept as set + number."""
import os, re
T = os.path.dirname(os.path.abspath(__file__))
first, rows = {}, {}
for l in open(os.path.join(T, "jj2plus-presets.txt")):
    if l.startswith("S "):
        _, i, v = l.split(); first[int(i)] = int(v)
    elif l.startswith("P"):
        n, *f = l.split()
        rows[int(n[1:])] = dict(re.fullmatch(r"([a-z]+?)(true|false|-?[\d.]+(?:e-?\d+)?)", x).groups() for x in f)
# (sets of Anims.j2a without animations start where the next one does)
EMPTY = {33, 34, 35, 36, 37, 40, 54, 57, 63, 66, 69, 70, 81, 82, 92, 98, 111}
starts = sorted((v, k) for k, v in first.items() if v and k not in EMPTY)
def at(a):
    b = [x for x in starts if x[0] <= a]
    return (b[-1][1], a - b[-1][0]) if a and b else (255, 0)
def flt(v): return repr(float(v))
out = []
for i in range(256):
    r = rows[i]; g = lambda k: int(r[k])
    flags = sum(1 << n for n, k in enumerate(("tg", "fz", "bl", "tnt", "de", "sc")) if r[k] == "true")
    an, ka = at(g("an")), at(g("ka"))
    sp = at(g("sp")) if 1 <= i <= 16 else (255, g("sp"))
    out.append([g("en"), g("pt"), *an, g("ff"), g("fi"), g("dir"), g("lt"), g("li"), g("bh"), g("ph"), flags, *ka, *sp, g("as"), g("co"), g("ce"),
        flt(r["xs"]), flt(r["ys"]), flt(r["xa"]), flt(r["ya"]), g("ot"), g("beh"), g("no")])
FIELDS = [("energy", "i8"), ("points", "u16"), ("anim_set", "u8"), ("anim", "u8"), ("frame", "u8"), ("frame_id", "i8"), ("direction", "i8"), ("light_type", "u8"), ("light", "i8"),
    ("bullet_handling", "u8"), ("player_handling", "u8"), ("flags", "u8"), ("kill_set", "u8"), ("kill_anim", "u8"), ("special_set", "u8"), ("special", "i16"),
    ("anim_speed", "i8"), ("counter", "i16"), ("counter_end", "u8"), ("x_speed", "f32"), ("y_speed", "f32"), ("x_acc", "f32"), ("y_acc", "f32"), ("obj_type", "u8"), ("behavior", "u32"), ("no_hit", "u8")]
DOC = "`jjObjectPresets[]` of the real JJ2+ (made by tools/gen-presets.py)"
rs = f"//! {DOC}\n\npub struct Preset {{\n" + "".join(f"    pub {n}: {t},\n" for n, t in FIELDS) + "}\n\n"
rs += "/// `flags`\npub const TARGET: u8 = 1;\npub const FREEZABLE: u8 = 2;\npub const BLASTABLE: u8 = 4;\npub const TRIGGERS_TNT: u8 = 8;\npub const DEACTIVATES: u8 = 16;\npub const SCRIPTED_COLLISIONS: u8 = 32;\n\n"
rs += "#[rustfmt::skip]\npub const PRESETS: [Preset; 256] = {\n    macro_rules! p {\n        (" + ", ".join(f"$f{i}:expr" for i in range(len(FIELDS))) + ") => {\n            Preset { " + ", ".join(f"{n}: $f{i}" for i, (n, _) in enumerate(FIELDS)) + " }\n        };\n    }\n    [\n"
rs += "".join("        p!(" + ", ".join(map(str, r)) + f"), // {i}\n" for i, r in enumerate(out)) + "    ]\n};\n"
open(os.path.join(T, "../crates/jazz2-core/src/script/presets.rs"), "w").write(rs)
C = {"i8": "std::int8_t", "u8": "std::uint8_t", "i16": "std::int16_t", "u16": "std::uint16_t", "u32": "std::uint32_t", "f32": "float"}
camel = lambda n: "".join(x.capitalize() for x in n.split("_"))
h = f"#pragma once\n\n#include <cstdint>\n\nnamespace Jazz2::Scripting\n{{\n	/** @brief {DOC} */\n	struct ObjectPreset\n	{{\n"
h += "".join(f"		{C[t]} {camel(n)};\n" for n, t in FIELDS) + "	};\n\n	inline constexpr ObjectPreset ObjectPresets[256] = {\n"
h += "".join("		{ " + ", ".join(str(v) + ("f" if t == "f32" else "") for v, (_, t) in zip(r, FIELDS)) + f" }}, // {i}\n" for i, r in enumerate(out)) + "	};\n}\n"
open(os.path.join(T, "../../jazz2-resurrection-extended/Sources/Jazz2/Scripting/ObjectPresets.h"), "w").write(h)
print(len(out), "presets")
