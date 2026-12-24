//! Mod scripting (Rhai).
//!
//! A mod folder may contain `script.rhai` defining any of:
//!   fn on_start() { }
//!   fn on_frame(n) { }            // once per game-logic frame
//!   fn on_level(world, level) { } // when a level file is loaded
//! and may call:
//!   get(name) / set(name, v)      // named game variables (see VARS)
//!   peek8/peek16/peek32(off), poke8/poke16/poke32(off, v)  // DGROUP offsets
//!   log(text)
//!
//! Named variables grow as the decompilation identifies them. Mods change
//! game state, so verification runs always have mods disabled.

use crate::machine::Machine;
use rhai::{Engine, Scope, AST};
use std::cell::RefCell;
use std::rc::Rc;

/// name -> (DGROUP offset, size in bytes, scale)
pub const VARS: &[(&str, u16, u8, i64)] = &[
    ("score", 0xE18C, 4, 10),    // stored as score/10
    ("level_time", 0x3E4A, 2, 1), // seconds remaining
    ("lives", 0xE1C6, 2, 1),      // set to 3 by NewGame (seg1:1fac)
];

struct Bridge {
    base: u32,
    ram: *mut u8,
}

pub struct Mods {
    engine: Engine,
    scripts: Vec<(String, AST)>,
    scope: Scope<'static>,
    bridge: Rc<RefCell<Bridge>>,
    frame: i64,
}

impl Mods {
    pub fn load(enabled: &[String]) -> Option<Mods> {
        let bridge = Rc::new(RefCell::new(Bridge { base: 0, ram: std::ptr::null_mut() }));
        let mut engine = Engine::new();
        let rd = |b: &Bridge, off: i64, n: usize| -> i64 {
            if b.ram.is_null() {
                return 0;
            }
            let a = (b.base as usize + (off as usize & 0xFFFF)) as usize;
            let mut v: i64 = 0;
            for i in 0..n {
                v |= (unsafe { *b.ram.add(a + i) } as i64) << (8 * i);
            }
            v
        };
        let wr = |b: &Bridge, off: i64, n: usize, v: i64| {
            if b.ram.is_null() {
                return;
            }
            let a = (b.base as usize + (off as usize & 0xFFFF)) as usize;
            for i in 0..n {
                unsafe { *b.ram.add(a + i) = (v >> (8 * i)) as u8 };
            }
        };
        for (nm, n) in [("peek8", 1usize), ("peek16", 2), ("peek32", 4)] {
            let b = bridge.clone();
            engine.register_fn(nm, move |off: i64| rd(&b.borrow(), off, n));
        }
        for (nm, n) in [("poke8", 1usize), ("poke16", 2), ("poke32", 4)] {
            let b = bridge.clone();
            engine.register_fn(nm, move |off: i64, v: i64| wr(&b.borrow(), off, n, v));
        }
        {
            let b = bridge.clone();
            engine.register_fn("get", move |name: &str| -> i64 {
                VARS.iter().find(|v| v.0 == name).map(|v| rd(&b.borrow(), v.1 as i64, v.2 as usize) * v.3).unwrap_or(0)
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("set", move |name: &str, val: i64| {
                if let Some(v) = VARS.iter().find(|v| v.0 == name) {
                    wr(&b.borrow(), v.1 as i64, v.2 as usize, val / v.3);
                }
            });
        }
        engine.register_fn("log", |s: &str| eprintln!("[mod] {s}"));
        let mut scripts = Vec::new();
        for id in enabled {
            let p = std::path::Path::new("mods").join(id).join("script.rhai");
            if let Ok(src) = std::fs::read_to_string(&p) {
                match engine.compile(&src) {
                    Ok(ast) => scripts.push((id.clone(), ast)),
                    Err(e) => eprintln!("[mod] {id}: {e}"),
                }
            }
        }
        if scripts.is_empty() {
            return None;
        }
        Some(Mods { engine, scripts, scope: Scope::new(), bridge, frame: 0 })
    }

    fn call(&mut self, m: &mut Machine, f: &str, args: impl rhai::FuncArgs + Clone) {
        {
            let mut b = self.bridge.borrow_mut();
            b.base = m.hle.seg_bases.get(10).copied().unwrap_or(0);
            b.ram = m.hw.ram.as_mut_ptr();
        }
        for (id, ast) in &self.scripts {
            if ast.iter_functions().any(|fd| fd.name == f) {
                if let Err(e) = self.engine.call_fn::<rhai::Dynamic>(&mut self.scope, ast, f, args.clone()) {
                    eprintln!("[mod] {id}: {f}: {e}");
                }
            }
        }
        self.bridge.borrow_mut().ram = std::ptr::null_mut();
    }

    pub fn on_start(&mut self, m: &mut Machine) {
        self.call(m, "on_start", ());
    }
    pub fn on_frame(&mut self, m: &mut Machine) {
        self.frame += 1;
        let n = self.frame;
        self.call(m, "on_frame", (n,));
    }
    pub fn on_level(&mut self, m: &mut Machine, world: i64, level: i64) {
        self.call(m, "on_level", (world, level));
    }
}
