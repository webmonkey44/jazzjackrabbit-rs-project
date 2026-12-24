#!/usr/bin/env python3
"""Generates crates/jazz2-core/src/script/angel/jj2plus_api.rs from the C++ oracle's
Scripting/LevelScriptLoader.cpp: every registration the "Legacy" (.j2as) context makes, in order, with the
C++ enum constants it names evaluated from JJ2PlusDefinitions.h.

usage: tools/gen-angel-api.py [path to jazz2-resurrection-extended]
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SRC = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(ROOT), "jazz2-resurrection-extended")
SCRIPTING = os.path.join(SRC, "Sources/Jazz2/Scripting")
OUT = os.path.join(ROOT, "crates/jazz2-core/src/script/angel/jj2plus_api.rs")


def strip_comments(s):
    out = []
    i = 0
    n = len(s)
    while i < n:
        c = s[i]
        if c == '"' or c == "'":
            j = i + 1
            while j < n and s[j] != c:
                j += 2 if s[j] == "\\" else 1
            out.append(s[i:j + 1])
            i = j + 1
        elif s.startswith("//", i):
            j = s.find("\n", i)
            i = n if j < 0 else j
        elif s.startswith("/*", i):
            j = s.find("*/", i + 2)
            out.append(" ")
            i = n if j < 0 else j + 2
        else:
            out.append(c)
            i += 1
    return "".join(out)


def cpp_enums(text):
    """Every `enum [class] Name [: type] { a, b = expr, ... }` constant: name -> value"""
    vals = {}
    for m in re.finditer(r"\benum\b(?:\s+class)?\s*(\w*)\s*(?::\s*[\w:]+\s*)?\{([^}]*)\}", text):
        nxt = 0
        for item in m.group(2).split(","):
            item = item.strip()
            if not item:
                continue
            if "=" in item:
                name, expr = [x.strip() for x in item.split("=", 1)]
                nxt = eval_expr(expr, vals)
            else:
                name = item
            vals[name] = nxt
            nxt += 1
    return vals


def eval_expr(expr, vals):
    e = re.sub(r"\b(\w+)::(\w+)\b", r"\2", expr.strip())
    e = re.sub(r"(\b0x[0-9A-Fa-f]+|\b\d+)[uUlL]+\b", r"\1", e)
    e = re.sub(r"\((?:std::)?u?int\d+_t\)|\((?:unsigned )?int\)", "", e)
    e = e.replace("std::", "")

    def name(m):
        w = m.group(0)
        if w in vals:
            return str(vals[w])
        if w in ("true", "false"):
            return "1" if w == "true" else "0"
        raise KeyError(w)
    e = re.sub(r"\b[A-Za-z_]\w*\b", name, e)
    return int(eval(e, {"__builtins__": {}}))


def calls(text):
    """`engine->RegisterX(args)` and `engine->SetDefaultNamespace(...)`, in order: (method, [args])"""
    for m in re.finditer(r"\bengine->(\w+)\s*\(", text):
        i = m.end()
        depth = 1
        args = []
        cur = []
        while depth:
            c = text[i]
            if c == '"':
                j = i + 1
                while text[j] != '"':
                    j += 2 if text[j] == "\\" else 1
                cur.append(text[i:j + 1])
                i = j + 1
                continue
            if c in "([{":
                depth += 1
            elif c in ")]}":
                depth -= 1
                if not depth:
                    break
            if c == "," and depth == 1:
                args.append("".join(cur).strip())
                cur = []
            else:
                cur.append(c)
            i += 1
        args.append("".join(cur).strip())
        yield m.group(1), args


def lit(a):
    """A C++ string literal argument (adjacent literals joined)"""
    parts = re.findall(r'"((?:[^"\\]|\\.)*)"', a)
    if not parts:
        return None
    return "".join(parts).replace('\\"', '"')


def stub_return(impl, arg):
    """If the C++ function `arg` names is only `noop();` (+ `return LITERAL;`), the literal ("" if none)"""
    # (asMETHOD/asFUNCTION, or the C++'s JJ_METHOD/JJ_FN macros around them, which also give generic thunks)
    m = re.search(r"(?:asMETHOD|JJ_METHOD)(?:PR)?\s*\(\s*(\w+)\s*,\s*(\w+)", arg)
    if m:
        names = [m.group(1) + "::" + m.group(2)]
    else:
        m = re.search(r"(?:asFUNCTION|JJ_FN|JJ_OBJLAST)(?:PR)?\s*\(\s*([\w:]+)", arg)
        if not m:
            return None
        names = [m.group(1), m.group(1).split("::")[-1]]
    for name in names:
        bodies = []
        for d in re.finditer(r"(?<![\w:])" + re.escape(name) + r"\s*\([^)]*\)\s*(?:const\s*)?\{", impl):
            i = j = d.end()
            depth = 1
            while depth:
                depth += {"{": 1, "}": -1}.get(impl[j], 0)
                j += 1
            bodies.append(re.sub(r"\s+", " ", impl[i:j - 1]).strip())
        if not bodies:
            continue
        # overloaded C++ functions (asFUNCTIONPR) would need their parameter lists matched: only take agreeing ones
        rets = set()
        for b in bodies:
            m = re.fullmatch(r"noop\(\);(?: return (0|0\.0f|false|true|\{\});)?", b)
            if not m:
                return None
            rets.add(m.group(1) or "")
        return rets.pop() if len(rets) == 1 else None
    return None


def rs(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    loader = strip_comments(open(os.path.join(SCRIPTING, "LevelScriptLoader.cpp"), encoding="utf-8", errors="replace").read())
    defs = strip_comments(open(os.path.join(SCRIPTING, "JJ2PlusDefinitions.h"), encoding="utf-8", errors="replace").read())
    consts = cpp_enums(defs)
    header = strip_comments(open(os.path.join(SCRIPTING, "LevelScriptLoader.h"), encoding="utf-8", errors="replace").read())
    for m in re.finditer(r"constexpr\s+[\w:]+\s+(\w+)\s*=\s*([^;]+);", header):
        try:
            consts[m.group(1)] = eval_expr(m.group(2), consts)
        except Exception:  # noqa: BLE001
            pass
    start = loader.index("void LevelScriptLoader::RegisterLegacyFunctions")
    end = loader.index("void LevelScriptLoader::RegisterStandardFunctions")
    body = loader[start:end]

    ns = ""
    types = []  # (name, value_type)
    type_index = {}
    funcs = []  # (kind, ns, type, decl): kind = func / method / ctor
    targets = {}  # function index -> the C++ function argument (asFUNCTION(...) / asMETHOD(...))
    props = []  # (ns, type, decl)
    enums = []  # [ns, name, [(value name, value)]]
    enum_index = {}
    funcdefs = []
    interfaces = {}  # name -> [method decls]
    skipped = []
    for meth, args in calls(body):
        if meth == "SetDefaultNamespace":
            ns = lit(args[0]) or ""
        elif meth == "RegisterObjectType":
            name = lit(args[0])
            # (a particle's members are views of the particle, not values of their own)
            value = "asOBJ_VALUE" in args[2] and not name.startswith("jjPARTICLE")
            type_index[name] = len(types)
            types.append((name, value))
        elif meth == "RegisterObjectProperty":
            props.append((ns, lit(args[0]), lit(args[1])))
        elif meth == "RegisterObjectMethod":
            funcs.append(("method", ns, lit(args[0]), lit(args[1])))
            targets[len(funcs) - 1] = args[2]
        elif meth == "RegisterObjectBehaviour":
            if args[1] in ("asBEHAVE_CONSTRUCT", "asBEHAVE_FACTORY"):
                funcs.append(("ctor", ns, lit(args[0]), lit(args[2])))
        elif meth == "RegisterGlobalFunction":
            funcs.append(("func", ns, "", lit(args[0])))
            targets[len(funcs) - 1] = args[1]
        elif meth == "RegisterGlobalProperty":
            props.append((ns, "", lit(args[0])))
        elif meth == "RegisterEnum":
            key = (ns, lit(args[0]))
            if key not in enum_index:
                enum_index[key] = len(enums)
                enums.append([ns, key[1], []])
        elif meth == "RegisterEnumValue":
            key = (ns, lit(args[0]))
            try:
                v = eval_expr(args[2], consts)
            except Exception as e:  # noqa: BLE001
                skipped.append(f"enum value {key[1]}::{lit(args[1])} = {args[2]} ({e})")
                continue
            enums[enum_index[key]][2].append((lit(args[1]), v))
        elif meth == "RegisterFuncdef":
            funcdefs.append((ns, lit(args[0])))
        elif meth == "RegisterInterface":
            interfaces[lit(args[0])] = []
        elif meth == "RegisterInterfaceMethod":
            interfaces[lit(args[0])].append(lit(args[1]))
        else:
            skipped.append(f"{meth}({', '.join(args)[:80]})")

    # `dictionary` (RegisterDictionary.cpp, by hand: its values have a type of their own in the C++, here they
    # are whatever was stored)
    types.append(("dictionary", False))
    funcs.append(("ctor", "", "dictionary", "dictionary@ f()"))
    for d in ("dictionary &opAssign(const dictionary &in)", "void set(const string &in, const ?&in)", "bool get(const string &in, ?&out) const",
              "bool exists(const string &in) const", "bool isEmpty() const", "uint getSize() const", "bool delete(const string &in)", "void deleteAll()",
              "array<string>@ getKeys() const", "? &opIndex(const string &in)", "bool empty() const", "uint size() const", "void erase(const string &in)", "void clear()"):
        funcs.append(("method", "", "dictionary", d))

    out = []
    w = out.append
    w("//! The JJ2+ API as the C++ oracle registers it for `.j2as` scripts (the \"Legacy\" context of")
    w("//! `Scripting/LevelScriptLoader.cpp`), generated by `tools/gen-angel-api.py`: do not edit.")
    w("//! A function's id is its index in [`FUNCS`], a property's its index in [`PROPS`].")
    w("")
    w("#![allow(clippy::all)]")
    w("")
    w("/// Object types: name, whether it is a value type")
    w("pub const TYPES: &[(&str, bool)] = &[")
    for n, v in types:
        w(f"    ({rs(n)}, {'true' if v else 'false'}),")
    w("];")
    w("")
    w("#[derive(Clone, Copy, Debug, PartialEq, Eq)]")
    w("pub enum FuncKind {")
    w("    Global,")
    w("    Method,")
    w("    Ctor,")
    w("}")
    w("")
    w("/// Functions: kind, namespace, object type (\"\" for a global one), declaration")
    w("pub const FUNCS: &[(FuncKind, &str, &str, &str)] = &[")
    k = {"func": "FuncKind::Global", "method": "FuncKind::Method", "ctor": "FuncKind::Ctor"}
    for kind, n, t, d in funcs:
        w(f"    ({k[kind]}, {rs(n)}, {rs(t)}, {rs(d)}),")
    w("];")
    w("")
    w("/// Properties: namespace, object type (\"\" for a global one), declaration")
    w("pub const PROPS: &[(&str, &str, &str)] = &[")
    for n, t, d in props:
        w(f"    ({rs(n)}, {rs(t)}, {rs(d)}),")
    w("];")
    w("")
    w("/// Enums: namespace, name, values")
    w("pub const ENUMS: &[(&str, &str, &[(&str, i64)])] = &[")
    for n, name, vals in enums:
        w(f"    ({rs(n)}, {rs(name)}, &[")
        for vn, vv in vals:
            w(f"        ({rs(vn)}, {vv}),")
        w("    ]),")
    w("];")
    w("")
    w("/// Funcdefs: namespace, declaration")
    w("pub const FUNCDEFS: &[(&str, &str)] = &[")
    for n, d in funcdefs:
        w(f"    ({rs(n)}, {rs(d)}),")
    w("];")
    w("")
    impl = strip_comments(open(os.path.join(SCRIPTING, "JJ2PlusDefinitions.cpp"), encoding="utf-8", errors="replace").read())
    # (functions returning a reference stay out: the C++ hands back a dummy to write through)
    stubs = [(i, r) for i, a in sorted(targets.items()) if "&" not in funcs[i][3].split("(")[0] and (r := stub_return(impl, a)) is not None]
    w("/// Functions the C++ implements as `noop()` stubs: index into [`FUNCS`], what they return as C++")
    w("/// source (\"\" for nothing, `{}` for a default-constructed value)")
    w("pub const STUBS: &[(u16, &str)] = &[")
    for i, r in stubs:
        w(f"    ({i}, {rs(r)}),")
    w("];")
    w("")
    w("/// The registered interfaces, as script source compiled ahead of the level's script")
    prelude = "".join(f"interface {n} {{ " + "".join(f"{m}; " for m in ms) + "} " for n, ms in interfaces.items())
    w(f"pub const PRELUDE: &str = {rs(prelude)};")
    w("")
    open(OUT, "w").write("\n".join(out))
    print(f"{OUT}: {len(types)} types, {len(funcs)} functions, {len(props)} properties, {len(enums)} enums ({sum(len(e[2]) for e in enums)} values), {len(funcdefs)} funcdefs, {len(interfaces)} interfaces, {len(stubs)} stubs")
    for s in skipped:
        print("skipped:", s)


if __name__ == "__main__":
    main()
