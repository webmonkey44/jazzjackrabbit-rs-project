//! Pure scripts compiled and run: AngelScript's typing and arithmetic rules

use super::compile::Compiler;
use super::types::*;
use super::vm::{Host, Vm};

struct NoHost;

impl Host for NoHost {
    fn call(&mut self, _: usize, _: Option<&Value>, _: &mut [Value]) -> Result<Value, Exception> {
        Err(Exception("no host".into()))
    }
    fn get(&mut self, _: usize, _: Option<&Value>) -> Result<Value, Exception> {
        Err(Exception("no host".into()))
    }
    fn set(&mut self, _: usize, _: Option<&Value>, _: Value) -> Result<(), Exception> {
        Err(Exception("no host".into()))
    }
}

/// Compiles `src` and calls its `main()`
fn run(src: &str) -> Result<Value, Exception> {
    let decls = super::parser::parse(src).unwrap_or_else(|e| panic!("parse: {e}"));
    let m = Compiler::new(&Registry::default()).compile(&decls).unwrap_or_else(|e| panic!("compile: {e}"));
    let mut globals: Vec<Value> = m.globals.iter().map(|(_, dt)| Value::default_for(dt)).collect();
    let mut host = NoHost;
    let mut vm = Vm::new(&m, &mut globals, &mut host);
    if let Some(i) = m.init {
        vm.call(i, None, Vec::new())?;
    }
    let f = m.funcs.iter().position(|f| f.name == "main").expect("main");
    vm.call(f, None, Vec::new())
}

fn int(src: &str) -> i64 {
    run(src).expect("ran").as_i64()
}

fn string(src: &str) -> String {
    match run(src).expect("ran") {
        Value::Str(s) => s.to_string(),
        v => panic!("not a string: {v:?}"),
    }
}

#[test]
fn literals_and_promotion() {
    // a hex literal is a uint: comparing it with -1 compares as uint
    assert_eq!(int("bool main() { return 0xFFFFFFFF == -1; }"), 1);
    // an int variable with a uint constant: int arithmetic
    assert_eq!(int("int main() { int a = -6; return a / 0x2; }"), -3);
    // two uint: unsigned division
    assert_eq!(int("int64 main() { uint a = 0xFFFFFFFE; return a / 2; }"), 0x7FFF_FFFF);
    // `>>` is logical, `>>>` arithmetic
    assert_eq!(int("int main() { int a = -8; return a >> 1; }"), 0x7FFF_FFFC);
    assert_eq!(int("int main() { int a = -8; return a >>> 1; }"), -4);
    // a constant division by zero folds to 0; at run time it throws
    assert_eq!(int("int main() { return 5 / 0; }"), 0);
    assert!(run("int main() { int z = 0; return 5 / z; }").is_err());
    // uint8 wraps
    assert_eq!(int("int main() { uint8 b = 250; b += 10; return b; }"), 4);
    // float vs double constant: float
    assert_eq!(int("int main() { float f = 0.1f; return f * 10.0 == 1.0f ? 1 : 0; }"), 1);
}

#[test]
fn strings() {
    assert_eq!(string("string main() { return \"a\" + 1 + 2.5f; }"), "a12.5");
    assert_eq!(string("string main() { string s = \"hello\"; s.insert(0, \">\"); return s.substr(0, 3) + s.length(); }"), ">he6");
    assert_eq!(string("string main() { return formatInt(42, \"0\", 5); }"), "00042");
}

#[test]
fn control_flow() {
    assert_eq!(int("int main() { int s = 0; for (int i = 0; i < 10; i++) { if (i == 7) break; if (i % 2 == 1) continue; s += i; } return s; }"), 12);
    assert_eq!(
        int("int main() { int r = 0; for (int i = 0; i < 4; i++) switch (i) { case 0: r += 1; case 1: r += 10; break; default: r += 100; } return r; }"),
        221
    );
    assert_eq!(int("int main() { int i = 0; do { i += 3; } while (i < 10); return i; }"), 12);
}

#[test]
fn classes_and_arrays() {
    let src = r#"
        interface Shape { int area(); }
        class Base : Shape {
            int w = 2;
            int h;
            Base() { h = 3; }
            Base(int x) { h = x; }
            int area() { return w * h; }
        }
        class Square : Base {
            Square(int s) { super(s); w = s; }
            int area() override { return Base::area() + 1; }
        }
        int sum(array<Shape@>@ a) { int t = 0; for (uint i = 0; i < a.length(); i++) t += a[i].area(); return t; }
        int main() {
            array<Shape@> list = { Base(), Square(4) };
            Base b;
            Base c = b;     // a copy
            c.w = 100;
            array<int> xs = {3, 1, 2};
            xs.sortAsc();
            xs.insertLast(9);
            return sum(list) * 1000 + b.w * 10 + xs[0] + xs[3];
        }
    "#;
    // 6 + 17 = 23; b.w stays 2
    assert_eq!(int(src), 23_000 + 20 + 1 + 9);
}

#[test]
fn handles_enums_funcdefs() {
    let src = r#"
        enum Kind { A, B = 5, C }
        funcdef int OP(int);
        int twice(int x) { return x * 2; }
        class Node { Node@ next; int v; }
        int main() {
            OP@ f = twice;
            Node a; a.v = 1;
            Node b; b.v = 2;
            @a.next = b;
            b.v = 7;
            int k = C;
            return f(a.next.v) * 100 + k + (a.next is b ? 1000 : 0);
        }
    "#;
    assert_eq!(int(src), 1000 + 1400 + 6);
}

#[test]
fn out_params_and_globals() {
    let src = r#"
        const int K = 3 * 4;
        int counter = K + 1;
        void split(int v, int &out hi, int &out lo) { hi = v / 10; lo = v % 10; }
        int main() {
            int h, l;
            split(47, h, l);
            counter++;
            return h * 100 + l * 10 + counter;
        }
    "#;
    assert_eq!(int(src), 400 + 70 + 14);
}

/// Every `.j2as` of the test content compiles against the JJ2+ API (skipped when the content is not there)
#[test]
fn content_scripts_compile() {
    // the compiler recurses per nested expression: give it the 8 MB the game's main thread has, not a test thread's 2 MB
    std::thread::Builder::new().stack_size(8 << 20).spawn(content_scripts_compile_body).expect("thread").join().expect("content scripts");
}

fn content_scripts_compile_body() {
    let Some(home) = std::env::var_os("HOME") else { return };
    let base = std::path::Path::new(&home).join("reverse/jazz14Sdl/jj2");
    let dirs = [base.join("test/linux-dev/Source"), base.join("jazz2-resurrection-extended/Sources/Jazz2/Tests/Level")];
    let reg = super::jj2plus::registry();
    let warnings = Compiler::new(&reg).warnings;
    for w in &warnings {
        eprintln!("api: {w}");
    }
    let mut failed = Vec::new();
    let mut count = 0;
    for dir in &dirs {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("j2as"))).collect();
        files.sort();
        for f in files {
            count += 1;
            let mut read = |n: &str| std::fs::read(dir.join(n)).ok().map(|b| super::types::text(&b));
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            let Some(src) = super::jj2plus::preprocess(&name, &mut read) else {
                failed.push(format!("{name}: an include is missing"));
                continue;
            };
            let decls = match super::parser::parse(&src) {
                Ok(d) => d,
                Err(e) => {
                    failed.push(format!("{name}: parse: {e}"));
                    continue;
                }
            };
            if let Err(e) = Compiler::new(&reg).compile(&decls) {
                let line = src.lines().nth(e.line.saturating_sub(1) as usize).unwrap_or("").trim();
                failed.push(format!("{name}: {e}\n    {line}"));
            }
        }
    }
    // MLLE 1.8 uses `jjCOLORMAP`, which the C++ does not register either (the oracle rejects it the same way)
    failed.retain(|f| !(f.starts_with("_pt.j2as") && f.contains("unknown type jjCOLORMAP")));
    assert!(failed.is_empty(), "{} of {count} scripts failed (api warnings: {}):\n{}", failed.len(), warnings.len(), failed.join("\n"));
}

/// What the C++ oracle's AngelScript rejects in the JJ2+ API (checked against it with `angeltest/t03`)
#[test]
fn jj2plus_rejects() {
    let reg = super::jj2plus::registry();
    let compiles = |src: &str| {
        let decls = super::parser::parse(src).expect("parse");
        Compiler::new(&reg).compile(&decls).is_ok()
    };
    assert!(compiles("void onMain() { jjP.xAcc = 1.5; float f = jjP.yOrg; jjP.lives = 3; int b = jjP.ballTime; }"));
    // `xOrg`/`yOrg` are writable (as in real JJ2+; `threedrealms` sets them), `rolling` is not registered (its AS name is `ballTime`)
    assert!(compiles("void onMain() { jjP.yOrg = 99.0; jjP.xOrg = 1.0; }"));
    assert!(!compiles("void onMain() { int r = jjP.rolling; }"));
}

/// Compiles every script under `ANGEL_PACKS/<pack>/` (community scripts, not shipped) and prints the verdicts,
/// to compare with the C++ oracle's: `ANGEL_PACKS=DIR cargo test -p jazz2-core pack_scripts -- --ignored --nocapture`
#[test]
#[ignore]
fn pack_scripts() {
    let Some(root) = std::env::var_os("ANGEL_PACKS") else { return };
    let reg = super::jj2plus::registry();
    let mut packs: Vec<_> = std::fs::read_dir(root).expect("ANGEL_PACKS").flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    packs.sort();
    for dir in packs {
        let names: Vec<String> = std::fs::read_dir(&dir).expect("pack").flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        let mut scripts: Vec<&String> = names.iter().filter(|n| n.to_ascii_lowercase().ends_with(".j2as")).collect();
        scripts.sort();
        for name in scripts {
            let mut read = |n: &str| {
                let n = names.iter().find(|x| x.eq_ignore_ascii_case(n))?;
                std::fs::read(dir.join(n)).ok().map(|b| super::types::text(&b))
            };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let src = super::jj2plus::preprocess(name, &mut read).ok_or("missing include".to_string())?;
                let at = |line: u32| src.lines().nth(line.saturating_sub(1) as usize).unwrap_or("").trim().to_string();
                if std::env::var("ANGEL_DUMP").is_ok_and(|d| *name == d) {
                    eprintln!("{src}");
                }
                let decls = super::parser::parse(&src).map_err(|e| format!("parse: {e} | {}", at(e.line)))?;
                Compiler::new(&reg).compile(&decls).map(|_| ()).map_err(|e| format!("{e} | {}", at(e.line)))
            }));
            let v = match r {
                Ok(Ok(())) => "ok".to_string(),
                Ok(Err(e)) => format!("FAIL {e}"),
                Err(_) => "PANIC".to_string(),
            };
            println!("@{}/{name}\t{v}", dir.file_name().unwrap().to_string_lossy());
        }
    }
}

/// `ScriptLoader::AddScriptFromFile()`: conditional code, both quote styles, comments, MLLE and missing files
#[test]
fn preprocessor() {
    let main = "#include 'A.asc' // x\n#include \"MLLE-Include-1.6w.asc\"\n// #include \"no.asc\"\n#include \"gone.asc\"\nstring s = \"#include\";\n#if Resurrection\nint yes;\n#endif\n#if Other\nint no;\n#if Resurrection\n#endif\nint no2;\n#endif\nint end;";
    let mut asked = Vec::new();
    let mut read = |n: &str| {
        asked.push(n.to_string());
        match n {
            "main" => Some(main.to_string()),
            "A.asc" => Some("#include \"a.asc\"\nint a;".to_string()),
            _ => None,
        }
    };
    let out = super::jj2plus::preprocess("main", &mut read).expect("preprocess");
    let words: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
    assert_eq!(words[..4], ["string s = \"#include\";", "int yes;", "int end;", "int a;"]);
    assert!(words.contains(&"namespace MLLE {"));
    // MLLE's own include is replaced; the one with weapons also needs the weapons' file
    assert_eq!(asked, ["main", "A.asc", "SEweapon.asc", "gone.asc"]);
    // line numbers of the main file are kept
    assert_eq!(out.lines().nth(14).map(str::trim), Some("int end;"));
}
