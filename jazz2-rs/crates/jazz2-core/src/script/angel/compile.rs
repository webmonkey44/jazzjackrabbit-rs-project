//! The compiler (`as_builder.cpp`, `as_compiler.cpp`): declarations into a [`Module`], bodies into the IR.
//! It types every expression the way AngelScript does, so the arithmetic comes out the same: a decimal literal is
//! an `int` constant and a hex one a `uint` constant; a math or comparison operator works in `int` when either
//! side is a signed non-constant, else in `uint` when either is unsigned; bitwise operators take the left side's
//! sign and shifts the left side's type; a `double` constant next to a `float` variable is a `float`. Constant
//! expressions are folded (with AngelScript's quirk: a `uint` constant minus a larger one is an `int`).

use std::collections::HashMap;
use std::rc::Rc;

use super::ast::{self, BinOp, Decl, ExprKind, RefKind, Stmt, TypeRef, UnOp, VarInit};
use super::ir::*;
use super::types::*;
use super::vm::{self, ClassInfo, Function, Module};

#[derive(Debug, Clone)]
pub struct CompileError {
    pub line: u32,
    pub msg: String,
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}

type R<T> = Result<T, CompileError>;

fn err<T>(line: u32, msg: impl Into<String>) -> R<T> {
    Err(CompileError { line, msg: msg.into() })
}

/// The primitive a type computes as (enums are `int`)
pub fn prim_of(dt: &DT) -> Option<Prim> {
    if dt.handle {
        return None;
    }
    match dt.ty {
        Ty::Bool => Some(Prim::Bool),
        Ty::Int(t) => Some(Prim::I(t)),
        Ty::Enum(_) => Some(Prim::I(IntTy::I32)),
        Ty::F32 => Some(Prim::F32),
        Ty::F64 => Some(Prim::F64),
        _ => None,
    }
}

fn dt_of_prim(p: Prim) -> DT {
    DT::new(match p {
        Prim::Bool => Ty::Bool,
        Prim::I(t) => Ty::Int(t),
        Prim::F32 => Ty::F32,
        Prim::F64 => Ty::F64,
    })
}

/// A typed expression: its code, its type, its constant value (if it is one) and where it can be assigned
#[derive(Clone, Debug)]
struct TE {
    ir: Ir,
    dt: DT,
    k: Option<Value>,
    place: Option<Place>,
    /// a function name (a function handle once converted), with the class's `this` for a delegate
    func: Option<(Vec<usize>, Option<Ir>)>,
    /// an indexed accessor (`jjObjects`): the getter and setter, called once an index follows
    indexed: Option<(Option<Callee>, Option<Callee>, Vec<(DT, RefKind)>, Option<Ir>)>,
    /// the parameter this argument is for, if named
    name: Option<String>,
    /// an initialization list given as an argument (`f({a, b})`): built once the parameter's type is known
    list: Option<Box<ast::InitList>>,
}

impl TE {
    fn new(ir: Ir, dt: DT) -> Self {
        TE { ir, dt, k: None, place: None, func: None, indexed: None, name: None, list: None }
    }
    fn konst(v: Value, dt: DT) -> Self {
        TE { ir: Ir::K(v.clone()), dt, k: Some(v), place: None, func: None, indexed: None, name: None, list: None }
    }
    fn with_place(mut self, p: Place) -> Self {
        self.place = Some(p);
        self
    }
}

/// The parameter each argument is for (`None`: they do not fit): in order, but named ones by their names
fn slots_of(s: &Sig, args: &[TE]) -> Option<Vec<usize>> {
    let mut slots = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        let slot = match &a.name {
            Some(n) => s.names.iter().position(|p| p == n)?,
            None => i,
        };
        if slots.contains(&slot) {
            return None;
        }
        slots.push(slot);
    }
    let missing = |i: &usize| !slots.contains(i) && s.defaults.get(*i).is_none_or(Option::is_none);
    if args.iter().any(|a| a.name.is_some()) && (0..s.params.len()).any(|i| missing(&i)) {
        return None;
    }
    Some(slots)
}

fn names_of(params: &[ast::Param]) -> Vec<String> {
    params.iter().map(|p| p.name.clone().unwrap_or_default()).collect()
}

/// A callable signature (script or native)
#[derive(Clone, Debug)]
struct Sig {
    /// parameter names, for named arguments (`f(speed: 2)`)
    names: Vec<String>,
    params: Vec<(DT, RefKind)>,
    defaults: Vec<Option<ast::Expr>>,
    ret: DT,
    callee: Callee,
    variadic: bool,
}

#[derive(Clone, Debug)]
struct ApiType {
    value_type: bool,
    /// name -> (type, prop id, or the field index for a value type)
    props: HashMap<String, (DT, usize)>,
    methods: HashMap<String, Vec<Sig>>,
    ctors: Vec<Sig>,
}

/// One class's members as the compiler knows them
#[derive(Clone, Debug, Default)]
struct ClassDecl {
    fields: HashMap<String, (u32, DT)>,
    methods: HashMap<String, Vec<(usize, Sig)>>,
    ctors: Vec<(usize, Sig)>,
    props: HashMap<String, (Option<usize>, Option<usize>)>,
}

pub struct Compiler {
    pub m: Module,
    api_types: Vec<ApiType>,
    type_names: HashMap<String, Ty>,
    api_funcs: HashMap<String, Vec<Sig>>,
    api_props: HashMap<String, (DT, usize)>,
    enum_values: HashMap<String, (i64, usize)>,
    enum_count: usize,
    funcdefs: Vec<(DT, Vec<(DT, RefKind)>)>,
    typedefs: HashMap<String, DT>,
    classes: HashMap<String, usize>,
    class_decls: Vec<ClassDecl>,
    globals: HashMap<String, u32>,
    consts: HashMap<String, TE>,
    funcs: HashMap<String, Vec<(usize, Sig)>>,
    sigs: HashMap<String, usize>,
    /// bodies left to compile: function index, its declaration, its class
    pending: Vec<(usize, ast::Func, Option<usize>, Vec<String>)>,
    /// Class field initializers to compile: function, class, namespace, (field, type, value, line)
    #[allow(clippy::type_complexity)]
    field_inits: Vec<(usize, usize, Vec<String>, Vec<(u32, DT, VarInit, u32)>)>,
    // the function being compiled
    scopes: Vec<HashMap<String, (u32, DT)>>,
    nlocals: u32,
    cur_class: Option<usize>,
    cur_ret: DT,
    ns: Vec<String>,
    /// lambdas met in bodies, compiled after
    lambda_count: usize,
    /// the host's interfaces (script source compiled with the module)
    prelude: Vec<Decl>,
    pub warnings: Vec<String>,
}

const MATH1: &[&str] = &["cos", "sin", "tan", "acos", "asin", "atan", "cosh", "sinh", "tanh", "log", "log10", "sqrt", "ceil", "floor", "fraction", "exp", "round"];
const MATH2: &[&str] = &["atan2", "pow", "fmod"];

impl Compiler {
    pub fn new(reg: &Registry) -> Self {
        let mut c = Compiler {
            m: Module::default(),
            api_types: Vec::new(),
            type_names: HashMap::new(),
            api_funcs: HashMap::new(),
            api_props: HashMap::new(),
            enum_values: HashMap::new(),
            enum_count: 0,
            funcdefs: Vec::new(),
            typedefs: HashMap::new(),
            classes: HashMap::new(),
            class_decls: Vec::new(),
            globals: HashMap::new(),
            consts: HashMap::new(),
            funcs: HashMap::new(),
            sigs: HashMap::new(),
            pending: Vec::new(),
            field_inits: Vec::new(),
            scopes: Vec::new(),
            nlocals: 0,
            cur_class: None,
            cur_ret: DT::void(),
            ns: Vec::new(),
            lambda_count: 0,
            prelude: Vec::new(),
            warnings: Vec::new(),
        };
        if !reg.prelude.is_empty() {
            match super::parser::parse(&reg.prelude) {
                Ok(d) => {
                    if let Err(e) = c.collect_names(&d, &mut Vec::new()) {
                        c.warnings.push(format!("prelude: {e}"));
                    }
                    c.prelude = d;
                }
                Err(e) => c.warnings.push(format!("prelude: {e}")),
            }
        }
        c.register(reg);
        c
    }

    /// Reads the registry: type names first, then the enums and funcdefs, then the members (whose declarations
    /// name those types). A declaration naming an unknown type is left out with a warning.
    fn set_ns(&mut self, ns: &str) {
        self.ns = if ns.is_empty() { Vec::new() } else { ns.split("::").map(str::to_string).collect() };
    }

    fn register(&mut self, reg: &Registry) {
        for (i, t) in reg.types.iter().enumerate() {
            self.type_names.insert(t.name.clone(), Ty::Native(i));
            self.api_types.push(ApiType { value_type: t.value_type, props: HashMap::new(), methods: HashMap::new(), ctors: Vec::new() });
        }
        for (ns, name, values) in &reg.enums {
            let id = self.enum_count;
            self.enum_count += 1;
            let q = qualify(ns, name);
            self.type_names.insert(q.clone(), Ty::Enum(id));
            for (v, x) in values {
                self.enum_values.insert(qualify(ns, v), (*x, id));
                self.enum_values.insert(format!("{q}::{v}"), (*x, id));
            }
        }
        for (ns, decl) in &reg.funcdefs {
            self.set_ns(ns);
            match super::parser::parse(&format!("funcdef {decl};")) {
                Ok(d) => {
                    if let Some(Decl::Funcdef(f)) = d.into_iter().next() {
                        let id = self.funcdefs.len();
                        self.type_names.insert(qualify(ns, &f.name), Ty::Func(id));
                        let sig = self.params_of(&f.params).map(|p| (self.resolve_type(&f.ret).unwrap_or(DT::void()), p));
                        match sig {
                            Ok(s) => self.funcdefs.push(s),
                            Err(e) => {
                                self.warnings.push(format!("funcdef {decl}: {e}"));
                                self.funcdefs.push((DT::void(), Vec::new()));
                            }
                        }
                    }
                }
                Err(e) => self.warnings.push(format!("funcdef {decl}: {e}")),
            }
        }
        for (i, t) in reg.types.iter().enumerate() {
            let mut fields = Vec::new();
            for p in &t.props {
                self.set_ns(&p.ns);
                match self.prop_decl(&p.decl) {
                    Ok((name, dt)) => {
                        let id = if let Some(slot) = super::jj2plus::texture_slot(&t.name, &name) {
                            slot
                        } else if t.value_type {
                            fields.push(dt.clone());
                            fields.len() - 1
                        } else {
                            p.id
                        };
                        self.api_types[i].props.insert(name, (dt, id));
                    }
                    Err(e) => self.warnings.push(format!("{}.{}: {e}", t.name, p.decl)),
                }
            }
            if super::jj2plus::TEXTURE_TYPES.contains(&t.name.as_str()) {
                self.m.texture_types.push(i);
                fields = super::jj2plus::TEXTURE_SLOTS.iter().filter_map(|d| self.prop_decl(d).ok().map(|(_, dt)| dt)).collect();
            }
            if t.value_type {
                self.m.native_value_fields.insert(i, fields);
            }
            for f in &t.methods {
                self.set_ns(&f.ns);
                match self.func_decl(&f.decl, Callee::Native(f.id)) {
                    Ok((name, sig)) => self.api_types[i].methods.entry(name).or_default().push(sig),
                    Err(e) => self.warnings.push(format!("{}::{}: {e}", t.name, f.decl)),
                }
            }
            for f in &t.ctors {
                self.set_ns(&f.ns);
                match self.func_decl(&f.decl, Callee::Native(f.id)) {
                    Ok((_, sig)) => {
                        // (the one value type that does not start as zeros)
                        if (!t.value_type || t.name == "jjTEXTAPPEARANCE") && sig.defaults.iter().all(|d| d.is_some()) {
                            self.m.native_default_ctor.entry(i).or_insert(f.id);
                        }
                        self.api_types[i].ctors.push(sig)
                    }
                    Err(e) => self.warnings.push(format!("{} constructor {}: {e}", t.name, f.decl)),
                }
            }
        }
        for f in &reg.funcs {
            self.set_ns(&f.ns);
            match self.func_decl(&f.decl, Callee::Native(f.id)) {
                Ok((name, sig)) => self.api_funcs.entry(qualify(&f.ns, &name)).or_default().push(sig),
                Err(e) => self.warnings.push(format!("{}: {e}", f.decl)),
            }
        }
        for p in &reg.props {
            self.set_ns(&p.ns);
            match self.prop_decl(&p.decl) {
                Ok((name, dt)) => {
                    self.api_props.insert(qualify(&p.ns, &name), (dt, p.id));
                }
                Err(e) => self.warnings.push(format!("{}: {e}", p.decl)),
            }
        }
        self.ns.clear();
    }

    fn prop_decl(&mut self, decl: &str) -> R<(String, DT)> {
        let d = super::parser::parse_signature(&format!("{decl};")).map_err(|e| CompileError { line: 0, msg: e.to_string() })?;
        match d.into_iter().next() {
            Some(Decl::Var(v)) => {
                let dt = self.resolve_type(&v.ty)?;
                Ok((v.vars[0].0.clone(), dt))
            }
            _ => err(0, "not a property declaration"),
        }
    }

    fn func_decl(&mut self, decl: &str, callee: Callee) -> R<(String, Sig)> {
        let d = super::parser::parse_signature(&format!("{decl};")).map_err(|e| CompileError { line: 0, msg: e.to_string() })?;
        match d.into_iter().next() {
            Some(Decl::Func(f)) => {
                let ret = match &f.ret {
                    Some(t) => self.resolve_type(t)?,
                    None => DT::void(),
                };
                let params = self.params_of(&f.params)?;
                let defaults = f.params.iter().map(|p| p.default.clone()).collect();
                let variadic = f.params.iter().any(|p| p.variadic);
                Ok((f.name, Sig { names: names_of(&f.params), params, defaults, ret, callee, variadic }))
            }
            _ => err(0, "not a function declaration"),
        }
    }

    fn params_of(&mut self, ps: &[ast::Param]) -> R<Vec<(DT, RefKind)>> {
        let mut out = Vec::new();
        for p in ps {
            if p.variadic {
                continue;
            }
            out.push((self.resolve_type(&p.ty)?, p.by_ref));
        }
        Ok(out)
    }

    // --- types ------------------------------------------------------------------------------------------------

    fn lookup_type_name(&self, name: &str) -> Option<DT> {
        if let Some(t) = self.typedefs.get(name) {
            return Some(t.clone());
        }
        let ty = match name {
            "void" => Ty::Void,
            "bool" => Ty::Bool,
            "int" | "int32" => Ty::Int(IntTy::I32),
            "int8" => Ty::Int(IntTy::I8),
            "int16" => Ty::Int(IntTy::I16),
            "int64" => Ty::Int(IntTy::I64),
            "uint" | "uint32" => Ty::Int(IntTy::U32),
            "uint8" => Ty::Int(IntTy::U8),
            "uint16" => Ty::Int(IntTy::U16),
            "uint64" => Ty::Int(IntTy::U64),
            "float" => Ty::F32,
            "double" => Ty::F64,
            "string" => Ty::Str,
            "?" | "auto" => Ty::Any,
            _ => {
                if let Some(&c) = self.classes.get(name) {
                    Ty::Class(c)
                } else if let Some(t) = self.type_names.get(name) {
                    t.clone()
                } else {
                    return None;
                }
            }
        };
        Some(DT::new(ty))
    }

    /// A type name in the current namespace or above it
    fn find_type(&self, name: &str) -> Option<DT> {
        for depth in (0..=self.ns.len()).rev() {
            let q = if depth == 0 { name.to_string() } else { format!("{}::{name}", self.ns[..depth].join("::")) };
            if let Some(t) = self.lookup_type_name(&q) {
                return Some(t);
            }
        }
        None
    }

    fn resolve_type(&mut self, t: &TypeRef) -> R<DT> {
        let name = t.name.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("::");
        let mut dt = if t.is_any {
            DT::new(Ty::Any)
        } else if name == "array" || name == "grid" {
            let Some(a) = t.args.first() else { return err(0, "array without its element type") };
            DT::new(Ty::Array(Rc::new(self.resolve_type(a)?)))
        } else {
            self.find_type(&name).ok_or_else(|| CompileError { line: 0, msg: format!("unknown type {name}") })?
        };
        for _ in 0..t.arrays {
            dt = DT::new(Ty::Array(Rc::new(dt)));
        }
        if t.handle {
            dt.handle = true;
        }
        if t.is_const {
            dt.cnst = true;
        }
        Ok(dt)
    }

    fn sig_key(&self, name: &str, params: &[(DT, RefKind)]) -> String {
        let mut s = format!("{name}(");
        for (dt, r) in params {
            s.push_str(&format!("{:?}{}{:?};", dt.ty, if dt.handle { "@" } else { "" }, r));
        }
        s.push(')');
        s
    }

    fn intern_sig(&mut self, key: String) -> usize {
        let n = self.sigs.len();
        *self.sigs.entry(key).or_insert(n)
    }

    // --- declarations -----------------------------------------------------------------------------------------

    /// Compiles a script (its sections already parsed and joined)
    pub fn compile(mut self, decls: &[Decl]) -> R<Module> {
        // pass 1: names of classes, enums, funcdefs, typedefs
        self.collect_names(decls, &mut Vec::new())?;
        // pass 2: class layouts and every function's signature, the globals' types
        let mut class_asts = Vec::new();
        let mut global_vars = Vec::new();
        let prelude = std::mem::take(&mut self.prelude);
        self.collect_members(&prelude, &mut Vec::new(), &mut class_asts, &mut global_vars)?;
        self.collect_members(decls, &mut Vec::new(), &mut class_asts, &mut global_vars)?;
        self.layout_classes(&class_asts)?;
        // the globals' initializers, in order
        let init = self.new_function("$init", None, Vec::new(), DT::void());
        self.begin_body(None, DT::void());
        let mut init_body = Vec::new();
        // an initializer may name a global declared later: those that fail are tried again after the others
        // (`asCBuilder::CompileGlobalVariables()`)
        let mut left: Vec<(Vec<String>, ast::VarDecl)> = Vec::new();
        for (ns, v) in &global_vars {
            left.extend(v.vars.iter().map(|x| (ns.clone(), ast::VarDecl { vars: vec![x.clone()], ..v.clone() })));
        }
        while !left.is_empty() {
            let before = left.len();
            let mut first = None;
            let mut again = Vec::new();
            for (ns, v) in left {
                self.ns = ns.clone();
                let (globals, stmts) = (self.m.globals.len(), init_body.len());
                if let Err(e) = self.global_var(&v, &mut init_body) {
                    init_body.truncate(stmts);
                    for (q, _) in self.m.globals.drain(globals..) {
                        self.globals.remove(&q);
                    }
                    first.get_or_insert(e);
                    again.push((ns, v));
                }
            }
            if again.len() == before {
                return Err(first.expect("an error"));
            }
            left = again;
        }
        self.ns.clear();
        self.end_body(init, init_body);
        self.m.init = Some(init);
        for (fi, id, ns, inits) in std::mem::take(&mut self.field_inits) {
            self.ns = ns;
            self.begin_body(Some(id), DT::void());
            let mut body = Vec::new();
            for (idx, dt, init, line) in inits {
                if let Some(v) = self.initializer(&dt, &init, line)? {
                    body.push(St::Expr(Ir::Assign(Box::new(Place::Field(Ir::This, idx)), Box::new(v))));
                }
            }
            self.end_body(fi, body);
        }
        // pass 3: the bodies (lambdas found on the way are added to the list)
        while let Some((f, decl, class, ns)) = self.pending.pop() {
            self.ns = ns;
            self.compile_body(f, &decl, class)?;
        }
        Ok(self.m)
    }

    fn collect_names(&mut self, decls: &[Decl], ns: &mut Vec<String>) -> R<()> {
        for d in decls {
            match d {
                Decl::Class(c) => {
                    let id = self.m.classes.len();
                    self.m.classes.push(ClassInfo { name: c.name.clone(), is_interface: c.is_interface, ..Default::default() });
                    self.class_decls.push(ClassDecl::default());
                    self.classes.insert(qualify(&ns.join("::"), &c.name), id);
                }
                Decl::Enum(e) => {
                    let id = self.enum_count;
                    self.enum_count += 1;
                    let q = qualify(&ns.join("::"), &e.name);
                    self.type_names.insert(q.clone(), Ty::Enum(id));
                    let mut next = 0i64;
                    self.ns = ns.clone();
                    for (n, v) in &e.values {
                        if let Some(v) = v {
                            let te = self.expr(v)?;
                            next = te.k.as_ref().map(|k| k.as_i64()).ok_or_else(|| CompileError { line: v.line, msg: "an enum value must be constant".into() })?;
                        }
                        self.enum_values.insert(qualify(&ns.join("::"), n), (next, id));
                        self.enum_values.insert(format!("{q}::{n}"), (next, id));
                        next += 1;
                    }
                    self.ns.clear();
                }
                Decl::Funcdef(f) => {
                    let id = self.funcdefs.len();
                    self.type_names.insert(qualify(&ns.join("::"), &f.name), Ty::Func(id));
                    self.funcdefs.push((DT::void(), Vec::new()));
                }
                Decl::Namespace(n, inner) => {
                    ns.push(n.clone());
                    self.collect_names(inner, ns)?;
                    ns.pop();
                }
                _ => {}
            }
        }
        // the funcdefs' signatures (they may name classes)
        Ok(())
    }

    #[allow(clippy::type_complexity)]
    fn collect_members(&mut self, decls: &[Decl], ns: &mut Vec<String>, classes: &mut Vec<(Vec<String>, ast::Class)>, globals: &mut Vec<(Vec<String>, ast::VarDecl)>) -> R<()> {
        for d in decls {
            self.ns = ns.clone();
            match d {
                Decl::Class(c) => classes.push((ns.clone(), c.clone())),
                Decl::Typedef(t, name) => {
                    let dt = self.resolve_type(t)?;
                    self.typedefs.insert(qualify(&ns.join("::"), name), dt);
                }
                Decl::Funcdef(f) => {
                    let q = qualify(&ns.join("::"), &f.name);
                    let Some(Ty::Func(id)) = self.type_names.get(&q).cloned() else { continue };
                    let ret = self.resolve_type(&f.ret).map_err(|e| at(e, 0))?;
                    let params = self.params_of(&f.params)?;
                    self.funcdefs[id] = (ret, params);
                }
                Decl::Func(f) => {
                    let ret = match &f.ret {
                        Some(t) => self.resolve_type(t).map_err(|e| at(e, f.line))?,
                        None => DT::void(),
                    };
                    let params = self.params_of(&f.params).map_err(|e| at(e, f.line))?;
                    let idx = self.new_function(&f.name, None, params.clone(), ret.clone());
                    let sig = Sig { names: names_of(&f.params), params, defaults: f.params.iter().map(|p| p.default.clone()).collect(), ret, callee: Callee::Direct(idx), variadic: false };
                    self.funcs.entry(qualify(&ns.join("::"), &f.name)).or_default().push((idx, sig));
                    if f.body.is_some() {
                        self.pending.push((idx, f.clone(), None, ns.clone()));
                    }
                }
                Decl::Var(v) => globals.push((ns.clone(), v.clone())),
                Decl::VirtualProp(p) => {
                    // a global virtual property: its accessors are functions
                    for f in p.get.iter().chain(p.set.iter()) {
                        let ret = match &f.ret {
                            Some(t) => self.resolve_type(t).map_err(|e| at(e, f.line))?,
                            None => DT::void(),
                        };
                        let params = self.params_of(&f.params)?;
                        let idx = self.new_function(&f.name, None, params.clone(), ret.clone());
                        let sig = Sig { names: Vec::new(), params, defaults: Vec::new(), ret, callee: Callee::Direct(idx), variadic: false };
                        self.funcs.entry(qualify(&ns.join("::"), &f.name)).or_default().push((idx, sig));
                        if f.body.is_some() {
                            self.pending.push((idx, f.clone(), None, ns.clone()));
                        }
                    }
                }
                Decl::Namespace(n, inner) => {
                    ns.push(n.clone());
                    self.collect_members(inner, ns, classes, globals)?;
                    ns.pop();
                }
                Decl::Import(f, _) => self.warnings.push(format!("import of {} is not supported", f.name)),
                Decl::Enum(_) | Decl::Directive(_) => {}
            }
        }
        self.ns.clear();
        Ok(())
    }

    fn new_function(&mut self, name: &str, class: Option<usize>, params: Vec<(DT, RefKind)>, ret: DT) -> usize {
        self.m.funcs.push(Function { name: name.to_string(), class, params, ret, ..Default::default() });
        self.m.funcs.len() - 1
    }

    /// Class layouts in base-first order: fields, methods (into the vtables), constructors, field initializers
    fn layout_classes(&mut self, asts: &[(Vec<String>, ast::Class)]) -> R<()> {
        let mut done = vec![false; asts.len()];
        let index_of = |c: &Compiler, ns: &[String], name: &str| -> Option<usize> {
            if let Some(global) = name.strip_prefix("::") {
                return c.classes.get(global).copied();
            }
            for depth in (0..=ns.len()).rev() {
                let q = if depth == 0 { name.to_string() } else { format!("{}::{name}", ns[..depth].join("::")) };
                if let Some(&i) = c.classes.get(&q) {
                    return Some(i);
                }
            }
            None
        };
        let mut progress = true;
        while progress {
            progress = false;
            for (n, (ns, c)) in asts.iter().enumerate() {
                if done[n] {
                    continue;
                }
                let id = index_of(self, ns, &c.name).expect("class");
                // the bases first
                let mut ready = true;
                let mut base = None;
                let mut interfaces = Vec::new();
                for b in &c.bases {
                    let Some(bi) = index_of(self, ns, b) else { return err(c.line, format!("unknown base class {b}")) };
                    if let Some(k) = asts.iter().position(|(ns2, c2)| index_of(self, ns2, &c2.name) == Some(bi)) {
                        if !done[k] {
                            ready = false;
                        }
                    }
                    if self.m.classes[bi].is_interface {
                        interfaces.push(bi);
                    } else {
                        base = Some(bi);
                    }
                }
                if !ready {
                    continue;
                }
                self.ns = ns.clone();
                self.layout_class(id, c, base, interfaces)?;
                done[n] = true;
                progress = true;
            }
        }
        self.ns.clear();
        if let Some(n) = done.iter().position(|d| !d) {
            return err(asts[n].1.line, "circular class inheritance");
        }
        Ok(())
    }

    fn layout_class(&mut self, id: usize, c: &ast::Class, base: Option<usize>, interfaces: Vec<usize>) -> R<()> {
        let mut decl = match base {
            Some(b) => self.class_decls[b].clone(),
            None => ClassDecl::default(),
        };
        decl.ctors.clear();
        let mut fields = base.map(|b| self.m.classes[b].fields.clone()).unwrap_or_default();
        let mut vtable = base.map(|b| self.m.classes[b].vtable.clone()).unwrap_or_default();
        let mut all_interfaces = interfaces.clone();
        if let Some(b) = base {
            all_interfaces.extend(self.m.classes[b].interfaces.iter().copied());
        }
        let mut field_inits = Vec::new();
        for v in &c.fields {
            let dt = self.resolve_type(&v.ty).map_err(|e| at(e, v.line))?;
            for (name, init) in &v.vars {
                let idx = fields.len() as u32;
                fields.push((name.clone(), dt.clone()));
                decl.fields.insert(name.clone(), (idx, dt.clone()));
                field_inits.push((idx, dt.clone(), init.clone(), v.line));
            }
        }
        self.m.classes[id].base = base;
        self.m.classes[id].interfaces = all_interfaces;
        self.m.classes[id].fields = fields;
        // methods and constructors
        let mut methods: Vec<(&ast::Func, usize)> = Vec::new();
        for f in c.methods.iter().chain(c.props.iter().flat_map(|p| p.get.iter().chain(p.set.iter()))) {
            let is_ctor = f.ret.is_none() && !f.is_destructor;
            if f.is_destructor {
                continue;
            }
            let ret = match &f.ret {
                Some(t) => self.resolve_type(t).map_err(|e| at(e, f.line))?,
                None => DT::void(),
            };
            let params = self.params_of(&f.params).map_err(|e| at(e, f.line))?;
            let idx = self.new_function(&format!("{}::{}", c.name, f.name), Some(id), params.clone(), ret.clone());
            let defaults = f.params.iter().map(|p| p.default.clone()).collect();
            if is_ctor {
                let sig = Sig { names: names_of(&f.params), params, defaults, ret, callee: Callee::Direct(idx), variadic: false };
                if sig.params.is_empty() {
                    self.m.classes[id].default_ctor = Some(idx);
                }
                decl.ctors.push((idx, sig));
            } else {
                let key = self.sig_key(&f.name, &params);
                let s = self.intern_sig(key);
                vtable.insert(s, idx);
                let sig = Sig { names: names_of(&f.params), params, defaults, ret, callee: Callee::Virtual(s), variadic: false };
                let list = decl.methods.entry(f.name.clone()).or_default();
                // an override replaces the base's entry
                list.retain(|(_, b)| !matches!(b.callee, Callee::Virtual(x) if x == s));
                list.push((idx, sig));
            }
            methods.push((f, idx));
        }
        for p in &c.props {
            let g = p.get.as_ref().and_then(|f| methods.iter().find(|(m, _)| std::ptr::eq(*m, f)).map(|(_, i)| *i));
            let s = p.set.as_ref().and_then(|f| methods.iter().find(|(m, _)| std::ptr::eq(*m, f)).map(|(_, i)| *i));
            decl.props.insert(p.name.clone(), (g, s));
        }
        self.m.classes[id].vtable = vtable;
        self.class_decls[id] = decl;
        for (f, idx) in methods {
            if f.body.is_some() {
                self.pending.push((idx, f.clone(), Some(id), self.ns.clone()));
            }
        }
        // the field initializer, compiled once the globals are known
        if !field_inits.is_empty() {
            let fi = self.new_function(&format!("{}::$fields", c.name), Some(id), Vec::new(), DT::void());
            self.m.classes[id].field_init = Some(fi);
            let inits = field_inits.into_iter().map(|(idx, dt, init, line)| (idx, dt, init.clone(), line)).collect();
            self.field_inits.push((fi, id, self.ns.clone(), inits));
        }
        Ok(())
    }

    fn begin_body(&mut self, class: Option<usize>, ret: DT) {
        self.scopes = vec![HashMap::new()];
        self.nlocals = 0;
        self.cur_class = class;
        self.cur_ret = ret;
    }

    fn end_body(&mut self, f: usize, body: Vec<St>) {
        self.m.funcs[f].body = body;
        self.m.funcs[f].nlocals = self.nlocals;
        self.scopes.clear();
    }

    fn compile_body(&mut self, f: usize, decl: &ast::Func, class: Option<usize>) -> R<()> {
        let ret = self.m.funcs[f].ret.clone();
        let params = self.m.funcs[f].params.clone();
        self.begin_body(class, ret);
        for (n, p) in decl.params.iter().enumerate() {
            if p.variadic {
                continue;
            }
            let slot = self.nlocals;
            self.nlocals += 1;
            if let Some(name) = &p.name {
                self.scopes[0].insert(name.clone(), (slot, params[n].0.clone()));
            }
        }
        // a lambda's captured nothing: its parameters are all it has
        let body = decl.body.as_ref().expect("a body");
        let explicit_super = body.iter().any(|s| matches!(s, Stmt::Expr(e) if matches!(&e.kind, ExprKind::Call(c, _) if matches!(&c.kind, ExprKind::Name(n) if n.len() == 1 && n[0] == "super"))));
        let mut out = Vec::new();
        for s in body {
            self.stmt(s, &mut out)?;
        }
        self.end_body(f, out);
        self.m.funcs[f].explicit_super = explicit_super;
        Ok(())
    }

    /// A global variable: its slot, and its initialization appended to `out`. A `const` primitive with a
    /// constant value is a compile-time constant as well.
    fn global_var(&mut self, v: &ast::VarDecl, out: &mut Vec<St>) -> R<()> {
        let dt = self.resolve_type(&v.ty).map_err(|e| at(e, v.line))?;
        for (name, init) in &v.vars {
            let q = qualify(&self.ns.join("::"), name);
            let slot = self.m.globals.len() as u32;
            self.m.globals.push((q.clone(), dt.clone()));
            self.globals.insert(q.clone(), slot);
            let value = self.initializer(&dt, init, v.line)?;
            if let (Ty::Any, VarInit::Expr(e)) = (&dt.ty, init) {
                // `auto`: the initializer's type
                self.m.globals[slot as usize].1 = DT { cnst: dt.cnst, ..self.expr(e)?.dt };
            }
            if let Some(val) = value {
                if dt.cnst && !dt.handle {
                    if let Ir::K(k) = &val {
                        self.consts.insert(q, TE::konst(k.clone(), dt.unconst()));
                    }
                }
                out.push(St::Expr(Ir::Assign(Box::new(Place::Global(slot)), Box::new(val))));
            }
        }
        Ok(())
    }

    /// The value a variable of `dt` starts with (None: the type's default, which for an object is a new one)
    fn initializer(&mut self, dt: &DT, init: &VarInit, line: u32) -> R<Option<Ir>> {
        Ok(Some(match init {
            VarInit::None => Ir::Default(dt.clone()),
            VarInit::Expr(e) => {
                let te = self.expr(e)?;
                let te = self.convert(te, dt, false, line)?;
                self.value_of(te, dt)
            }
            VarInit::List(l) => self.init_list(dt, l, line)?,
            VarInit::Args(args) => {
                let tes = args.iter().map(|a| self.arg(a)).collect::<R<Vec<_>>>()?;
                self.construct(dt, tes, line)?.ir
            }
        }))
    }

    /// A value to store in a variable of `dt`: objects held by value are copied
    fn value_of(&self, te: TE, dt: &DT) -> Ir {
        if !dt.handle && matches!(dt.ty, Ty::Class(_) | Ty::Array(_)) && te.place.is_some() {
            Ir::Copy(Box::new(te.ir))
        } else if !dt.handle && matches!(dt.ty, Ty::Native(n) if self.api_types[n].value_type) && te.place.is_some() {
            Ir::CopyNative(Box::new(te.ir))
        } else {
            te.ir
        }
    }

    fn init_list(&mut self, dt: &DT, l: &ast::InitList, line: u32) -> R<Ir> {
        if let Ty::Native(n) = dt.ty {
            // `dictionary d = {{"key", value}, ...}`: the pairs go to its factory
            let f = self.api_types[n].ctors.first().map(|s| s.callee.clone());
            if let (true, Some(f)) = (self.api_types[n].methods.contains_key("getKeys"), f) {
                let mut flat = Vec::new();
                for it in &l.0 {
                    let Some(ast::InitItem::List(pair)) = it else { return err(line, "a dictionary is made of {key, value} pairs") };
                    for x in &pair.0 {
                        let Some(ast::InitItem::Expr(e)) = x else { return err(line, "a dictionary is made of {key, value} pairs") };
                        flat.push(Arg::Val(self.expr(e)?.ir));
                    }
                }
                return Ok(Ir::Call(f, None, flat));
            }
        }
        let Ty::Array(elem) = &dt.ty else { return err(line, "an initialization list for a type that is not an array") };
        let mut items = Vec::new();
        for it in &l.0 {
            items.push(match it {
                None => Ir::Default((**elem).clone()),
                Some(ast::InitItem::List(sub)) => self.init_list(elem, sub, line)?,
                Some(ast::InitItem::Expr(e)) => {
                    let te = self.expr(e)?;
                    let te = self.convert(te, elem, false, line)?;
                    self.value_of(te, elem)
                }
            });
        }
        Ok(Ir::ArrayList((**elem).clone(), items))
    }

    /// `T(args)`: a constructor call for a class, array, host value type, or a conversion for a primitive
    fn construct(&mut self, dt: &DT, args: Vec<TE>, line: u32) -> R<TE> {
        let plain = DT { handle: false, cnst: false, ty: dt.ty.clone() };
        match &dt.ty {
            Ty::Class(c) => {
                let ctors = self.class_decls[*c].ctors.clone();
                if ctors.is_empty() && args.is_empty() {
                    return Ok(TE::new(Ir::New(*c, None, Vec::new()), plain));
                }
                let cands: Vec<Sig> = ctors.iter().map(|(_, s)| s.clone()).collect();
                let (sig, a) = self.pick(&cands, args, line, &self.m.classes[*c].name.clone())?;
                let Callee::Direct(f) = sig.callee else { unreachable!() };
                Ok(TE::new(Ir::New(*c, Some(f), a), plain))
            }
            Ty::Array(elem) => {
                let mut it = args.into_iter();
                let len = match it.next() {
                    Some(l) => Some(Box::new(self.convert(l, &DT::uint(), false, line)?.ir)),
                    None => None,
                };
                let fill = match it.next() {
                    Some(f) => Some(Box::new(self.convert(f, elem, false, line)?.ir)),
                    None => None,
                };
                Ok(TE::new(Ir::NewArray((**elem).clone(), len, fill), plain))
            }
            Ty::Native(n) => {
                let cands = self.api_types[*n].ctors.clone();
                if cands.is_empty() && args.is_empty() {
                    return Ok(TE::new(Ir::Default(plain.clone()), plain));
                }
                let (sig, a) = self.pick(&cands, args, line, "constructor")?;
                Ok(TE::new(Ir::Call(sig.callee, None, a), plain))
            }
            Ty::Str => {
                let mut it = args.into_iter();
                match it.next() {
                    None => Ok(TE::konst(Value::Str(Rc::from("")), DT::new(Ty::Str))),
                    Some(a) if a.dt.ty == Ty::Str => Ok(a),
                    Some(a) => {
                        let p = prim_of(&a.dt).ok_or_else(|| CompileError { line, msg: "no string conversion".into() })?;
                        Ok(TE::new(Ir::ToStr(Box::new(a.ir), p), DT::new(Ty::Str)))
                    }
                }
            }
            _ if prim_of(&plain).is_some() => {
                let Some(a) = args.into_iter().next() else { return Ok(TE::new(Ir::Default(plain.clone()), plain)) };
                self.convert(a, &plain, true, line)
            }
            // `jjVOIDFUNCOBJ(f)`: a handle to the function, or a delegate (`obj.f`)
            Ty::Func(_) if args.len() == 1 => {
                let a = args.into_iter().next().expect("arg");
                self.convert(a, &DT::handle_of(dt.ty.clone()), true, line)
            }
            _ => err(line, "cannot construct this type"),
        }
    }

    // --- conversions ------------------------------------------------------------------------------------------

    /// The cost of converting `from` to `to` implicitly (None: not possible); lower is better
    /// A call's argument: an expression, or an initialization list waiting for its parameter's type
    fn arg(&mut self, a: &ast::Expr) -> R<TE> {
        match &a.kind {
            ExprKind::List(l) => Ok(TE { list: Some(Box::new(l.clone())), ..TE::new(Ir::K(Value::Void), DT::void()) }),
            // `f(void)` for an `&out` parameter: the output is dropped
            ExprKind::Name(n) if n.len() == 1 && n[0] == "void" => Ok(TE::konst(Value::Void, DT::void())),
            _ => self.expr(a),
        }
    }

    /// A script class's implicit conversion to `to`: its `opImplConv` (or `opImplCast`, which scripts also use for
    /// values, e.g. TrueColor's `jjPALCOLOR opImplCast()`) returning that type
    fn class_conv(&self, c: usize, to: &DT) -> Option<Sig> {
        if let Ty::Class(b) = to.ty {
            if b == c || self.m.is_a(c, b) {
                return None;
            }
        }
        ["opImplConv", "opImplCast"].iter().find_map(|n| {
            self.class_decls.get(c)?.methods.get(*n)?.iter().map(|(_, s)| s).find(|s| s.params.is_empty() && s.ret.ty == to.ty).cloned()
        })
    }

    fn conv_cost(&self, from: &TE, to: &DT) -> Option<u32> {
        if from.list.is_some() {
            return matches!(to.ty, Ty::Array(_)).then_some(1);
        }
        if to.ty == Ty::Any {
            return Some(5);
        }
        if from.func.is_some() {
            return matches!(to.ty, Ty::Func(_) | Ty::Native(_)).then_some(1);
        }
        if from.dt.ty == Ty::Null {
            return to.handle.then_some(1).or_else(|| matches!(to.ty, Ty::Class(_) | Ty::Array(_) | Ty::Native(_) | Ty::Func(_)).then_some(2));
        }
        if let (Some(fp), Some(tp)) = (prim_of(&from.dt), prim_of(to)) {
            if from.dt.ty == to.ty {
                return Some(0);
            }
            // (a number becomes an enumeration only where nothing else fits)
            if matches!(to.ty, Ty::Enum(_)) {
                return Some(20);
            }
            if matches!(from.dt.ty, Ty::Enum(_)) && matches!(tp, Prim::I(_)) {
                return Some(1);
            }
            return match (fp, tp) {
                (Prim::Bool, Prim::Bool) => Some(0),
                (Prim::Bool, _) | (_, Prim::Bool) => None,
                (Prim::I(a), Prim::I(b)) => Some(if a.signed() == b.signed() { if b.bytes() >= a.bytes() { 1 } else { 2 } } else { 3 }),
                (Prim::I(_), _) => Some(4),
                (Prim::F32, Prim::F64) => Some(1),
                (Prim::F64, Prim::F32) => Some(2),
                (_, Prim::I(_)) => Some(5),
                _ => Some(3),
            };
        }
        if prim_of(to).is_some() && matches!(from.dt.ty, Ty::Native(_)) {
            let n = self.impl_conv(from.clone());
            return prim_of(&n.dt).and_then(|_| self.conv_cost(&n, to)).map(|c| c + 6);
        }
        if from.dt.ty == Ty::Func(usize::MAX) && matches!(to.ty, Ty::Func(_)) {
            return Some(1);
        }
        if let Ty::Class(c) = from.dt.ty {
            if self.class_conv(c, to).is_some() {
                return Some(7);
            }
        }
        let same_class = match (&from.dt.ty, &to.ty) {
            (Ty::Class(a), Ty::Class(b)) => (a == b).then_some(0).or_else(|| self.m.is_a(*a, *b).then_some(1)),
            (Ty::Array(a), Ty::Array(b)) => (a.ty == b.ty && a.handle == b.handle).then_some(0),
            (a, b) if a == b => Some(0),
            _ => None,
        };
        if let Some(c) = same_class {
            return Some(c + if from.dt.handle != to.handle { 1 } else { 0 });
        }
        // a host value type assigned from something it converts from (`jjBEHAVIOR = function`, `= BEHAVIOR::x`)
        if let Ty::Native(n) = to.ty {
            if self.api_types[n].value_type {
                return Some(6);
            }
        }
        None
    }

    /// Converts `te` to `to` (implicitly, or as an explicit conversion)
    fn convert(&mut self, te: TE, to: &DT, explicit: bool, line: u32) -> R<TE> {
        if to.ty == Ty::Any || to.ty == Ty::Void {
            return Ok(te);
        }
        if let (Ir::FuncPtr(f, None), Ty::Func(usize::MAX)) = (&te.ir, &te.dt.ty) {
            // a lambda: its untyped parameters are those of the funcdef it becomes
            let fd = match &to.ty {
                Ty::Func(fd) => Some(*fd),
                Ty::Native(n) => self.api_types[*n].ctors.iter().chain(self.api_types[*n].methods.get("opAssign").into_iter().flatten()).filter(|s| s.params.len() == 1).find_map(|s| match s.params[0].0.ty {
                    Ty::Func(fd) => Some(fd),
                    _ => None,
                }),
                _ => None,
            };
            if let Some((ret, params)) = fd.and_then(|fd| self.funcdefs.get(fd)).cloned() {
                self.type_lambda(*f, ret, &params);
            }
        }
        if let Some((fs, this)) = &te.func {
            // a function name as a handle
            if matches!(to.ty, Ty::Func(_)) || matches!(to.ty, Ty::Native(_)) {
                let f = fs[0];
                return Ok(TE::new(Ir::FuncPtr(f, this.clone().map(Box::new)), DT::handle_of(to.ty.clone())));
            }
            return err(line, "a function used as a value");
        }
        if te.dt.ty == Ty::Any {
            // a dictionary's value: whatever was stored
            if let Some(p) = prim_of(to) {
                return Ok(TE::new(Ir::FromAny(Box::new(te.ir), p), to.unconst()));
            }
            return Ok(match to.ty {
                Ty::Class(c) => TE::new(Ir::CastHandle(Box::new(te.ir), c), to.clone()),
                _ => TE::new(te.ir, to.clone()),
            });
        }
        if te.dt.ty == Ty::Null {
            let mut dt = to.clone();
            dt.handle = true;
            return Ok(TE::konst(Value::default_for(&dt), dt));
        }
        if let Ty::Class(c) = te.dt.ty {
            if let Some(sig) = self.class_conv(c, to) {
                let ret = sig.ret.clone();
                let te = TE::new(Ir::Call(sig.callee, Some(Box::new(te.ir)), Vec::new()), ret);
                return self.convert(te, to, explicit, line);
            }
        }
        let te = if prim_of(to).is_some() { self.impl_conv(te) } else { te };
        if let (true, Ty::Native(n)) = (explicit, &te.dt.ty) {
            // `BEHAVIOR::Behavior(b)`, `cast<jjVOIDFUNCOBJ>(b)`
            let conv = if prim_of(to).is_some() { "opConv" } else { "opCast" };
            let sig = self.api_types[*n].methods.get(conv).and_then(|v| v.iter().find(|s| prim_of(to).is_some() || s.ret.ty == to.ty).cloned());
            if let Some(sig) = sig {
                let ret = sig.ret.clone();
                let te = TE::new(Ir::Call(sig.callee, Some(Box::new(te.ir)), Vec::new()), ret);
                return self.convert(te, to, explicit, line);
            }
        }
        if let (Some(fp), Some(tp)) = (prim_of(&te.dt), prim_of(to)) {
            if fp == tp {
                let mut t = te;
                t.dt = DT { cnst: t.dt.cnst, ..to.unconst() };
                return Ok(t);
            }
            if !explicit && (fp == Prim::Bool) != (tp == Prim::Bool) {
                return err(line, format!("no conversion from {:?} to {:?}", te.dt.ty, to.ty));
            }
            if let Some(k) = &te.k {
                return Ok(TE::konst(vm::convert(k, fp, tp), to.unconst()));
            }
            return Ok(TE::new(Ir::Conv(Box::new(te.ir), fp, tp), to.unconst()));
        }
        if let (Ty::Class(a), Ty::Class(b)) = (&te.dt.ty, &to.ty) {
            if a != b && !self.m.is_a(*a, *b) {
                if explicit {
                    return Ok(TE::new(Ir::CastHandle(Box::new(te.ir), *b), DT::handle_of(to.ty.clone())));
                }
                return err(line, format!("no conversion from {} to {}", self.m.classes[*a].name, self.m.classes[*b].name));
            }
        }
        // handles and objects of the same type, strings, host types: as they are
        Ok(te)
    }

    // --- statements -------------------------------------------------------------------------------------------

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn new_local(&mut self, name: &str, dt: DT) -> u32 {
        let slot = self.nlocals;
        self.nlocals += 1;
        self.scopes.last_mut().expect("scope").insert(name.to_string(), (slot, dt));
        slot
    }

    fn block(&mut self, b: &[Stmt]) -> R<Vec<St>> {
        self.push_scope();
        let mut out = Vec::new();
        for s in b {
            self.stmt(s, &mut out)?;
        }
        self.pop_scope();
        Ok(out)
    }

    fn sub(&mut self, s: &Stmt) -> R<Vec<St>> {
        match s {
            Stmt::Block(b) => self.block(b),
            other => self.block(std::slice::from_ref(other)),
        }
    }

    fn cond(&mut self, e: &ast::Expr) -> R<Ir> {
        let te = self.expr(e)?;
        if te.dt.ty != Ty::Bool {
            return err(e.line, "the condition is not a bool");
        }
        Ok(te.ir)
    }

    fn stmt(&mut self, s: &Stmt, out: &mut Vec<St>) -> R<()> {
        match s {
            Stmt::Empty => {}
            Stmt::Var(v) => {
                let dt = self.resolve_type(&v.ty).map_err(|e| at(e, v.line))?;
                for (name, init) in &v.vars {
                    // the initializer sees the variables declared before it, not this one
                    let value = self.initializer(&dt, init, v.line)?;
                    let dt = if dt.ty == Ty::Any {
                        // `auto`: the initializer's type
                        match init {
                            VarInit::Expr(e) => {
                                let te = self.expr(e)?;
                                DT { cnst: false, ..te.dt }
                            }
                            _ => return err(v.line, "auto without an initializer"),
                        }
                    } else {
                        dt.clone()
                    };
                    let slot = self.new_local(name, dt);
                    if let Some(val) = value {
                        out.push(St::Expr(Ir::Assign(Box::new(Place::Local(slot)), Box::new(val))));
                    }
                }
            }
            Stmt::Expr(e) => {
                let te = self.expr(e)?;
                out.push(St::Expr(te.ir));
            }
            Stmt::Block(b) => out.push(St::Block(self.block(b)?)),
            Stmt::If(c, t, e) => {
                let c = self.cond(c)?;
                let t = self.sub(t)?;
                let e = match e {
                    Some(e) => self.sub(e)?,
                    None => Vec::new(),
                };
                out.push(St::If(c, t, e));
            }
            Stmt::While(c, b) => {
                let c = self.cond(c)?;
                let body = self.sub(b)?;
                out.push(St::Loop { cond: Some(c), body, step: Vec::new(), post: false });
            }
            Stmt::DoWhile(b, c) => {
                let body = self.sub(b)?;
                let c = self.cond(c)?;
                out.push(St::Loop { cond: Some(c), body, step: Vec::new(), post: true });
            }
            Stmt::For(init, c, incs, b) => {
                self.push_scope();
                let mut pre = Vec::new();
                if let Some(i) = init {
                    self.stmt(i, &mut pre)?;
                }
                let c = match c {
                    Some(c) => Some(self.cond(c)?),
                    None => None,
                };
                let step = incs.iter().map(|e| self.expr(e).map(|t| t.ir)).collect::<R<Vec<_>>>()?;
                let body = self.sub(b)?;
                self.pop_scope();
                pre.push(St::Loop { cond: c, body, step, post: false });
                out.push(St::Block(pre));
            }
            Stmt::Foreach(..) => return err(0, "foreach is not supported"),
            Stmt::Switch(v, cases) => {
                let te = self.expr(v)?;
                let Some(Prim::I(_)) = prim_of(&te.dt) else { return err(v.line, "switch on a value that is not an integer") };
                let p = prim_of(&te.dt).expect("prim");
                let mut table = Vec::new();
                let mut body = Vec::new();
                self.push_scope();
                for c in cases {
                    let value = match &c.value {
                        Some(e) => {
                            let k = self.expr(e)?;
                            let k = self.convert(k, &dt_of_prim(p), false, e.line)?;
                            Some(k.k.ok_or_else(|| CompileError { line: e.line, msg: "a case value must be constant".into() })?.as_i64())
                        }
                        None => None,
                    };
                    table.push((value, body.len()));
                    for s in &c.body {
                        self.stmt(s, &mut body)?;
                    }
                }
                self.pop_scope();
                out.push(St::Switch(te.ir, table, body));
            }
            Stmt::Break => out.push(St::Break),
            Stmt::Continue => out.push(St::Continue),
            Stmt::Return(e) => {
                let v = match e {
                    Some(ast::Expr { kind: ExprKind::List(l), line }) => {
                        let ret = self.cur_ret.clone();
                        Some(self.init_list(&ret, l, *line)?)
                    }
                    Some(e) => {
                        let te = self.expr(e)?;
                        let ret = self.cur_ret.clone();
                        let te = self.convert(te, &ret, false, e.line)?;
                        Some(self.value_of(te, &ret))
                    }
                    None => None,
                };
                out.push(St::Return(v));
            }
            Stmt::Try(t, c) => {
                let t = self.block(t)?;
                let c = self.block(c)?;
                out.push(St::Try(t, c));
            }
        }
        Ok(())
    }

    // --- expressions ------------------------------------------------------------------------------------------

    fn lookup_local(&self, name: &str) -> Option<(u32, DT)> {
        self.scopes.iter().rev().find_map(|s| s.get(name).cloned())
    }

    /// A name in the current namespace or above it, in `map`
    fn find_in<'m, T>(&self, map: &'m HashMap<String, T>, parts: &[String]) -> Option<&'m T> {
        let name = parts.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("::");
        if parts.first().is_some_and(|s| s.is_empty()) {
            return map.get(&name);
        }
        for depth in (0..=self.ns.len()).rev() {
            let q = if depth == 0 { name.clone() } else { format!("{}::{name}", self.ns[..depth].join("::")) };
            if let Some(v) = map.get(&q) {
                return Some(v);
            }
        }
        None
    }

    fn name(&mut self, parts: &[String], line: u32) -> R<TE> {
        if parts.len() == 1 {
            let n = &parts[0];
            if let Some((slot, dt)) = self.lookup_local(n) {
                return Ok(TE::new(Ir::Local(slot), dt).with_place(Place::Local(slot)));
            }
            if let Some(c) = self.cur_class {
                if let Some(te) = self.member_of_class(Ir::This, c, n, line)? {
                    return Ok(te);
                }
            }
        }
        if let Some(te) = self.find_in(&self.consts, parts) {
            return Ok(te.clone());
        }
        if let Some(&slot) = self.find_in(&self.globals, parts) {
            let dt = self.m.globals[slot as usize].1.clone();
            return Ok(TE::new(Ir::Global(slot), dt).with_place(Place::Global(slot)));
        }
        if let Some(&(v, e)) = self.find_in(&self.enum_values, parts) {
            return Ok(TE::konst(Value::Int(v), DT::new(Ty::Enum(e))));
        }
        if let Some((dt, id)) = self.find_in(&self.api_props, parts).cloned() {
            return Ok(TE::new(Ir::NativeProp(None, id), dt).with_place(Place::NativeProp(None, id)));
        }
        // a virtual property: `get_x()` / `set_x(v)`, or indexed `get_x(i)` / `set_x(i, v)`
        let last = parts.last().cloned().unwrap_or_default();
        let mut gp = parts.to_vec();
        *gp.last_mut().expect("name") = format!("get_{last}");
        let mut sp = parts.to_vec();
        *sp.last_mut().expect("name") = format!("set_{last}");
        let getter = self.find_in(&self.api_funcs, &gp).cloned().or_else(|| self.find_in(&self.funcs, &gp).map(|v| v.iter().map(|(_, s)| s.clone()).collect()));
        let setter = self.find_in(&self.api_funcs, &sp).cloned().or_else(|| self.find_in(&self.funcs, &sp).map(|v| v.iter().map(|(_, s)| s.clone()).collect()));
        if getter.is_some() || setter.is_some() {
            let g = getter.and_then(|v| v.into_iter().next());
            let s = setter.and_then(|v| v.into_iter().next());
            let indexed = g.as_ref().is_some_and(|g| !g.params.is_empty()) || s.as_ref().is_some_and(|s| s.params.len() >= 2);
            let dt = g.as_ref().map(|g| g.ret.clone()).or_else(|| s.as_ref().and_then(|s| s.params.last().map(|p| p.0.clone()))).unwrap_or(DT::void());
            if indexed {
                let params = g.as_ref().map(|g| g.params.clone()).unwrap_or_default();
                let mut te = TE::new(Ir::K(Value::Void), dt);
                te.indexed = Some((g.map(|g| g.callee), s.map(|s| s.callee), params, None));
                return Ok(te);
            }
            let ir = match &g {
                Some(g) => Ir::Get(g.callee.clone(), None, None),
                None => Ir::K(Value::Void),
            };
            let mut te = TE::new(ir, dt);
            if let Some(s) = s {
                te.place = Some(Place::Accessor(g.map(|g| g.callee), s.callee, None, None));
            }
            return Ok(te);
        }
        // a function (as a handle)
        if let Some(fs) = self.find_in(&self.funcs, parts) {
            let mut te = TE::new(Ir::K(Value::Void), DT::void());
            te.func = Some((fs.iter().map(|(i, _)| *i).collect(), None));
            return Ok(te);
        }
        err(line, format!("unknown name {}", parts.join("::")))
    }

    /// A member of a script class (a field, a virtual property, a method as a delegate)
    fn member_of_class(&mut self, obj: Ir, c: usize, n: &str, _line: u32) -> R<Option<TE>> {
        let decl = &self.class_decls[c];
        if let Some((idx, dt)) = decl.fields.get(n).cloned() {
            return Ok(Some(TE::new(Ir::Field(Box::new(obj.clone()), idx), dt).with_place(Place::Field(obj, idx))));
        }
        if let Some((g, s)) = decl.props.get(n).cloned() {
            let dt = g.map(|g| self.m.funcs[g].ret.clone()).or_else(|| s.and_then(|s| self.m.funcs[s].params.first().map(|p| p.0.clone()))).unwrap_or(DT::void());
            let gc = g.map(Callee::Direct);
            let ir = match &gc {
                Some(g) => Ir::Get(g.clone(), Some(Box::new(obj.clone())), None),
                None => Ir::K(Value::Void),
            };
            let mut te = TE::new(ir, dt);
            if let Some(s) = s {
                te.place = Some(Place::Accessor(gc, Callee::Direct(s), Some(obj), None));
            }
            return Ok(Some(te));
        }
        // accessors written as plain methods, the base's included
        let accessor = |name: String, params: usize| decl.methods.get(&name).and_then(|v| v.iter().map(|(_, s)| s).find(|s| s.params.len() == params).cloned());
        let (g, s) = (accessor(format!("get_{n}"), 0), accessor(format!("set_{n}"), 1));
        if g.is_some() || s.is_some() {
            let dt = g.as_ref().map(|g| g.ret.clone()).or_else(|| s.as_ref().map(|s| s.params[0].0.clone())).unwrap_or(DT::void());
            let ir = match &g {
                Some(g) => Ir::Get(g.callee.clone(), Some(Box::new(obj.clone())), None),
                None => Ir::K(Value::Void),
            };
            let mut te = TE::new(ir, dt);
            if let Some(s) = s {
                te.place = Some(Place::Accessor(g.map(|g| g.callee), s.callee, Some(obj), None));
            }
            return Ok(Some(te));
        }
        // indexed: `get_x(i)` / `set_x(i, v)`
        let (g, s) = (accessor(format!("get_{n}"), 1), accessor(format!("set_{n}"), 2));
        if g.is_some() || s.is_some() {
            let dt = g.as_ref().map(|g| g.ret.clone()).or_else(|| s.as_ref().map(|s| s.params[1].0.clone())).unwrap_or(DT::void());
            let params = g.as_ref().or(s.as_ref()).map(|x| x.params.clone()).unwrap_or_default();
            let mut te = TE::new(Ir::K(Value::Void), dt);
            te.indexed = Some((g.map(|g| g.callee), s.map(|s| s.callee), params, Some(obj)));
            return Ok(Some(te));
        }
        if let Some(ms) = decl.methods.get(n) {
            let mut te = TE::new(Ir::K(Value::Void), DT::void());
            te.func = Some((ms.iter().map(|(i, _)| *i).collect(), Some(obj)));
            return Ok(Some(te));
        }
        Ok(None)
    }

    fn expr(&mut self, e: &ast::Expr) -> R<TE> {
        let line = e.line;
        match &e.kind {
            ExprKind::Int(v, bits) => Ok(if *bits {
                if v >> 32 != 0 {
                    TE::konst(Value::Int(*v as i64), DT::new(Ty::Int(IntTy::U64)))
                } else {
                    TE::konst(Value::Int(*v as u32 as i64), DT::uint())
                }
            } else if v >> 31 != 0 {
                if v >> 63 != 0 {
                    TE::konst(Value::Int(*v as i64), DT::new(Ty::Int(IntTy::U64)))
                } else {
                    TE::konst(Value::Int(*v as i64), DT::new(Ty::Int(IntTy::I64)))
                }
            } else {
                TE::konst(Value::Int(*v as i64), DT::int())
            }),
            ExprKind::Float(v, f) => Ok(if *f { TE::konst(Value::F32(*v as f32), DT::new(Ty::F32)) } else { TE::konst(Value::F64(*v), DT::new(Ty::F64)) }),
            ExprKind::Str(s) => Ok(TE::konst(Value::Str(Rc::from(s.as_str())), DT::new(Ty::Str))),
            ExprKind::Bool(b) => Ok(TE::konst(Value::Bool(*b), DT::boolean())),
            ExprKind::Null => Ok(TE::konst(Value::Ref(None), DT::handle_of(Ty::Null))),
            ExprKind::This => {
                let Some(c) = self.cur_class else { return err(line, "this outside a method") };
                Ok(TE::new(Ir::This, DT::handle_of(Ty::Class(c))))
            }
            ExprKind::Name(parts) => self.name(parts, line),
            ExprKind::Unary(op, x) => self.unary(*op, x, line),
            ExprKind::Binary(op, a, b) => self.binary(*op, a, b, line),
            ExprKind::Assign(op, a, b) => self.assign(*op, a, b, line),
            ExprKind::Ternary(c, a, b) => {
                let c = self.cond(c)?;
                let a = self.expr(a)?;
                let b = self.expr(b)?;
                let dt = if a.dt.ty == Ty::Null {
                    b.dt.clone()
                } else if b.dt.ty == Ty::Null {
                    a.dt.clone()
                } else if let (Some(_), Some(_)) = (prim_of(&a.dt), prim_of(&b.dt)) {
                    if a.dt.ty == b.dt.ty {
                        a.dt.unconst()
                    } else {
                        dt_of_prim(self.math_prim(&a, &b))
                    }
                } else {
                    a.dt.clone()
                };
                let a = self.convert(a, &dt, false, line)?;
                let b = self.convert(b, &dt, false, line)?;
                Ok(TE::new(Ir::Ternary(Box::new(c), Box::new(a.ir), Box::new(b.ir)), DT { cnst: false, ..dt }))
            }
            ExprKind::Member(o, name) => self.member(o, name, line),
            ExprKind::Index(a, idx) => self.index(a, idx, line),
            ExprKind::Call(f, args) => self.call(f, args, line),
            ExprKind::Cast(t, x) => {
                let dt = self.resolve_type(t).map_err(|e| at(e, line))?;
                let te = self.expr(x)?;
                match (&te.dt.ty, &dt.ty) {
                    (Ty::Class(_), Ty::Class(b)) => Ok(TE::new(Ir::CastHandle(Box::new(te.ir), *b), DT::handle_of(Ty::Class(*b)))),
                    _ => self.convert(te, &dt, true, line),
                }
            }
            ExprKind::Construct(t, args) => {
                let dt = self.resolve_type(t).map_err(|e| at(e, line))?;
                let tes = args.iter().map(|a| self.arg(a)).collect::<R<Vec<_>>>()?;
                self.construct(&dt, tes, line)
            }
            ExprKind::Lambda(params, body) => {
                // a lambda is a function of its own (it captures nothing)
                let ptypes = params.iter().map(|(t, r, _)| Ok((t.as_ref().map(|t| self.resolve_type(t)).transpose()?.unwrap_or(DT::new(Ty::Any)), *r))).collect::<R<Vec<_>>>()?;
                self.lambda_count += 1;
                let idx = self.new_function(&format!("$lambda{}", self.lambda_count), None, ptypes.clone(), DT::new(Ty::Any));
                let f = ast::Func {
                    name: String::new(),
                    ret: None,
                    ret_ref: false,
                    params: params.iter().map(|(_, r, n)| ast::Param { ty: TypeRef::simple("?"), by_ref: *r, name: Some(n.clone()), default: None, variadic: false }).collect(),
                    body: Some(body.clone()),
                    is_const: false,
                    is_destructor: false,
                    attrs: Vec::new(),
                    line,
                };
                self.pending.push((idx, f, None, self.ns.clone()));
                Ok(TE::new(Ir::FuncPtr(idx, None), DT::handle_of(Ty::Func(usize::MAX))))
            }
            ExprKind::TypedList(t, l) => {
                let dt = self.resolve_type(t).map_err(|e| at(e, line))?;
                Ok(TE::new(self.init_list(&dt, l, line)?, DT { handle: false, ..dt }))
            }
            ExprKind::List(_) => err(line, "an initialization list where its type is not known"),
        }
    }

    /// The arithmetic type of two operands (`CompileMathOperator`)
    fn math_prim(&self, l: &TE, r: &TE) -> Prim {
        let lp = prim_of(&l.dt).unwrap_or(Prim::I(IntTy::I32));
        let rp = prim_of(&r.dt).unwrap_or(Prim::I(IntTy::I32));
        let signed_var = |p: Prim, te: &TE| matches!(p, Prim::I(t) if t.signed()) && te.k.is_none();
        let unsigned = |p: Prim| matches!(p, Prim::I(t) if !t.signed());
        let wide = |p: Prim| matches!(p, Prim::I(t) if t.bytes() == 8);
        let mut to = if lp == Prim::F64 || rp == Prim::F64 {
            Prim::F64
        } else if lp == Prim::F32 || rp == Prim::F32 {
            Prim::F32
        } else if wide(lp) || wide(rp) {
            if signed_var(lp, l) || signed_var(rp, r) {
                Prim::I(IntTy::I64)
            } else if unsigned(lp) || unsigned(rp) {
                Prim::I(IntTy::U64)
            } else {
                Prim::I(IntTy::I64)
            }
        } else if signed_var(lp, l) || signed_var(rp, r) {
            Prim::I(IntTy::I32)
        } else if unsigned(lp) || unsigned(rp) {
            Prim::I(IntTy::U32)
        } else {
            Prim::I(IntTy::I32)
        };
        if (l.k.is_some() && lp == Prim::F64 && r.k.is_none() && rp == Prim::F32) || (r.k.is_some() && rp == Prim::F64 && l.k.is_none() && lp == Prim::F32) {
            to = Prim::F32;
        }
        to
    }

    /// Folds or emits a binary arithmetic in `p` on operands converted to it
    fn arith(&mut self, op: Arith, p: Prim, l: TE, r: TE, line: u32) -> R<TE> {
        let lt = self.convert(l, &dt_of_prim(p), true, line)?;
        let rt = self.convert(r, &dt_of_prim(p), true, line)?;
        if let (Some(a), Some(b)) = (&lt.k, &rt.k) {
            // constant folding (a constant division by zero is 0, as AngelScript's compiler does)
            let v = match vm::arith(op, p, a, b) {
                Ok(v) => v,
                Err(_) => Value::default_for(&dt_of_prim(p)),
            };
            let mut dt = dt_of_prim(p);
            let mut v = v;
            // AngelScript: a uint constant minus a larger one is an int constant (with the same bits)
            if p == Prim::I(IntTy::U32) && op == Arith::Sub && (a.as_i64() as u32) < (b.as_i64() as u32) {
                dt = DT::int();
                v = Value::Int(v.as_i64() as i32 as i64);
            }
            if p == Prim::I(IntTy::U64) && op == Arith::Sub && (a.as_i64() as u64) < (b.as_i64() as u64) {
                dt = DT::new(Ty::Int(IntTy::I64));
            }
            return Ok(TE::konst(v, dt));
        }
        Ok(TE::new(Ir::Bin(op, p, Box::new(lt.ir), Box::new(rt.ir)), dt_of_prim(p)))
    }

    /// The type of a bitwise operation (the left side's sign) or a shift (the left side's type)
    fn bitwise_prim(&self, l: &TE, r: &TE, shift: bool, line: u32) -> R<Prim> {
        let (Some(Prim::I(lt)), Some(Prim::I(rt))) = (prim_of(&l.dt), prim_of(&r.dt)) else {
            return err(line, "a bitwise operation on a value that is not an integer");
        };
        Ok(if shift {
            if lt.bytes() == 8 {
                Prim::I(lt)
            } else if lt.signed() {
                Prim::I(IntTy::I32)
            } else {
                Prim::I(IntTy::U32)
            }
        } else {
            let wide = lt.bytes() == 8 || rt.bytes() == 8;
            Prim::I(match (lt.signed(), wide) {
                (true, true) => IntTy::I64,
                (true, false) => IntTy::I32,
                (false, true) => IntTy::U64,
                (false, false) => IntTy::U32,
            })
        })
    }

    fn binary(&mut self, op: BinOp, a: &ast::Expr, b: &ast::Expr, line: u32) -> R<TE> {
        match op {
            BinOp::And | BinOp::Or => {
                let l = self.cond(a)?;
                let r = self.cond(b)?;
                return Ok(TE::new(if op == BinOp::And { Ir::And(Box::new(l), Box::new(r)) } else { Ir::Or(Box::new(l), Box::new(r)) }, DT::boolean()));
            }
            BinOp::Xor => {
                let l = self.cond(a)?;
                let r = self.cond(b)?;
                return Ok(TE::new(Ir::Cmp(Cmp::Ne, Prim::Bool, Box::new(l), Box::new(r)), DT::boolean()));
            }
            _ => {}
        }
        let mut l = self.expr(a)?;
        let mut r = self.expr(b)?;
        if !matches!(op, BinOp::Is | BinOp::NotIs) {
            // an object with a conversion to a number, next to a number or another such object
            let (ln, rn) = (self.impl_conv(l.clone()), self.impl_conv(r.clone()));
            if prim_of(&ln.dt).is_some() && prim_of(&rn.dt).is_some() {
                (l, r) = (ln, rn);
            }
        }
        match op {
            BinOp::Is | BinOp::NotIs => Ok(TE::new(Ir::Is(Box::new(l.ir), Box::new(r.ir), op == BinOp::NotIs), DT::boolean())),
            BinOp::Add if l.dt.ty == Ty::Str || r.dt.ty == Ty::Str => {
                let ls = self.to_str(l, line)?;
                let rs = self.to_str(r, line)?;
                if let (Some(Value::Str(x)), Some(Value::Str(y))) = (&ls.k, &rs.k) {
                    return Ok(TE::konst(Value::Str(Rc::from(format!("{x}{y}"))), DT::new(Ty::Str)));
                }
                Ok(TE::new(Ir::StrAdd(Box::new(ls.ir), Box::new(rs.ir)), DT::new(Ty::Str)))
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod | BinOp::Pow => {
                if prim_of(&l.dt).is_none() || prim_of(&r.dt).is_none() {
                    return err(line, "a math operation on a value that is not a number");
                }
                let p = self.math_prim(&l, &r);
                let op = match op {
                    BinOp::Add => Arith::Add,
                    BinOp::Sub => Arith::Sub,
                    BinOp::Mul => Arith::Mul,
                    BinOp::Div => Arith::Div,
                    BinOp::Mod => Arith::Mod,
                    _ => Arith::Pow,
                };
                self.arith(op, p, l, r, line)
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                let p = self.bitwise_prim(&l, &r, false, line)?;
                let op = match op {
                    BinOp::BitAnd => Arith::And,
                    BinOp::BitOr => Arith::Or,
                    _ => Arith::Xor,
                };
                self.arith(op, p, l, r, line)
            }
            BinOp::Shl | BinOp::Shr | BinOp::UShr => {
                let p = self.bitwise_prim(&l, &r, true, line)?;
                let r = self.convert(r, &DT::uint(), true, line)?;
                let lt = self.convert(l, &dt_of_prim(p), true, line)?;
                // AngelScript: `>>` is the logical shift, `>>>` the arithmetic one
                let op = match op {
                    BinOp::Shl => Arith::Shl,
                    BinOp::Shr => Arith::Shr,
                    _ => Arith::Sar,
                };
                if let (Some(a), Some(b)) = (&lt.k, &r.k) {
                    return Ok(TE::konst(vm::arith(op, p, a, b).unwrap_or(Value::Int(0)), dt_of_prim(p)));
                }
                Ok(TE::new(Ir::Bin(op, p, Box::new(lt.ir), Box::new(r.ir)), dt_of_prim(p)))
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let cmp = match op {
                    BinOp::Eq => Cmp::Eq,
                    BinOp::Ne => Cmp::Ne,
                    BinOp::Lt => Cmp::Lt,
                    BinOp::Le => Cmp::Le,
                    BinOp::Gt => Cmp::Gt,
                    _ => Cmp::Ge,
                };
                if l.dt.ty == Ty::Str && r.dt.ty == Ty::Str {
                    return Ok(TE::new(Ir::StrCmp(cmp, Box::new(l.ir), Box::new(r.ir)), DT::boolean()));
                }
                if matches!(cmp, Cmp::Eq | Cmp::Ne) && l.dt.ty != Ty::Null && r.dt.ty != Ty::Null {
                    // a host type's own `opEquals`
                    for (a, b) in [(&l, &r), (&r, &l)] {
                        let Ty::Native(n) = a.dt.ty else { continue };
                        let Some(cands) = self.api_types[n].methods.get("opEquals").cloned() else { continue };
                        if let Ok((sig, args)) = self.pick(&cands, vec![b.clone()], line, "opEquals") {
                            let call = Ir::Call(sig.callee, Some(Box::new(a.ir.clone())), args);
                            return Ok(TE::new(if cmp == Cmp::Ne { Ir::Not(Box::new(call)) } else { call }, DT::boolean()));
                        }
                    }
                }
                if prim_of(&l.dt).is_none() || prim_of(&r.dt).is_none() {
                    // handles: compared by identity
                    if matches!(cmp, Cmp::Eq | Cmp::Ne) {
                        return Ok(TE::new(Ir::Is(Box::new(l.ir), Box::new(r.ir), cmp == Cmp::Ne), DT::boolean()));
                    }
                    return err(line, "a comparison of values that are not numbers");
                }
                let lp = prim_of(&l.dt).expect("prim");
                let rp = prim_of(&r.dt).expect("prim");
                let p = if lp == Prim::Bool && rp == Prim::Bool {
                    Prim::Bool
                } else {
                    self.math_prim(&l, &r)
                };
                let lt = self.convert(l, &dt_of_prim(p), true, line)?;
                let rt = self.convert(r, &dt_of_prim(p), true, line)?;
                if let (Some(a), Some(b)) = (&lt.k, &rt.k) {
                    return Ok(TE::konst(Value::Bool(vm::compare(cmp, p, a, b)), DT::boolean()));
                }
                Ok(TE::new(Ir::Cmp(cmp, p, Box::new(lt.ir), Box::new(rt.ir)), DT::boolean()))
            }
            _ => unreachable!(),
        }
    }

    fn to_str(&mut self, te: TE, line: u32) -> R<TE> {
        if te.dt.ty == Ty::Str {
            return Ok(te);
        }
        let Some(p) = prim_of(&te.dt) else { return err(line, "no conversion to string") };
        if let Some(k) = &te.k {
            return Ok(TE::konst(Value::Str(Rc::from(vm::format_prim(k, p))), DT::new(Ty::Str)));
        }
        Ok(TE::new(Ir::ToStr(Box::new(te.ir), p), DT::new(Ty::Str)))
    }

    fn unary(&mut self, op: UnOp, x: &ast::Expr, line: u32) -> R<TE> {
        match op {
            UnOp::Not => {
                let c = self.expr(x)?;
                if c.dt.ty != Ty::Bool {
                    return err(line, "! on a value that is not a bool");
                }
                if let Some(k) = &c.k {
                    return Ok(TE::konst(Value::Bool(!k.as_bool()), DT::boolean()));
                }
                Ok(TE::new(Ir::Not(Box::new(c.ir)), DT::boolean()))
            }
            UnOp::Neg | UnOp::Plus => {
                let te = self.expr(x)?;
                let Some(p) = prim_of(&te.dt) else { return err(line, "- on a value that is not a number") };
                if op == UnOp::Plus {
                    return Ok(te);
                }
                // negation works in the signed type of the operand's size (`as_compiler.cpp`: uint8 -> int8...)
                let p = match p {
                    Prim::I(t) => Prim::I(match t.bytes() {
                        1 => IntTy::I8,
                        2 => IntTy::I16,
                        4 => IntTy::I32,
                        _ => IntTy::I64,
                    }),
                    other => other,
                };
                let te = self.convert(te, &dt_of_prim(p), true, line)?;
                if let Some(k) = &te.k {
                    let v = match p {
                        Prim::F32 => Value::F32(-(k.as_f64() as f32)),
                        Prim::F64 => Value::F64(-k.as_f64()),
                        Prim::I(t) => Value::Int(t.wrap(k.as_i64().wrapping_neg())),
                        Prim::Bool => return err(line, "- on a bool"),
                    };
                    return Ok(TE::konst(v, dt_of_prim(p)));
                }
                Ok(TE::new(Ir::Neg(p, Box::new(te.ir)), dt_of_prim(p)))
            }
            UnOp::BitNot => {
                let te = self.expr(x)?;
                let Some(Prim::I(t)) = prim_of(&te.dt) else { return err(line, "~ on a value that is not an integer") };
                // `~` works in the unsigned type of the operand's size
                let p = Prim::I(match t.bytes() {
                    1 => IntTy::U8,
                    2 => IntTy::U16,
                    4 => IntTy::U32,
                    _ => IntTy::U64,
                });
                let te = self.convert(te, &dt_of_prim(p), true, line)?;
                if let (Some(k), Prim::I(t)) = (&te.k, p) {
                    return Ok(TE::konst(Value::Int(t.wrap(!k.as_i64())), dt_of_prim(p)));
                }
                Ok(TE::new(Ir::BitNot(p, Box::new(te.ir)), dt_of_prim(p)))
            }
            UnOp::PreInc | UnOp::PreDec | UnOp::PostInc | UnOp::PostDec => {
                let te = self.expr(x)?;
                let Some(place) = te.place.clone() else { return err(line, "++/-- on a value that is not a variable") };
                let Some(p) = prim_of(&te.dt) else { return err(line, "++/-- on a value that is not a number") };
                let inc = matches!(op, UnOp::PreInc | UnOp::PostInc);
                let post = matches!(op, UnOp::PostInc | UnOp::PostDec);
                Ok(TE::new(Ir::IncDec(Box::new(place), p, inc, post), te.dt.unconst()))
            }
            UnOp::Handle => {
                // `@x`: the handle itself
                let mut te = self.expr(x)?;
                if te.func.is_some() {
                    return Ok(te);
                }
                te.dt.handle = true;
                Ok(te)
            }
        }
    }

    fn assign(&mut self, op: Option<BinOp>, a: &ast::Expr, b: &ast::Expr, line: u32) -> R<TE> {
        // `@a = b`: a handle assignment
        let handle_assign = matches!(&a.kind, ExprKind::Unary(UnOp::Handle, _));
        let target = match &a.kind {
            ExprKind::Unary(UnOp::Handle, inner) => inner.as_ref(),
            _ => a,
        };
        // `arr.length = n` (`array<T>::set_length`)
        if let (None, ExprKind::Member(o, name)) = (op, &target.kind) {
            if name == "length" {
                let obj = self.expr(o)?;
                if let Ty::Array(elem) = obj.dt.ty.clone() {
                    let n = self.expr(b)?;
                    return self.array_method(obj, &elem, "resize", vec![n], line);
                }
            }
        }
        let lhs = self.expr(target)?;
        if let (None, false, Ty::Native(n)) = (op, handle_assign, &lhs.dt.ty) {
            // a host object: its `opAssign` copies into it (a value type held by a variable is replaced whole)
            let value = self.api_types[*n].value_type;
            if let Some(cands) = self.api_types[*n].methods.get("opAssign").cloned() {
                if lhs.place.is_none() || !value {
                    let rhs = self.expr(b)?;
                    let (sig, args) = self.pick(&cands, vec![rhs], line, "opAssign")?;
                    return Ok(TE::new(Ir::Call(sig.callee, Some(Box::new(lhs.ir)), args), lhs.dt));
                }
                // (`appearance = STRING::DARK`)
                if !matches!(b.kind, ExprKind::List(_)) && self.m.native_value_fields.get(n).is_some_and(|f| !f.is_empty()) {
                    let rhs = self.expr(b)?;
                    if rhs.dt.ty != lhs.dt.ty {
                        let (sig, args) = self.pick(&cands, vec![rhs], line, "opAssign")?;
                        return Ok(TE::new(Ir::Call(sig.callee, Some(Box::new(lhs.ir)), args), lhs.dt));
                    }
                }
            }
        }
        let place = match &lhs.place {
            Some(p) => p.clone(),
            // `this = other` copies the fields
            None if op.is_none() && !handle_assign && matches!((&target.kind, &lhs.dt.ty), (ExprKind::This, Ty::Class(_))) => Place::Dummy(lhs.ir.clone()),
            None => return err(line, "the left side of an assignment is not a variable"),
        };
        let rhs = match &b.kind {
            ExprKind::List(l) => {
                let ir = self.init_list(&lhs.dt, l, line)?;
                TE::new(ir, DT { handle: false, ..lhs.dt.clone() })
            }
            _ => self.expr(b)?,
        };
        match op {
            None => {
                if lhs.dt.ty == Ty::Str || prim_of(&lhs.dt).is_some() {
                    let rhs = self.convert(rhs, &lhs.dt.unconst(), false, line)?;
                    return Ok(TE::new(Ir::Assign(Box::new(place), Box::new(rhs.ir)), lhs.dt.unconst()));
                }
                let is_object = matches!(lhs.dt.ty, Ty::Class(_) | Ty::Array(_));
                if is_object && !handle_assign {
                    // value assignment into the object (also through a handle variable)
                    let rhs = self.convert(rhs, &DT { handle: false, ..lhs.dt.clone() }, false, line)?;
                    return Ok(TE::new(Ir::CopyInto(Box::new(place), Box::new(rhs.ir)), lhs.dt));
                }
                // handles, host types, function handles
                let rhs = self.convert(rhs, &lhs.dt.unconst(), false, line)?;
                let v = if handle_assign { rhs.ir } else { self.value_of(rhs, &DT { handle: false, ..lhs.dt.clone() }) };
                Ok(TE::new(Ir::Assign(Box::new(place), Box::new(v)), lhs.dt))
            }
            Some(BinOp::Add) if lhs.dt.ty == Ty::Str => {
                let rs = self.to_str(rhs, line)?;
                let read = lhs.ir.clone();
                Ok(TE::new(Ir::Assign(Box::new(place), Box::new(Ir::StrAdd(Box::new(read), Box::new(rs.ir)))), DT::new(Ty::Str)))
            }
            Some(op) => {
                let Some(pp) = prim_of(&lhs.dt) else { return err(line, "a compound assignment to a value that is not a number") };
                let mut lv = lhs.clone();
                lv.k = None;
                let (arith, p) = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod | BinOp::Pow => {
                        let p = self.math_prim(&lv, &rhs);
                        let a = match op {
                            BinOp::Add => Arith::Add,
                            BinOp::Sub => Arith::Sub,
                            BinOp::Mul => Arith::Mul,
                            BinOp::Div => Arith::Div,
                            BinOp::Mod => Arith::Mod,
                            _ => Arith::Pow,
                        };
                        (a, p)
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                        let p = self.bitwise_prim(&lv, &rhs, false, line)?;
                        (
                            match op {
                                BinOp::BitAnd => Arith::And,
                                BinOp::BitOr => Arith::Or,
                                _ => Arith::Xor,
                            },
                            p,
                        )
                    }
                    BinOp::Shl | BinOp::Shr | BinOp::UShr => {
                        let p = self.bitwise_prim(&lv, &rhs, true, line)?;
                        let rhs = self.convert(rhs, &DT::uint(), true, line)?;
                        let a = match op {
                            BinOp::Shl => Arith::Shl,
                            BinOp::Shr => Arith::Shr,
                            _ => Arith::Sar,
                        };
                        return Ok(TE::new(Ir::Compound(Box::new(place), a, pp, p, Box::new(rhs.ir)), lhs.dt.unconst()));
                    }
                    _ => return err(line, "not an assignment operator"),
                };
                let rhs = self.convert(rhs, &dt_of_prim(p), true, line)?;
                Ok(TE::new(Ir::Compound(Box::new(place), arith, pp, p, Box::new(rhs.ir)), lhs.dt.unconst()))
            }
        }
    }

    fn member(&mut self, o: &ast::Expr, name: &str, line: u32) -> R<TE> {
        // `Ns::x.y` parsed as a member of a name: try the scoped enum or namespace path first
        let obj = self.expr(o)?;
        match obj.dt.ty.clone() {
            Ty::Class(c) => {
                if let Some(te) = self.member_of_class(obj.ir.clone(), c, name, line)? {
                    return Ok(te);
                }
                err(line, format!("{} has no member {name}", self.m.classes[c].name))
            }
            Ty::Native(n) => {
                let t = &self.api_types[n];
                if let Some((dt, id)) = t.props.get(name).cloned() {
                    if t.value_type {
                        let mut read = Ir::Field(Box::new(obj.ir.clone()), id as u32);
                        // a shared texture setting slot holds what its last writer gave (a flag or a byte): read as this view's type
                        if self.m.texture_types.contains(&n) && id >= 2 {
                            if let Some(p) = prim_of(&dt) {
                                read = Ir::Conv(Box::new(read), Prim::I(IntTy::I64), p);
                            }
                        }
                        return Ok(TE::new(read, dt).with_place(Place::Field(obj.ir, id as u32)));
                    }
                    return Ok(TE::new(Ir::NativeProp(Some(Box::new(obj.ir.clone())), id), dt).with_place(Place::NativeProp(Some(obj.ir), id)));
                }
                let g = t.methods.get(&format!("get_{name}")).and_then(|v| v.iter().find(|s| s.params.is_empty()).cloned());
                let s = t.methods.get(&format!("set_{name}")).and_then(|v| v.iter().find(|s| s.params.len() == 1).cloned());
                let gi = t.methods.get(&format!("get_{name}")).and_then(|v| v.iter().find(|s| s.params.len() == 1).cloned());
                if g.is_none() && s.is_none() {
                    if let Some(gi) = gi {
                        // an indexed property of an object (`jjPLAYER.ammo[WEAPON::x]`)
                        let si = t.methods.get(&format!("set_{name}")).and_then(|v| v.iter().find(|s| s.params.len() == 2).cloned());
                        let mut te = TE::new(Ir::K(Value::Void), gi.ret.clone());
                        te.indexed = Some((Some(gi.callee.clone()), si.map(|s| s.callee), gi.params.clone(), Some(obj.ir)));
                        return Ok(te);
                    }
                    if t.methods.contains_key(name) {
                        let mut te = TE::new(Ir::K(Value::Void), DT::void());
                        te.func = Some((Vec::new(), Some(obj.ir)));
                        return Ok(te);
                    }
                    return err(line, format!("no member {name}"));
                }
                let dt = g.as_ref().map(|g| g.ret.clone()).or_else(|| s.as_ref().map(|s| s.params[0].0.clone())).unwrap_or(DT::void());
                let gc = g.map(|g| g.callee);
                let ir = match &gc {
                    Some(g) => Ir::Get(g.clone(), Some(Box::new(obj.ir.clone())), None),
                    None => Ir::K(Value::Void),
                };
                let mut te = TE::new(ir, dt);
                if let Some(s) = s {
                    te.place = Some(Place::Accessor(gc, s.callee, Some(obj.ir), None));
                }
                Ok(te)
            }
            Ty::Array(elem) if name == "length" => self.array_method(obj, &elem, "length", Vec::new(), line),
            Ty::Str if name == "length" => self.string_method(obj, "length", Vec::new(), line),
            _ => err(line, format!("no member {name} on this type")),
        }
    }

    fn index(&mut self, a: &ast::Expr, idx: &[ast::Expr], line: u32) -> R<TE> {
        let base = self.expr(a)?;
        let Some(i) = idx.first() else { return err(line, "an empty index") };
        let it = self.expr(i)?;
        let mut its = vec![it.clone()];
        for x in &idx[1..] {
            its.push(self.expr(x)?);
        }
        if its.len() > 1 && (base.indexed.is_some() || !matches!(base.dt.ty, Ty::Class(_) | Ty::Native(_))) {
            return err(line, "only one index is allowed here");
        }
        if let Some((g, s, params, this)) = base.indexed.clone() {
            let pdt = params.first().map(|p| p.0.clone()).unwrap_or(DT::int());
            let it = self.convert(it, &pdt, false, line)?;
            let ir = match &g {
                Some(g) => Ir::Get(g.clone(), this.clone().map(Box::new), Some(Box::new(it.ir.clone()))),
                None => Ir::K(Value::Void),
            };
            let mut te = TE::new(ir, base.dt.clone());
            if let Some(s) = s {
                te.place = Some(Place::Accessor(g, s, this, Some(it.ir)));
            }
            return Ok(te);
        }
        match &base.dt.ty {
            Ty::Array(elem) => {
                let it = self.convert(it, &DT::uint(), false, line)?;
                let dt = (**elem).clone();
                Ok(TE::new(Ir::Elem(Box::new(base.ir.clone()), Box::new(it.ir.clone())), dt).with_place(Place::Elem(base.ir, it.ir)))
            }
            Ty::Str => {
                let it = self.convert(it, &DT::uint(), false, line)?;
                let mut te = TE::new(Ir::StrByte(Box::new(base.ir.clone()), Box::new(it.ir.clone())), DT::new(Ty::Int(IntTy::U8)));
                if let Some(p @ (Place::Local(_) | Place::Global(_) | Place::Field(..) | Place::Elem(..))) = &base.place {
                    te.place = Some(Place::StrByte(Box::new(p.clone()), it.ir));
                }
                Ok(te)
            }
            Ty::Class(c) => {
                let c = *c;
                let Some(ms) = self.class_decls[c].methods.get("opIndex").cloned() else { return err(line, "no opIndex") };
                let cands: Vec<Sig> = ms.into_iter().map(|(_, s)| s).collect();
                let (sig, args) = self.pick(&cands, its, line, "opIndex")?;
                Ok(TE::new(Ir::Call(sig.callee, Some(Box::new(base.ir)), args), sig.ret))
            }
            Ty::Native(n) => {
                let n = *n;
                let ms = self.api_types[n].methods.get("opIndex").cloned().or_else(|| self.api_types[n].methods.get("get_opIndex").cloned());
                let Some(cands) = ms else { return err(line, "no opIndex") };
                let (sig, args) = self.pick(&cands, its, line, "opIndex")?;
                let mut te = TE::new(Ir::Call(sig.callee.clone(), Some(Box::new(base.ir.clone())), args), sig.ret.clone());
                if let Some(sets) = self.api_types[n].methods.get("set_opIndex").cloned() {
                    if let Some(s) = sets.first() {
                        let pdt = sig.params.first().map(|p| p.0.clone()).unwrap_or(DT::int());
                        let it = self.convert(it, &pdt, false, line)?;
                        te.place = Some(Place::Accessor(Some(sig.callee), s.callee.clone(), Some(base.ir), Some(it.ir)));
                    }
                } else {
                    // returns a reference (`jjPIXELMAP[x, y]`)
                    te.place = Some(match (&sig.callee, &te.ir) {
                        (Callee::Native(id), Ir::Call(_, _, args)) => Place::HostIndex(*id, base.ir, args.clone()),
                        _ => Place::Dummy(te.ir.clone()),
                    });
                }
                Ok(te)
            }
            _ => err(line, "an index on a value that is not an array"),
        }
    }

    /// Picks the best overload for `args` (lowest total conversion cost) and builds the arguments
    fn pick(&mut self, cands: &[Sig], args: Vec<TE>, line: u32, what: &str) -> R<(Sig, Vec<Arg>)> {
        let named = args.iter().any(|a| a.name.is_some());
        let mut best: Option<(u32, usize)> = None;
        for (n, s) in cands.iter().enumerate() {
            let required = s.params.len() - s.defaults.iter().rev().take_while(|d| d.is_some()).count().min(s.params.len());
            if (args.len() < required && !named) || (args.len() > s.params.len() && !s.variadic) {
                continue;
            }
            let Some(slots) = slots_of(s, &args) else { continue };
            let mut cost = 0;
            let mut ok = true;
            for (a, (p, r)) in args.iter().zip(&slots).filter_map(|(a, i)| Some((a, s.params.get(*i)?))) {
                if *r == RefKind::Out || *r == RefKind::InOut && prim_of(p).is_some() {
                    if a.place.is_none() {
                        if *r == RefKind::Out && discards(a) {
                            continue;
                        }
                        ok = false;
                        break;
                    }
                }
                match self.conv_cost(a, p) {
                    Some(c) => cost += c,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && best.is_none_or(|(b, _)| cost < b) {
                best = Some((cost, n));
            }
        }
        let Some((_, n)) = best else { return err(line, format!("no matching {what} for these arguments")) };
        let sig = cands[n].clone();
        let mut out = Vec::new();
        let slots = slots_of(&sig, &args).unwrap_or_default();
        let count = args.len().max(sig.params.len());
        let mut given: Vec<Option<TE>> = (0..count).map(|_| None).collect();
        for (a, i) in args.into_iter().zip(slots) {
            given[i] = Some(a);
        }
        for (i, a) in given.into_iter().enumerate() {
            let Some(a) = a else {
                // the default
                let Some(d) = sig.defaults.get(i).cloned().flatten() else { break };
                if matches!(&d.kind, ExprKind::Name(n) if n.len() == 1 && n[0] == "void") {
                    // `&out x = void`: what the function hands out is dropped
                    out.push(Arg::Out(Place::Dummy(Ir::Default(sig.params[i].0.unconst())), None));
                    continue;
                }
                let te = self.expr(&d)?;
                let te = self.convert(te, &sig.params[i].0, false, line)?;
                out.push(Arg::Val(te.ir));
                continue;
            };
            let (p, r) = sig.params.get(i).cloned().unwrap_or((DT::new(Ty::Any), RefKind::None));
            if let Some(l) = &a.list {
                let ir = self.init_list(&DT { handle: false, ..p.unconst() }, l, line)?;
                out.push(Arg::Val(ir));
                continue;
            }
            if r == RefKind::Out && a.place.is_none() {
                // `void`, `null` or 0 (checked in the loop above)
                out.push(Arg::Out(Place::Dummy(Ir::Default(p.unconst())), None));
                continue;
            }
            if r == RefKind::Out || (r == RefKind::InOut && prim_of(&p).is_some()) {
                let place = a.place.clone().expect("checked");
                let conv = match (prim_of(&p), prim_of(&a.dt)) {
                    (Some(pp), Some(lp)) if pp != lp => Some((pp, lp)),
                    // `?&out`: the widest type of the variable's kind
                    (None, Some(Prim::I(t))) if p.ty == Ty::Any => Some((Prim::I(IntTy::I64), Prim::I(t))),
                    (None, Some(Prim::F32)) if p.ty == Ty::Any => Some((Prim::F64, Prim::F32)),
                    _ => None,
                };
                out.push(Arg::Out(place, conv));
            } else {
                let te = self.convert(a, &p, false, line)?;
                let v = if p.handle || r != RefKind::None { te.ir } else { self.value_of(te, &p) };
                out.push(Arg::Val(v));
            }
        }
        Ok((sig, out))
    }

    fn call(&mut self, f: &ast::Expr, args: &[(Option<String>, ast::Expr)], line: u32) -> R<TE> {
        let tes = args.iter().map(|(n, a)| Ok(TE { name: n.clone(), ..self.arg(a)? })).collect::<R<Vec<_>>>()?;
        match &f.kind {
            ExprKind::Name(parts) => {
                let name = parts.last().cloned().unwrap_or_default();
                // super(...)
                if parts.len() == 1 && name == "super" {
                    let Some(c) = self.cur_class else { return err(line, "super outside a class") };
                    let Some(base) = self.m.classes[c].base else { return err(line, "super without a base class") };
                    let cands: Vec<Sig> = self.class_decls[base].ctors.iter().map(|(_, s)| s.clone()).collect();
                    if cands.is_empty() {
                        return Ok(TE::new(Ir::SuperCtor(base, None, Vec::new()), DT::void()));
                    }
                    let (sig, a) = self.pick(&cands, tes, line, "super constructor")?;
                    let Callee::Direct(f) = sig.callee else { unreachable!() };
                    return Ok(TE::new(Ir::SuperCtor(base, Some(f), a), DT::void()));
                }
                // a local function handle
                if parts.len() == 1 {
                    if let Some((slot, dt)) = self.lookup_local(&name) {
                        if let Ty::Func(fd) = dt.ty {
                            let ret = self.funcdefs.get(fd).map(|f| f.0.clone()).unwrap_or(DT::new(Ty::Any));
                            let a = tes.into_iter().map(|t| Arg::Val(t.ir)).collect();
                            return Ok(TE::new(Ir::CallPtr(Box::new(Ir::Local(slot)), a), ret));
                        }
                    }
                }
                // a method of this class
                if parts.len() == 1 {
                    if let Some(c) = self.cur_class {
                        if let Some(ms) = self.class_decls[c].methods.get(&name).cloned() {
                            let cands: Vec<Sig> = ms.into_iter().map(|(_, s)| s).collect();
                            let (sig, a) = self.pick(&cands, tes, line, &name)?;
                            return Ok(TE::new(Ir::Call(sig.callee, Some(Box::new(Ir::This)), a), sig.ret));
                        }
                    }
                }
                // `Base::method()` from a derived class: a direct call
                if parts.len() >= 2 {
                    if let (Some(c), Some(&bc)) = (self.cur_class, self.find_in(&self.classes, &parts[..parts.len() - 1])) {
                        if self.m.is_a(c, bc) {
                            if let Some(ms) = self.class_decls[bc].methods.get(&name).cloned() {
                                let cands: Vec<Sig> = ms.iter().map(|(i, s)| Sig { callee: Callee::Direct(*i), ..s.clone() }).collect();
                                let (sig, a) = self.pick(&cands, tes, line, &name)?;
                                return Ok(TE::new(Ir::Call(sig.callee, Some(Box::new(Ir::This)), a), sig.ret));
                            }
                        }
                    }
                }
                // a type: a constructor or a conversion
                let tname = parts.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("::");
                if let Some(dt) = self.find_type(&tname) {
                    return self.construct(&dt, tes, line);
                }
                // functions: the script's and the host's
                let mut cands: Vec<Sig> = Vec::new();
                if let Some(fs) = self.find_in(&self.funcs, parts) {
                    cands.extend(fs.iter().map(|(_, s)| s.clone()));
                }
                if let Some(fs) = self.find_in(&self.api_funcs, parts) {
                    cands.extend(fs.iter().cloned());
                }
                if cands.is_empty() {
                    if let Some(te) = self.builtin_call(&tname, &tes, line)? {
                        return Ok(te);
                    }
                    // a global function handle variable, or an object with opCall()
                    if let Ok(te) = self.name(parts, line) {
                        if self.callable(&te) {
                            return self.call_value(te, tes, line);
                        }
                    }
                    return err(line, format!("unknown function {}", parts.join("::")));
                }
                let (sig, a) = self.pick(&cands, tes, line, &name)?;
                Ok(TE::new(Ir::Call(sig.callee, None, a), sig.ret))
            }
            ExprKind::Member(o, name) => {
                let obj = self.expr(o)?;
                match obj.dt.ty.clone() {
                    Ty::Class(c) => {
                        let Some(ms) = self.class_decls[c].methods.get(name).cloned() else {
                            // a function handle field
                            if let Some(te) = self.member_of_class(obj.ir.clone(), c, name, line)? {
                                if let Ty::Func(fd) = te.dt.ty {
                                    let ret = self.funcdefs.get(fd).map(|f| f.0.clone()).unwrap_or(DT::new(Ty::Any));
                                    let a = tes.into_iter().map(|t| Arg::Val(t.ir)).collect();
                                    return Ok(TE::new(Ir::CallPtr(Box::new(te.ir), a), ret));
                                }
                            }
                            return err(line, format!("{} has no method {name}", self.m.classes[c].name));
                        };
                        let cands: Vec<Sig> = ms.into_iter().map(|(_, s)| s).collect();
                        let (sig, a) = self.pick(&cands, tes, line, name)?;
                        Ok(TE::new(Ir::Call(sig.callee, Some(Box::new(obj.ir)), a), sig.ret))
                    }
                    Ty::Native(n) => {
                        let Some(cands) = self.api_types[n].methods.get(name).cloned() else { return err(line, format!("no method {name}")) };
                        let (sig, a) = self.pick(&cands, tes, line, name)?;
                        Ok(TE::new(Ir::Call(sig.callee, Some(Box::new(obj.ir)), a), sig.ret))
                    }
                    Ty::Array(elem) => self.array_method(obj, &elem, name, tes, line),
                    Ty::Str => self.string_method(obj, name, tes, line),
                    _ => err(line, format!("no method {name} on this type")),
                }
            }
            _ => {
                let te = self.expr(f)?;
                self.call_value(te, tes, line)
            }
        }
    }

    /// The `opCall()`s of an object
    fn op_calls(&self, te: &TE) -> Option<Vec<Sig>> {
        match te.dt.ty {
            Ty::Native(n) => self.api_types[n].methods.get("opCall").cloned(),
            Ty::Class(c) => self.class_decls[c].methods.get("opCall").map(|ms| ms.iter().map(|(_, s)| s.clone()).collect()),
            _ => None,
        }
    }

    fn callable(&self, te: &TE) -> bool {
        matches!(te.dt.ty, Ty::Func(_)) || self.op_calls(te).is_some()
    }

    /// A call of a value: a function handle, or an object with `opCall()`
    fn call_value(&mut self, te: TE, tes: Vec<TE>, line: u32) -> R<TE> {
        if let Some(cands) = self.op_calls(&te) {
            let (sig, a) = self.pick(&cands, tes, line, "opCall")?;
            return Ok(TE::new(Ir::Call(sig.callee, Some(Box::new(te.ir)), a), sig.ret));
        }
        let Ty::Func(fd) = te.dt.ty else { return err(line, "a call of something that is not a function") };
        let ret = self.funcdefs.get(fd).map(|f| f.0.clone()).unwrap_or(DT::new(Ty::Any));
        let a = tes.into_iter().map(|t| Arg::Val(t.ir)).collect();
        Ok(TE::new(Ir::CallPtr(Box::new(te.ir), a), ret))
    }

    /// Gives a lambda (not compiled yet) the types its use asks for
    fn type_lambda(&mut self, f: usize, ret: DT, params: &[(DT, RefKind)]) {
        let func = &mut self.m.funcs[f];
        if func.ret.ty == Ty::Any {
            func.ret = ret;
        }
        for (p, want) in func.params.iter_mut().zip(params) {
            if p.0.ty == Ty::Any {
                p.0 = want.0.clone();
            }
        }
    }

    /// A host object used as a number: its `opImplConv` (`jjANIMSET`, `jjANIMATION`), anything else as it is
    fn impl_conv(&self, te: TE) -> TE {
        if let Ty::Native(n) = te.dt.ty {
            if let Some(sig) = self.api_types[n].methods.get("opImplConv").and_then(|v| v.first()) {
                return TE::new(Ir::Call(sig.callee.clone(), Some(Box::new(te.ir)), Vec::new()), sig.ret.clone());
            }
        }
        te
    }

    fn array_method(&mut self, obj: TE, elem: &Rc<DT>, name: &str, tes: Vec<TE>, line: u32) -> R<TE> {
        let e = (**elem).clone();
        if name == "sort" {
            // `sort(less, startAt = 0, count = uint(-1))`
            let mut it = tes.into_iter();
            let Some(less) = it.next() else { return err(line, "array sort: wrong argument count") };
            let less = match (&less.func, &less.ir) {
                (Some((fs, this)), _) => Ir::FuncPtr(fs[0], this.clone().map(Box::new)),
                (None, Ir::FuncPtr(f, None)) => {
                    self.type_lambda(*f, DT::boolean(), &[(e.clone(), RefKind::In), (e.clone(), RefKind::In)]);
                    less.ir
                }
                _ => less.ir,
            };
            let mut args = vec![less];
            for t in it {
                args.push(self.convert(t, &DT::uint(), false, line)?.ir);
            }
            return Ok(TE::new(Ir::Arr(ArrOp::Sort, Box::new(obj.ir), args), DT::void()));
        }
        let (op, ret, params): (ArrOp, DT, Vec<DT>) = match name {
            "length" | "size" => (ArrOp::Len, DT::uint(), vec![]),
            "isEmpty" | "empty" => (ArrOp::IsEmpty, DT::boolean(), vec![]),
            "resize" => (ArrOp::Resize, DT::void(), vec![DT::uint()]),
            "reserve" => (ArrOp::Reserve, DT::void(), vec![DT::uint()]),
            "insertLast" | "push_back" => (ArrOp::InsertLast, DT::void(), vec![e.clone()]),
            "insertAt" => (ArrOp::InsertAt, DT::void(), vec![DT::uint(), e.clone()]),
            "removeAt" => (ArrOp::RemoveAt, DT::void(), vec![DT::uint()]),
            "removeLast" | "pop_back" => (ArrOp::RemoveLast, DT::void(), vec![]),
            "removeRange" => (ArrOp::RemoveRange, DT::void(), vec![DT::uint(), DT::uint()]),
            "sortAsc" => (ArrOp::SortAsc, DT::void(), vec![]),
            "sortDesc" => (ArrOp::SortDesc, DT::void(), vec![]),
            "reverse" => (ArrOp::Reverse, DT::void(), vec![]),
            "find" => (ArrOp::Find, DT::int(), if tes.len() > 1 { vec![DT::uint(), e.clone()] } else { vec![e.clone()] }),
            "findByRef" => (ArrOp::FindByRef, DT::int(), if tes.len() > 1 { vec![DT::uint(), e.clone()] } else { vec![e.clone()] }),
            _ => return err(line, format!("arrays have no method {name}")),
        };
        if tes.len() != params.len() {
            return err(line, format!("array {name}: wrong argument count"));
        }
        let mut args = Vec::new();
        for (t, p) in tes.into_iter().zip(&params) {
            let t = self.convert(t, p, false, line)?;
            args.push(t.ir);
        }
        Ok(TE::new(Ir::Arr(op, Box::new(obj.ir), args), ret))
    }

    fn string_method(&mut self, obj: TE, name: &str, tes: Vec<TE>, line: u32) -> R<TE> {
        let s = DT::new(Ty::Str);
        let (op, ret, params, mutating): (StrOp, DT, Vec<DT>, bool) = match name {
            "length" | "size" => (StrOp::Len, DT::uint(), vec![], false),
            "isEmpty" | "empty" => (StrOp::IsEmpty, DT::boolean(), vec![], false),
            "substr" => (StrOp::Substr, s.clone(), vec![DT::uint(), DT::int()], false),
            "findFirst" => (StrOp::FindFirst, DT::int(), vec![s.clone(), DT::uint()], false),
            "findLast" => (StrOp::FindLast, DT::int(), vec![s.clone(), DT::int()], false),
            "findFirstOf" => (StrOp::FindFirstOf, DT::int(), vec![s.clone(), DT::uint()], false),
            "findLastOf" => (StrOp::FindLastOf, DT::int(), vec![s.clone(), DT::int()], false),
            "findFirstNotOf" => (StrOp::FindFirstNotOf, DT::int(), vec![s.clone(), DT::uint()], false),
            "findLastNotOf" => (StrOp::FindLastNotOf, DT::int(), vec![s.clone(), DT::int()], false),
            "insert" => (StrOp::Insert, DT::void(), vec![DT::uint(), s.clone()], true),
            "erase" => (StrOp::Erase, DT::void(), vec![DT::uint(), DT::int()], true),
            "resize" => (StrOp::Resize, DT::void(), vec![DT::uint()], true),
            "toUpper" => (StrOp::ToUpper, s.clone(), vec![], false),
            "toLower" => (StrOp::ToLower, s.clone(), vec![], false),
            "split" => (StrOp::Split, DT::handle_of(Ty::Array(Rc::new(s.clone()))), vec![s.clone()], false),
            _ => return err(line, format!("strings have no method {name}")),
        };
        if tes.len() > params.len() {
            return err(line, format!("string {name}: too many arguments"));
        }
        let mut args = Vec::new();
        for (t, p) in tes.into_iter().zip(&params) {
            let t = self.convert(t, p, false, line)?;
            args.push(t.ir);
        }
        let call = Ir::Str(op, Box::new(obj.ir.clone()), args);
        if mutating {
            // the string methods that change it: the new value is stored back
            let Some(place) = obj.place else { return err(line, format!("string {name} on a temporary")) };
            return Ok(TE::new(Ir::Assign(Box::new(place), Box::new(call)), DT::void()));
        }
        Ok(TE::new(call, ret))
    }

    /// The engine's functions (math, string formatting)
    fn builtin_call(&mut self, name: &str, tes: &[TE], line: u32) -> R<Option<TE>> {
        // (the C++ registers only the `float` versions: `cosf`, `sqrtf`, `fabsf`...)
        let dbl = false;
        let fdt = DT::new(Ty::F32);
        let conv = |this: &mut Self, ts: &[TE], dts: &[DT]| -> R<Vec<Ir>> { ts.iter().zip(dts).map(|(t, d)| this.convert(t.clone(), d, false, line).map(|t| t.ir)).collect() };
        if let Some(n) = MATH1.iter().find(|n| **n == name) {
            if tes.len() != 1 {
                return err(line, format!("{name} takes one argument"));
            }
            let a = conv(self, tes, &[fdt.clone()])?;
            return Ok(Some(TE::new(Ir::Builtin(Builtin::Math1(n, dbl), a), fdt)));
        }
        if let Some(n) = MATH2.iter().find(|n| **n == name) {
            if tes.len() != 2 {
                return err(line, format!("{name} takes two arguments"));
            }
            let a = conv(self, tes, &[fdt.clone(), fdt.clone()])?;
            return Ok(Some(TE::new(Ir::Builtin(Builtin::Math2(n, dbl), a), fdt)));
        }
        let s = DT::new(Ty::Str);
        Ok(Some(match name {
            "abs" if tes.len() == 1 => {
                // `float abs(float)` (`fabsf`) is the only one
                let a = conv(self, tes, &[fdt.clone()])?;
                TE::new(Ir::Builtin(Builtin::Abs(Prim::F32), a), fdt)
            }
            "closeTo" => {
                let mut d = vec![fdt.clone(), fdt.clone(), fdt.clone()];
                d.truncate(tes.len());
                let a = conv(self, tes, &d)?;
                TE::new(Ir::Builtin(Builtin::CloseTo, a), DT::boolean())
            }
            "formatInt" | "formatUInt" | "formatFloat" => {
                let first = match name {
                    "formatInt" => DT::new(Ty::Int(IntTy::I64)),
                    "formatUInt" => DT::new(Ty::Int(IntTy::U64)),
                    _ => DT::new(Ty::F64),
                };
                let mut d = vec![first, s.clone(), DT::uint(), DT::uint()];
                d.truncate(tes.len());
                let a = conv(self, tes, &d)?;
                let b = match name {
                    "formatInt" => Builtin::FormatInt,
                    "formatUInt" => Builtin::FormatUInt,
                    _ => Builtin::FormatFloat,
                };
                TE::new(Ir::Builtin(b, a), s)
            }
            "parseInt" | "parseUInt" | "parseFloat" if tes.len() > if name == "parseFloat" { 1 } else { 2 } => {
                return err(line, format!("{name}: the byteCount argument is not supported"));
            }
            "parseInt" | "parseUInt" => {
                let mut d = vec![s.clone(), DT::uint()];
                d.truncate(tes.len());
                let a = conv(self, tes, &d)?;
                if name == "parseInt" {
                    TE::new(Ir::Builtin(Builtin::ParseInt, a), DT::new(Ty::Int(IntTy::I64)))
                } else {
                    TE::new(Ir::Builtin(Builtin::ParseUInt, a), DT::new(Ty::Int(IntTy::U64)))
                }
            }
            "parseFloat" => {
                let a = conv(self, &tes[..1.min(tes.len())], &[s.clone()])?;
                TE::new(Ir::Builtin(Builtin::ParseFloat, a), DT::new(Ty::F64))
            }
            "join" if tes.len() == 2 => {
                let a = vec![tes[0].ir.clone(), conv(self, &tes[1..], &[s.clone()])?.remove(0)];
                TE::new(Ir::Builtin(Builtin::Join, a), s)
            }
            _ => return Ok(None),
        }))
    }
}

fn qualify(ns: &str, name: &str) -> String {
    if ns.is_empty() {
        name.to_string()
    } else {
        format!("{ns}::{name}")
    }
}

fn at(mut e: CompileError, line: u32) -> CompileError {
    if e.line == 0 {
        e.line = line;
    }
    e
}

/// An argument AngelScript lets an `&out` parameter drop instead of assigning (`asCCompiler`: a void
/// expression, the null constant, or a primitive constant 0)
fn discards(a: &TE) -> bool {
    match &a.k {
        Some(Value::Void) => true,
        Some(Value::Ref(None)) => a.dt.ty == Ty::Null,
        Some(Value::Int(0)) | Some(Value::Bool(false)) => true,
        Some(Value::F32(f)) => f.to_bits() == 0,
        Some(Value::F64(f)) => f.to_bits() == 0,
        _ => false,
    }
}
