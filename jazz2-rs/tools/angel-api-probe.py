#!/usr/bin/env python3
"""Writes a level script that touches every JJ2+ API the Legacy context registers, one call a frame, so a
run with JAZZ2_ANGEL_LOG=1 lists what the Rust host does not port ("level script: not ported: ...") and
jjPrint lines carry what each call returned (compare the C++ oracle's log).

Frame n of onMain() runs probe n; an exception ends only that frame's call. Calls that need a canvas run
from onDrawAmmo() the same way. Each probe first prints "probe N NAME" with jjDebug.

usage: tools/angel-api-probe.py OUT.j2as [--skip FILE]
  --skip FILE: probe names (one a line) to leave out, e.g. those the compiler rejected

The API comes from crates/jazz2-core/src/script/angel/jj2plus_api.rs (tools/gen-angel-api.py).
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
API = os.path.join(os.path.dirname(HERE), "crates/jazz2-core/src/script/angel/jj2plus_api.rs")

# an instance for each object type's methods
INSTANCE = {
    "jjPLAYER": "jjP",
    "jjOBJ": "jjObjects[probeObj]",
    "jjPAL": "jjPalette",
    "jjLAYER": "jjLayers[4]",
    "jjANIMSET": "jjAnimSets[ANIM::AMMO]",
    "jjANIMATION": "jjAnimations[jjAnimSets[ANIM::AMMO].firstAnim]",
    "jjANIMFRAME": "jjAnimFrames[jjAnimations[jjAnimSets[ANIM::AMMO].firstAnim].firstFrame]",
    "jjWEAPON": "jjWeapons[WEAPON::BLASTER]",
    "jjCHARACTER": "jjCharacters[CHAR::JAZZ]",
    "jjTILE": "jjTiles[1]",
    "jjPIXELMAP": "probePixels",
    "jjMASKMAP": "probeMask",
    "jjSTREAM": "probeStream",
    "jjRNG": "probeRng",
    "jjTEXTAPPEARANCE": "probeText",
    "jjPALCOLOR": "probeColour",
    "jjCANVAS": "canvas",
    "jjLAYERWARPHORIZON": "jjLayers[4].warpHorizon",
    "jjLAYERTUNNEL": "jjLayers[4].tunnel",
    "jjLAYERCYLINDER": "jjLayers[4].cylinder",
    "jjLAYERMENU": "jjLayers[4].menu",
    "jjLAYERTILEMENU": "jjLayers[4].tileMenu",
    "jjLAYERREFLECTION": "jjLayers[4].reflection",
    "jjBEHAVIOR": "jjObjectPresets[OBJECT::BOUNCERAMMO3].behavior",
}

INTS = {"int", "uint", "int8", "uint8", "int16", "uint16", "int32", "uint32", "int64", "uint64"}


def arg_value(t):
    """A harmless value for a parameter of type t, or None when the probe cannot make one"""
    t = t.strip()
    t = re.sub(r"\s*=.*$", "", t)  # default value
    words = t.replace("&in", "").replace("&out", "").replace("&inout", "").replace("&", "").split()
    words = [w for w in words if w not in ("const",)]
    if not words:
        return None
    ty = words[0]
    if ty.endswith("@") or (len(words) > 1 and words[1] == "@"):
        return "null"
    if ty in INTS:
        return "0"
    if ty in ("float", "double"):
        return "0"
    if ty == "bool":
        return "false"
    if ty in ("string", "::string"):
        return '""'
    if "::" in ty and not ty.startswith("::"):
        return f"{ty}(0)"
    if ty in INSTANCE and not ty == "jjCANVAS":
        return INSTANCE[ty]
    return None


def printable(t):
    t = t.replace("const ", "").strip()
    return t in INTS or t in ("float", "double", "bool", "string", "::string") or bool(re.match(r"^\w+::\w+$", t))


def show(expr, t):
    return f"jjPrint('= ' + {expr});" if printable(t) else f"{expr};"


def split_params(p):
    out, depth, cur = [], 0, ""
    for c in p:
        if c in "(<[":
            depth += 1
        elif c in ")>]":
            depth -= 1
        if c == "," and depth == 0:
            out.append(cur)
            cur = ""
        else:
            cur += c
    if cur.strip():
        out.append(cur)
    return out


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        sys.exit(2)
    out = sys.argv[1]
    skip = set()
    if "--skip" in sys.argv:
        skip = {l.strip() for l in open(sys.argv[sys.argv.index("--skip") + 1]) if l.strip()}
    src = open(API).read()
    funcs = src[src.index("pub const FUNCS"):src.index("pub const PROPS")]
    props = src[src.index("pub const PROPS"):src.index("pub const ENUMS")]
    main_probes, draw_probes, seen = [], [], set()

    def add(name, code, draw=False):
        if name in seen or name in skip:
            return
        seen.add(name)
        (draw_probes if draw else main_probes).append((name, code))

    for m in re.finditer(r'\(FuncKind::(\w+), "([^"]*)", "([^"]*)", "((?:[^"\\]|\\.)*)"\)', funcs):
        kind, ns, typ, decl = m.groups()
        if kind == "Ctor":
            continue
        mm = re.match(r"\s*(.*?)\s*(\w+)\s*\((.*)\)\s*(const)?\s*$", decl)
        if not mm:
            continue
        ret, name, params, _ = mm.groups()
        params = split_params(params)
        if name.startswith("opIndex") or name.startswith("op"):
            continue
        prefix = f"{ns}::" if ns else ""
        if typ:
            if typ not in INSTANCE:
                continue
            target = INSTANCE[typ] + "."
            label = f"{typ}::{name}"
        else:
            target = prefix
            label = f"{prefix}{name}"
        draw = typ == "jjCANVAS"
        if name.startswith("get_"):
            prop = name[4:]
            if len(params) == 1:
                a = arg_value(params[0])
                if a is None:
                    continue
                add(label, show(f"{target}{prop}[{a}]", ret), draw)
            elif not params:
                add(label, show(f"{target}{prop}", ret), draw)
            continue
        if name.startswith("set_"):
            prop = name[4:]
            label += "="
            if len(params) == 1:
                add(label, f"{target}{prop} = {target}{prop};", draw)
            elif len(params) == 2:
                a = arg_value(params[0])
                if a is None:
                    continue
                add(label, f"{target}{prop}[{a}] = {target}{prop}[{a}];", draw)
            continue
        args = []
        ok = True
        for p in params:
            if "=" in p:
                break  # leave the defaulted ones out
            v = arg_value(p)
            if v is None:
                ok = False
                break
            args.append(v)
        if not ok:
            continue
        call = f"{target}{name}({', '.join(args)})"
        add(label, show(call, ret) if ret not in ("void", "") else f"{call};", draw)

    for m in re.finditer(r'\("([^"]*)", "([^"]*)", "((?:[^"\\]|\\.)*)"\)', props):
        ns, typ, decl = m.groups()
        if typ:
            continue
        name = re.findall(r"\w+", decl)[-1]
        label = f"{ns + '::' if ns else ''}{name}"
        ty = decl.replace("const ", "").split()[0]
        full = f"{ns}::{name}" if ns else name
        add(label, show(full, ty))

    with open(out, "w") as f:
        f.write("// generated by tools/angel-api-probe.py: one JJ2+ API a frame\n")
        f.write("int probeObj = 0;\njjPIXELMAP probePixels(32, 32);\njjMASKMAP probeMask;\njjSTREAM probeStream;\n")
        f.write("jjRNG probeRng;\njjTEXTAPPEARANCE probeText;\njjPALCOLOR probeColour;\n")
        f.write("void onLevelBegin() {\n\tprobeObj = jjAddObject(OBJECT::BOUNCERAMMO3, jjP.xPos, jjP.yPos - 64);\n")
        f.write(f"\tjjPrint('probes {len(main_probes)} main, {len(draw_probes)} draw');\n}}\n")
        for fn_name, probes, extra in (("onMain()", main_probes, ""), ("onDrawAmmo(jjPLAYER@ p, jjCANVAS@ canvas)", draw_probes, "")):
            ret = "bool" if "Draw" in fn_name else "void"
            f.write(f"int {'drawN' if ret == 'bool' else 'mainN'} = 0;\n{ret} {fn_name} {{\n")
            n = "drawN" if ret == "bool" else "mainN"
            f.write(f"\tint k = {n}++;\n\tswitch (k) {{\n")
            for i, (label, code) in enumerate(probes):
                f.write(f"\tcase {i}: jjPrint('probe {i} {label}'); {code} break; // {label}\n")
            f.write("\t}\n")
            f.write("\treturn false;\n" if ret == "bool" else "")
            f.write("}\n")
    print(f"{out}: {len(main_probes)} main, {len(draw_probes)} draw probes")


main()
