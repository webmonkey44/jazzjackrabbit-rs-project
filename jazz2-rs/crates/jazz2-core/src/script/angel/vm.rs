//! The interpreter: runs the compiled functions of a [`Module`] against a [`Host`] (the registered API). The
//! arithmetic is AngelScript's virtual machine's (`as_context.cpp`): 32/64-bit integers wrapping, `/` and `%`
//! by zero raising "Divide by zero", `>>` logical and `>>>` arithmetic, shift counts as the x86 masks them,
//! float to integer as the x86's truncating conversion (out of range: the "integer indefinite" value).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::ast::RefKind;
use super::ir::*;
use super::types::*;

/// A compiled script function
#[derive(Debug, Default)]
pub struct Function {
    pub name: String,
    pub class: Option<usize>,
    pub params: Vec<(DT, RefKind)>,
    pub ret: DT,
    pub nlocals: u32,
    pub body: Vec<St>,
    /// A constructor that calls `super(...)` itself (else the base class is constructed by default first)
    pub explicit_super: bool,
}

impl Default for DT {
    fn default() -> Self {
        DT::void()
    }
}

#[derive(Debug, Default)]
pub struct ClassInfo {
    pub name: String,
    pub base: Option<usize>,
    pub interfaces: Vec<usize>,
    /// all fields, the base class's first
    pub fields: Vec<(String, DT)>,
    /// the function initializing this class's own fields
    pub field_init: Option<usize>,
    /// interned method signature -> function (inherited ones included)
    pub vtable: HashMap<usize, usize>,
    pub is_interface: bool,
    pub default_ctor: Option<usize>,
}

#[derive(Debug, Default)]
pub struct Module {
    pub funcs: Vec<Function>,
    pub classes: Vec<ClassInfo>,
    pub globals: Vec<(String, DT)>,
    /// the function initializing the globals
    pub init: Option<usize>,
    /// the host value types' fields (by native type)
    pub native_value_fields: HashMap<usize, Vec<DT>>,
    /// the host value types that are views of a layer's shared texture settings (`jjLAYERWAVE`, ...)
    pub texture_types: Vec<usize>,
    /// the host reference types' constructors that take no argument (by native type: the host function)
    pub native_default_ctor: HashMap<usize, usize>,
}

impl Module {
    /// Whether class `c` is `of` or derives from or implements it
    pub fn is_a(&self, c: usize, of: usize) -> bool {
        let mut cur = Some(c);
        while let Some(k) = cur {
            if k == of || self.classes[k].interfaces.contains(&of) {
                return true;
            }
            cur = self.classes[k].base;
        }
        false
    }
}

/// The registered API, called by index
pub trait Host {
    /// The script functions the last call wants run at once, in order, all taken now (so calls made inside them
    /// see only their own); one marked `true` is skipped when the one before it returned `true`
    fn pending(&mut self, _module: &Module) -> Vec<(usize, Option<Value>, Vec<Value>, bool)> {
        Vec::new()
    }
    /// An exception in such a function
    fn note(&mut self, _e: Exception) {}
    fn call(&mut self, func: usize, this: Option<&Value>, args: &mut [Value]) -> Result<Value, Exception>;
    fn get(&mut self, prop: usize, this: Option<&Value>) -> Result<Value, Exception>;
    fn set(&mut self, prop: usize, this: Option<&Value>, v: Value) -> Result<(), Exception>;
    /// Writes what the host's `opIndex` number `func` refers to
    fn set_index(&mut self, _func: usize, _this: &Value, _index: &[Value], _v: Value) -> Result<(), Exception> {
        Ok(())
    }
}

/// What a statement ends with
enum Flow {
    Next,
    Break,
    Continue,
    Return(Value),
}

/// A resolved place
enum Loc {
    Dummy(Value),
    Local(u32),
    Global(u32),
    Field(ObjRef, u32),
    Elem(ObjRef, usize),
    StrByte(Box<Loc>, usize),
    HostIndex(usize, Value, Vec<Value>),
    Native(Option<Value>, usize),
    Accessor(Option<Callee>, Callee, Option<Value>, Option<Value>),
}

/// The arguments passed by reference: their number, what they refer to and the conversion back
type Outs = Vec<(usize, Loc, Option<(Prim, Prim)>)>;

struct Frame {
    locals: Vec<Value>,
    this: Option<Value>,
}

pub struct Vm<'a> {
    pub module: &'a Module,
    pub globals: &'a mut Vec<Value>,
    pub host: &'a mut dyn Host,
    depth: u32,
}

fn exc<T>(msg: &str) -> Result<T, Exception> {
    Err(Exception(msg.to_string()))
}

// --- numbers ----------------------------------------------------------------------------------------------------

/// x86 `cvttss2si`/`cvttsd2si`: truncation, the integer indefinite value when out of range
fn f2i32(f: f64) -> i32 {
    if f.is_nan() || f >= 2147483648.0 || f < -2147483648.0 {
        i32::MIN
    } else {
        f as i32
    }
}

fn f2i64(f: f64) -> i64 {
    if f.is_nan() || f >= 9.223372036854776e18 || f < -9.223372036854776e18 {
        i64::MIN
    } else {
        f as i64
    }
}

/// A primitive conversion (`asBC_iTOf`, `fTOi`, `sbTOi`...)
pub fn convert(v: &Value, from: Prim, to: Prim) -> Value {
    if from == to {
        return v.clone();
    }
    match to {
        Prim::Bool => Value::Bool(v.as_bool()),
        Prim::F32 => Value::F32(match from {
            Prim::F64 => v.as_f64() as f32,
            Prim::I(IntTy::U64) => (v.as_i64() as u64) as f32,
            Prim::I(_) => v.as_i64() as f32,
            Prim::Bool => v.as_bool() as i32 as f32,
            Prim::F32 => v.as_f64() as f32,
        }),
        Prim::F64 => Value::F64(match from {
            Prim::I(IntTy::U64) => (v.as_i64() as u64) as f64,
            Prim::I(_) => v.as_i64() as f64,
            Prim::Bool => v.as_bool() as i32 as f64,
            _ => v.as_f64(),
        }),
        Prim::I(t) => {
            let raw = match from {
                Prim::F32 | Prim::F64 => {
                    let f = v.as_f64();
                    match t {
                        // float -> 64-bit: the 64-bit conversion; -> uint: through int64 (`fTOu` uses asQWORD
                        // casts that the x86 does as a 64-bit signed conversion)
                        IntTy::I64 | IntTy::U64 | IntTy::U32 => f2i64(f),
                        _ => f2i32(f) as i64,
                    }
                }
                Prim::Bool => v.as_bool() as i64,
                Prim::I(_) => v.as_i64(),
            };
            Value::Int(t.wrap(raw))
        }
    }
}

/// The arithmetic `Arith` in `p` (the operands already converted to it)
pub fn arith(op: Arith, p: Prim, a: &Value, b: &Value) -> Result<Value, Exception> {
    match p {
        Prim::F32 => {
            let (x, y) = (a.as_f64() as f32, b.as_f64() as f32);
            Ok(Value::F32(match op {
                Arith::Add => x + y,
                Arith::Sub => x - y,
                Arith::Mul => x * y,
                Arith::Div => {
                    if y == 0.0 {
                        return exc("Divide by zero");
                    }
                    x / y
                }
                Arith::Mod => {
                    if y == 0.0 {
                        return exc("Divide by zero");
                    }
                    x % y
                }
                Arith::Pow => {
                    let r = x.powf(y);
                    if r.is_infinite() {
                        return exc("Overflow in exponent operation");
                    }
                    r
                }
                _ => return exc("illegal float operation"),
            }))
        }
        Prim::F64 => {
            let (x, y) = (a.as_f64(), b.as_f64());
            Ok(Value::F64(match op {
                Arith::Add => x + y,
                Arith::Sub => x - y,
                Arith::Mul => x * y,
                Arith::Div => {
                    if y == 0.0 {
                        return exc("Divide by zero");
                    }
                    x / y
                }
                Arith::Mod => {
                    if y == 0.0 {
                        return exc("Divide by zero");
                    }
                    x % y
                }
                Arith::Pow => {
                    let r = x.powf(y);
                    if r.is_infinite() {
                        return exc("Overflow in exponent operation");
                    }
                    r
                }
                _ => return exc("illegal double operation"),
            }))
        }
        Prim::Bool => {
            let (x, y) = (a.as_bool(), b.as_bool());
            Ok(Value::Bool(match op {
                Arith::Xor => x != y,
                _ => return exc("illegal bool operation"),
            }))
        }
        Prim::I(t) => {
            let wide = t.bytes() == 8;
            let signed = t.signed();
            let (x, y) = (a.as_i64(), b.as_i64());
            let r: i64 = if wide {
                match op {
                    Arith::Add => x.wrapping_add(y),
                    Arith::Sub => x.wrapping_sub(y),
                    Arith::Mul => x.wrapping_mul(y),
                    Arith::Div | Arith::Mod => {
                        if y == 0 {
                            return exc("Divide by zero");
                        }
                        if signed {
                            if x == i64::MIN && y == -1 {
                                return exc("Overflow in integer division");
                            }
                            if op == Arith::Div {
                                x / y
                            } else {
                                x % y
                            }
                        } else if op == Arith::Div {
                            ((x as u64) / (y as u64)) as i64
                        } else {
                            ((x as u64) % (y as u64)) as i64
                        }
                    }
                    Arith::Pow => {
                        if signed {
                            powi64(x, y)?
                        } else {
                            powu64(x as u64, y as u64)? as i64
                        }
                    }
                    Arith::And => x & y,
                    Arith::Or => x | y,
                    Arith::Xor => x ^ y,
                    Arith::Shl => x.wrapping_shl((y & 63) as u32),
                    Arith::Shr => ((x as u64) >> (y & 63)) as i64,
                    Arith::Sar => x >> (y & 63),
                }
            } else {
                let (xi, yi) = (x as i32, y as i32);
                let (xu, yu) = (x as u32, y as u32);
                let r32: u32 = match op {
                    Arith::Add => xu.wrapping_add(yu),
                    Arith::Sub => xu.wrapping_sub(yu),
                    Arith::Mul => xu.wrapping_mul(yu),
                    Arith::Div | Arith::Mod => {
                        if yu == 0 {
                            return exc("Divide by zero");
                        }
                        if signed {
                            if xi == i32::MIN && yi == -1 {
                                return exc("Overflow in integer division");
                            }
                            (if op == Arith::Div { xi / yi } else { xi % yi }) as u32
                        } else if op == Arith::Div {
                            xu / yu
                        } else {
                            xu % yu
                        }
                    }
                    Arith::Pow => {
                        if signed {
                            powi64(xi as i64, yi as i64).and_then(|v| i32::try_from(v).map_err(|_| Exception("Overflow in exponent operation".into())))? as u32
                        } else {
                            u32::try_from(powu64(xu as u64, yu as u64)?).map_err(|_| Exception("Overflow in exponent operation".into()))?
                        }
                    }
                    Arith::And => xu & yu,
                    Arith::Or => xu | yu,
                    Arith::Xor => xu ^ yu,
                    Arith::Shl => xu.wrapping_shl(yu & 31),
                    Arith::Shr => xu >> (yu & 31),
                    Arith::Sar => (xi >> (yu & 31)) as u32,
                };
                r32 as i64
            };
            Ok(Value::Int(t.wrap(r)))
        }
    }
}

fn powi64(base: i64, exp: i64) -> Result<i64, Exception> {
    if exp < 0 {
        return Ok(if base == 1 {
            1
        } else if base == -1 {
            if exp % 2 == 0 {
                1
            } else {
                -1
            }
        } else {
            0
        });
    }
    let mut r: i64 = 1;
    for _ in 0..exp {
        r = r.checked_mul(base).ok_or_else(|| Exception("Overflow in exponent operation".into()))?;
    }
    Ok(r)
}

fn powu64(base: u64, exp: u64) -> Result<u64, Exception> {
    let mut r: u64 = 1;
    for _ in 0..exp {
        r = r.checked_mul(base).ok_or_else(|| Exception("Overflow in exponent operation".into()))?;
    }
    Ok(r)
}

pub fn compare(op: Cmp, p: Prim, a: &Value, b: &Value) -> bool {
    use std::cmp::Ordering;
    let ord = match p {
        Prim::F32 => (a.as_f64() as f32).partial_cmp(&(b.as_f64() as f32)),
        Prim::F64 => a.as_f64().partial_cmp(&b.as_f64()),
        Prim::Bool => Some(a.as_bool().cmp(&b.as_bool())),
        Prim::I(t) => Some(if t.signed() {
            a.as_i64().cmp(&b.as_i64())
        } else {
            (a.as_i64() as u64).cmp(&(b.as_i64() as u64))
        }),
    };
    match ord {
        // a NaN compares unequal and unordered
        None => op == Cmp::Ne,
        Some(o) => match op {
            Cmp::Eq => o == Ordering::Equal,
            Cmp::Ne => o != Ordering::Equal,
            Cmp::Lt => o == Ordering::Less,
            Cmp::Le => o != Ordering::Greater,
            Cmp::Gt => o == Ordering::Greater,
            Cmp::Ge => o != Ordering::Less,
        },
    }
}

/// How `string + x` formats a primitive (`scriptstdstring`: `%d`, `%u`, and floats through `%g`)
pub fn format_prim(v: &Value, p: Prim) -> String {
    match p {
        Prim::Bool => if v.as_bool() { "true" } else { "false" }.to_string(),
        Prim::I(t) if !t.signed() => (v.as_i64() as u64 & if t.bytes() == 8 { u64::MAX } else { 0xFFFF_FFFF }).to_string(),
        Prim::I(_) => v.as_i64().to_string(),
        // as JJ2+ prints them (0, 1.5, 0.102997)
        Prim::F32 | Prim::F64 => format_g(v.as_f64(), 6),
    }
}

/// C's `%.*g`
pub fn format_g(f: f64, prec: usize) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.into();
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0" } else { "0" }.into();
    }
    let p = prec.max(1);
    // as JJ2+'s old MSVC rounds: a value exactly halfway goes away from zero (239.8125 is "239.813"); Rust rounds it
    // to even, so such a value goes a hair further out first
    let exact = format!("{:.60e}", f.abs());
    let digits: Vec<u8> = exact.split('e').next().unwrap_or("").bytes().filter(|b| b.is_ascii_digit()).collect();
    let f = if digits.len() > p && digits[p] == b'5' && digits[p + 1..].iter().all(|&d| d == b'0') {
        f64::from_bits(f.to_bits() + 1) // (one step away from zero, either sign)
    } else {
        f
    };
    let e = format!("{:.*e}", p - 1, f);
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if exp < -4 || exp >= p as i32 {
        let mant = trim_zeros(mant);
        format!("{}e{}{:02}", mant, if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        let decimals = (p as i32 - 1 - exp).max(0) as usize;
        trim_zeros(&format!("{:.*}", decimals, f)).to_string()
    }
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

// --- objects ----------------------------------------------------------------------------------------------------

pub fn new_obj(o: Object) -> Value {
    Value::Ref(Some(Rc::new(RefCell::new(o))))
}

/// A deep copy of an object value (`opAssign` by default copies the fields; arrays copy their items, objects
/// held by value copied in turn, handles kept)
pub fn deep_copy(v: &Value, module: &Module) -> Value {
    match v {
        Value::Ref(Some(o)) => {
            let copy = match &*o.borrow() {
                Object::Script { class, fields } => {
                    let defs = &module.classes[*class].fields;
                    Object::Script { class: *class, fields: fields.iter().zip(defs).map(|(f, (_, dt))| copy_member(f, dt, module)).collect() }
                }
                Object::Array { elem, items } => Object::Array { elem: elem.clone(), items: items.iter().map(|f| copy_member(f, elem, module)).collect() },
                Object::NativeValue { ty, fields } => Object::NativeValue { ty: *ty, fields: fields.clone() },
                Object::Host(h) => Object::Host(Box::new(h.copy())),
            };
            new_obj(copy)
        }
        other => other.clone(),
    }
}

/// A copy of a host value type's value: never a script object's copy (a `jjBEHAVIOR` holding an object refers to it,
/// as in AngelScript)
pub fn copy_native(v: &Value, module: &Module) -> Value {
    if let Value::Ref(Some(o)) = v {
        if matches!(&*o.borrow(), Object::Script { .. }) {
            return v.clone();
        }
    }
    deep_copy(v, module)
}

fn copy_member(v: &Value, dt: &DT, module: &Module) -> Value {
    if !dt.handle && matches!(dt.ty, Ty::Native(_)) {
        copy_native(v, module)
    } else if !dt.handle && matches!(dt.ty, Ty::Class(_) | Ty::Array(_)) {
        deep_copy(v, module)
    } else {
        v.clone()
    }
}

/// Copies `src`'s contents into the object `dst` (value assignment)
fn copy_into(dst: &ObjRef, src: &Value, module: &Module) -> Result<(), Exception> {
    let Value::Ref(Some(s)) = src else { return exc("Null pointer access") };
    if Rc::ptr_eq(dst, s) {
        return Ok(());
    }
    let copied = deep_copy(src, module);
    let Value::Ref(Some(c)) = copied else { return exc("Null pointer access") };
    let c = Rc::try_unwrap(c).map(|c| c.into_inner()).unwrap_or_else(|rc| rc.replace(Object::Array { elem: DT::void(), items: Vec::new() }));
    *dst.borrow_mut() = c;
    Ok(())
}

fn obj_of(v: &Value) -> Result<&ObjRef, Exception> {
    match v {
        Value::Ref(Some(o)) => Ok(o),
        _ => exc("Null pointer access"),
    }
}

// --- the machine ------------------------------------------------------------------------------------------------

impl<'a> Vm<'a> {
    pub fn new(module: &'a Module, globals: &'a mut Vec<Value>, host: &'a mut dyn Host) -> Self {
        Vm { module, globals, host, depth: 0 }
    }

    /// Calls a script function with its arguments (by value; references are the caller's business)
    /// Runs what the host has waiting (behaviors, hit hooks); an entry marked "unless true" is left out when the
    /// call before it said true
    pub fn run_pending(&mut self) {
        let mut prev = None;
        for (f, this, args, unless_true) in self.host.pending(self.module) {
            if unless_true && matches!(prev, Some(Value::Bool(true))) {
                prev = None;
                continue;
            }
            prev = match self.call(f, this, args) {
                Ok(v) => Some(v),
                Err(e) => {
                    self.host.note(e);
                    None
                }
            };
        }
    }

    pub fn call(&mut self, f: usize, this: Option<Value>, args: Vec<Value>) -> Result<Value, Exception> {
        self.call_ret_locals(f, this, args).map(|(v, _)| v)
    }

    fn call_ret_locals(&mut self, f: usize, this: Option<Value>, mut args: Vec<Value>) -> Result<(Value, Vec<Value>), Exception> {
        let func = &self.module.funcs[f];
        if self.depth > 1000 {
            return exc("Stack overflow");
        }
        args.resize(func.nlocals.max(func.params.len() as u32) as usize, Value::Void);
        let mut frame = Frame { locals: args, this };
        self.depth += 1;
        let r = self.block(&mut frame, &func.body);
        self.depth -= 1;
        let ret = match r? {
            Flow::Return(v) => v,
            _ => Value::default_for(&func.ret),
        };
        Ok((ret, frame.locals))
    }

    /// Makes a new script object: fields at their defaults, then the constructor chain
    pub fn construct(&mut self, class: usize, ctor: Option<usize>, args: Vec<Value>) -> Result<Value, Exception> {
        let c = &self.module.classes[class];
        let fields = c.fields.iter().map(|(_, dt)| Value::default_for(dt)).collect();
        let obj = new_obj(Object::Script { class, fields });
        self.run_ctor(class, ctor, args, &obj)?;
        Ok(obj)
    }

    fn run_ctor(&mut self, class: usize, ctor: Option<usize>, args: Vec<Value>, obj: &Value) -> Result<(), Exception> {
        let c = &self.module.classes[class];
        let ctor = ctor.or(c.default_ctor);
        let explicit = ctor.is_some_and(|f| self.module.funcs[f].explicit_super);
        if let (Some(base), false) = (c.base, explicit) {
            self.run_ctor(base, None, Vec::new(), obj)?;
        }
        if let Some(init) = self.module.classes[class].field_init {
            self.call(init, Some(obj.clone()), Vec::new())?;
        }
        if let Some(f) = ctor {
            self.call(f, Some(obj.clone()), args)?;
        }
        Ok(())
    }

    fn block(&mut self, fr: &mut Frame, sts: &[St]) -> Result<Flow, Exception> {
        for s in sts {
            match self.stmt(fr, s)? {
                Flow::Next => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Next)
    }

    fn stmt(&mut self, fr: &mut Frame, s: &St) -> Result<Flow, Exception> {
        match s {
            St::Expr(e) => {
                self.eval(fr, e)?;
                Ok(Flow::Next)
            }
            St::Block(b) => self.block(fr, b),
            St::If(c, t, e) => {
                if self.eval(fr, c)?.as_bool() {
                    self.block(fr, t)
                } else {
                    self.block(fr, e)
                }
            }
            St::Loop { cond, body, step, post } => {
                loop {
                    if !*post {
                        if let Some(c) = cond {
                            if !self.eval(fr, c)?.as_bool() {
                                break;
                            }
                        }
                    }
                    match self.block(fr, body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        Flow::Next | Flow::Continue => {}
                    }
                    for e in step {
                        self.eval(fr, e)?;
                    }
                    if *post {
                        if let Some(c) = cond {
                            if !self.eval(fr, c)?.as_bool() {
                                break;
                            }
                        }
                    }
                }
                Ok(Flow::Next)
            }
            St::Switch(v, cases, body) => {
                let v = self.eval(fr, v)?.as_i64();
                let start = cases.iter().find(|(c, _)| *c == Some(v)).or_else(|| cases.iter().find(|(c, _)| c.is_none())).map(|(_, i)| *i);
                if let Some(start) = start {
                    match self.block(fr, &body[start..])? {
                        Flow::Break | Flow::Next => {}
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Next)
            }
            St::Break => Ok(Flow::Break),
            St::Continue => Ok(Flow::Continue),
            St::Return(e) => Ok(Flow::Return(match e {
                Some(e) => self.eval(fr, e)?,
                None => Value::Void,
            })),
            St::Try(t, c) => match self.block(fr, t) {
                Ok(f) => Ok(f),
                Err(_) => self.block(fr, c),
            },
        }
    }

    fn this(&self, fr: &Frame) -> Result<Value, Exception> {
        fr.this.clone().ok_or_else(|| Exception("no this".into()))
    }

    fn resolve(&mut self, fr: &mut Frame, p: &Place) -> Result<Loc, Exception> {
        Ok(match p {
            Place::Local(i) => Loc::Local(*i),
            Place::Global(i) => Loc::Global(*i),
            Place::Field(o, i) => {
                let o = self.eval(fr, o)?;
                Loc::Field(obj_of(&o)?.clone(), *i)
            }
            Place::Elem(a, i) => {
                let i = self.eval(fr, i)?.as_i64() as u32 as usize;
                let a = self.eval(fr, a)?;
                let o = obj_of(&a)?.clone();
                let len = match &*o.borrow() {
                    Object::Array { items, .. } => items.len(),
                    _ => 0,
                };
                if i >= len {
                    return exc("Index out of bounds");
                }
                Loc::Elem(o, i)
            }
            Place::HostIndex(f, o, args) => {
                let (index, _) = self.args(fr, args)?;
                let o = self.eval(fr, o)?;
                Loc::HostIndex(*f, o, index)
            }
            Place::StrByte(s, i) => {
                let inner = self.resolve(fr, s)?;
                let i = self.eval(fr, i)?.as_i64() as u32 as usize;
                Loc::StrByte(Box::new(inner), i)
            }
            Place::NativeProp(o, id) => {
                let o = match o {
                    Some(o) => Some(self.eval(fr, o)?),
                    None => None,
                };
                Loc::Native(o, *id)
            }
            Place::Dummy(r) => Loc::Dummy(self.eval(fr, r)?),
            Place::Accessor(g, s, o, i) => {
                let i = match i {
                    Some(i) => Some(self.eval(fr, i)?),
                    None => None,
                };
                let o = match o {
                    Some(o) => Some(self.eval(fr, o)?),
                    None => None,
                };
                Loc::Accessor(g.clone(), s.clone(), o, i)
            }
        })
    }

    fn read(&mut self, fr: &mut Frame, l: &Loc) -> Result<Value, Exception> {
        Ok(match l {
            Loc::Local(i) => fr.locals[*i as usize].clone(),
            Loc::Global(i) => self.globals[*i as usize].clone(),
            Loc::Field(o, i) => match &*o.borrow() {
                Object::Script { fields, .. } | Object::NativeValue { fields, .. } => fields[*i as usize].clone(),
                _ => return exc("not an object"),
            },
            Loc::Elem(o, i) => match &*o.borrow() {
                Object::Array { items, .. } => items.get(*i).cloned().ok_or_else(|| Exception("Index out of bounds".into()))?,
                _ => return exc("not an array"),
            },
            Loc::StrByte(s, i) => {
                let Value::Str(s) = self.read(fr, s)? else { return exc("not a string") };
                Value::Int(*super::types::raw(&s).get(*i).ok_or_else(|| Exception("Out of range".into()))? as i64)
            }
            Loc::Dummy(v) => v.clone(),
            Loc::HostIndex(f, o, i) => self.host.call(*f, Some(o), &mut i.clone())?,
            Loc::Native(o, id) => self.host.get(*id, o.as_ref())?,
            Loc::Accessor(g, _, o, i) => {
                let Some(g) = g else { return exc("a property without a getter") };
                let args = i.iter().cloned().collect();
                self.invoke(g, o.clone(), args)?
            }
        })
    }

    fn write(&mut self, fr: &mut Frame, l: &Loc, v: Value) -> Result<(), Exception> {
        match l {
            Loc::Local(i) => fr.locals[*i as usize] = v,
            Loc::Global(i) => self.globals[*i as usize] = v,
            Loc::Field(o, i) => match &mut *o.borrow_mut() {
                Object::Script { fields, .. } | Object::NativeValue { fields, .. } => fields[*i as usize] = v,
                _ => return exc("not an object"),
            },
            Loc::Elem(o, i) => match &mut *o.borrow_mut() {
                Object::Array { items, .. } => *items.get_mut(*i).ok_or_else(|| Exception("Index out of bounds".into()))? = v,
                _ => return exc("not an array"),
            },
            Loc::StrByte(s, i) => {
                let Value::Str(cur) = self.read(fr, s)? else { return exc("not a string") };
                let mut b = super::types::raw(&cur).into_owned();
                *b.get_mut(*i).ok_or_else(|| Exception("Out of range".into()))? = v.as_i64() as u8;
                self.write(fr, s, Value::Str(Rc::from(super::types::text(&b))))?;
            }
            Loc::Dummy(_) => {}
            Loc::HostIndex(f, o, i) => self.host.set_index(*f, o, i, v)?,
            Loc::Native(o, id) => self.host.set(*id, o.as_ref(), v)?,
            Loc::Accessor(_, s, o, i) => {
                let mut args: Vec<Value> = i.iter().cloned().collect();
                args.push(v);
                self.invoke(s, o.clone(), args)?;
            }
        }
        Ok(())
    }

    /// Calls a script, virtual or host function
    fn invoke(&mut self, c: &Callee, this: Option<Value>, mut args: Vec<Value>) -> Result<Value, Exception> {
        match c {
            Callee::Direct(f) => self.call(*f, this, args),
            Callee::Virtual(sig) => {
                let t = this.clone().ok_or_else(|| Exception("Null pointer access".into()))?;
                let class = match &t {
                    Value::Ref(Some(o)) => match &*o.borrow() {
                        Object::Script { class, .. } => *class,
                        _ => return exc("not a script object"),
                    },
                    _ => return exc("Null pointer access"),
                };
                let f = *self.module.classes[class].vtable.get(sig).ok_or_else(|| Exception("no such method".into()))?;
                self.call(f, this, args)
            }
            Callee::Native(id) => {
                if let Some(t) = &this {
                    if t.is_null() {
                        return exc("Null pointer access");
                    }
                }
                let r = self.host.call(*id, this.as_ref(), &mut args)?;
                self.run_pending();
                Ok(r)
            }
        }
    }

    fn eval_opt(&mut self, fr: &mut Frame, e: &Option<Box<Ir>>) -> Result<Option<Value>, Exception> {
        match e {
            Some(e) => Ok(Some(self.eval(fr, e)?)),
            None => Ok(None),
        }
    }

    /// Evaluates the arguments; references resolve to places, passed by their current value
    fn args(&mut self, fr: &mut Frame, args: &[Arg]) -> Result<(Vec<Value>, Outs), Exception> {
        // (AngelScript works out the arguments from the last to the first)
        let mut vals = vec![Value::Void; args.len()];
        let mut outs = Vec::new();
        for (n, a) in args.iter().enumerate().rev() {
            match a {
                Arg::Val(e) => vals[n] = self.eval(fr, e)?,
                Arg::Out(p, conv) => {
                    let l = self.resolve(fr, p)?;
                    let v = self.read(fr, &l)?;
                    vals[n] = match conv {
                        Some((pp, lp)) => convert(&v, *lp, *pp),
                        None => v,
                    };
                    outs.push((n, l, *conv));
                }
            }
        }
        outs.reverse();
        Ok((vals, outs))
    }

    /// Plain arguments, from the last to the first as well
    fn values(&mut self, fr: &mut Frame, args: &[Ir]) -> Result<Vec<Value>, Exception> {
        let mut vals = vec![Value::Void; args.len()];
        for (n, x) in args.iter().enumerate().rev() {
            vals[n] = self.eval(fr, x)?;
        }
        Ok(vals)
    }

    fn call_with_outs(&mut self, fr: &mut Frame, c: &Callee, this: Option<Value>, vals: Vec<Value>, outs: Outs) -> Result<Value, Exception> {
        if outs.is_empty() {
            return self.invoke(c, this, vals);
        }
        let (ret, locals) = match c {
            Callee::Direct(f) => self.call_ret_locals(*f, this, vals)?,
            Callee::Virtual(_) | Callee::Native(_) => {
                // a host function writes its out parameters into the argument slots
                let mut vals = vals;
                let r = match c {
                    Callee::Native(id) => self.host.call(*id, this.as_ref(), &mut vals)?,
                    _ => {
                        let t = this.clone().ok_or_else(|| Exception("Null pointer access".into()))?;
                        let class = match &t {
                            Value::Ref(Some(o)) => match &*o.borrow() {
                                Object::Script { class, .. } => *class,
                                _ => return exc("not a script object"),
                            },
                            _ => return exc("Null pointer access"),
                        };
                        let Callee::Virtual(sig) = c else { unreachable!() };
                        let f = *self.module.classes[class].vtable.get(sig).ok_or_else(|| Exception("no such method".into()))?;
                        let (r, l) = self.call_ret_locals(f, this, vals)?;
                        vals = l;
                        r
                    }
                };
                (r, vals)
            }
        };
        for (n, l, conv) in outs {
            let v = locals[n].clone();
            let v = match conv {
                Some((pp, lp)) => convert(&v, pp, lp),
                None => v,
            };
            self.write(fr, &l, v)?;
        }
        Ok(ret)
    }

    fn eval(&mut self, fr: &mut Frame, e: &Ir) -> Result<Value, Exception> {
        Ok(match e {
            Ir::K(v) => v.clone(),
            Ir::Local(i) => fr.locals[*i as usize].clone(),
            Ir::Global(i) => self.globals[*i as usize].clone(),
            Ir::This => self.this(fr)?,
            Ir::Field(o, i) => {
                let o = self.eval(fr, o)?;
                let o = obj_of(&o)?;
                let b = o.borrow();
                match &*b {
                    Object::Script { fields, .. } | Object::NativeValue { fields, .. } => fields[*i as usize].clone(),
                    _ => return exc("not an object"),
                }
            }
            Ir::Elem(a, i) => {
                let i = self.eval(fr, i)?.as_i64() as u32 as usize;
                let a = self.eval(fr, a)?;
                let o = obj_of(&a)?;
                let b = o.borrow();
                match &*b {
                    Object::Array { items, .. } => items.get(i).cloned().ok_or_else(|| Exception("Index out of bounds".into()))?,
                    _ => return exc("not an array"),
                }
            }
            Ir::StrByte(s, i) => {
                let i = self.eval(fr, i)?.as_i64() as u32 as usize;
                let Value::Str(s) = self.eval(fr, s)? else { return exc("not a string") };
                Value::Int(*super::types::raw(&s).get(i).ok_or_else(|| Exception("Out of range".into()))? as i64)
            }
            Ir::NativeProp(o, id) => {
                let o = self.eval_opt(fr, o)?;
                if o.as_ref().is_some_and(|o| o.is_null()) {
                    return exc("Null pointer access");
                }
                self.host.get(*id, o.as_ref())?
            }
            Ir::Get(c, o, i) => {
                let args = self.eval_opt(fr, i)?.into_iter().collect();
                let o = self.eval_opt(fr, o)?;
                self.invoke(c, o, args)?
            }
            Ir::Conv(x, from, to) => {
                let v = self.eval(fr, x)?;
                convert(&v, *from, *to)
            }
            Ir::Bin(op, p, a, b) => {
                let a = self.eval(fr, a)?;
                let b = self.eval(fr, b)?;
                arith(*op, *p, &a, &b)?
            }
            Ir::Cmp(op, p, a, b) => {
                let a = self.eval(fr, a)?;
                let b = self.eval(fr, b)?;
                Value::Bool(compare(*op, *p, &a, &b))
            }
            Ir::StrCmp(op, a, b) => {
                let (Value::Str(a), Value::Str(b)) = (self.eval(fr, a)?, self.eval(fr, b)?) else { return exc("not a string") };
                let o = a.as_bytes().cmp(b.as_bytes());
                use std::cmp::Ordering::*;
                Value::Bool(match op {
                    Cmp::Eq => o == Equal,
                    Cmp::Ne => o != Equal,
                    Cmp::Lt => o == Less,
                    Cmp::Le => o != Greater,
                    Cmp::Gt => o == Greater,
                    Cmp::Ge => o != Less,
                })
            }
            Ir::StrAdd(a, b) => {
                let (Value::Str(a), Value::Str(b)) = (self.eval(fr, a)?, self.eval(fr, b)?) else { return exc("not a string") };
                let mut s = String::with_capacity(a.len() + b.len());
                s.push_str(&a);
                s.push_str(&b);
                Value::Str(Rc::from(s))
            }
            Ir::FromAny(x, p) => {
                let v = self.eval(fr, x)?;
                let from = match v {
                    Value::Bool(_) => Prim::Bool,
                    Value::Int(_) => Prim::I(IntTy::I64),
                    Value::F32(_) => Prim::F32,
                    Value::F64(_) => Prim::F64,
                    _ => return Ok(convert(&Value::Int(0), Prim::I(IntTy::I64), *p)),
                };
                convert(&v, from, *p)
            }
            Ir::ToStr(x, p) => {
                let v = self.eval(fr, x)?;
                Value::Str(Rc::from(format_prim(&v, *p)))
            }
            Ir::Is(a, b, neg) => {
                let a = self.eval(fr, a)?;
                let b = self.eval(fr, b)?;
                Value::Bool(a.same_object(&b) != *neg)
            }
            Ir::Neg(p, x) => {
                let v = self.eval(fr, x)?;
                match p {
                    Prim::F32 => Value::F32(-(v.as_f64() as f32)),
                    Prim::F64 => Value::F64(-v.as_f64()),
                    Prim::I(t) => Value::Int(t.wrap(v.as_i64().wrapping_neg())),
                    Prim::Bool => return exc("illegal negation"),
                }
            }
            Ir::BitNot(p, x) => {
                let v = self.eval(fr, x)?;
                match p {
                    Prim::I(t) => Value::Int(t.wrap(!v.as_i64())),
                    _ => return exc("illegal ~"),
                }
            }
            Ir::Not(x) => Value::Bool(!self.eval(fr, x)?.as_bool()),
            Ir::And(a, b) => Value::Bool(self.eval(fr, a)?.as_bool() && self.eval(fr, b)?.as_bool()),
            Ir::Or(a, b) => Value::Bool(self.eval(fr, a)?.as_bool() || self.eval(fr, b)?.as_bool()),
            Ir::Ternary(c, a, b) => {
                if self.eval(fr, c)?.as_bool() {
                    self.eval(fr, a)?
                } else {
                    self.eval(fr, b)?
                }
            }
            Ir::Assign(p, v) => {
                let v = self.eval(fr, v)?;
                let l = self.resolve(fr, p)?;
                self.write(fr, &l, v.clone())?;
                v
            }
            Ir::Compound(p, op, place_prim, op_prim, rhs) => {
                let r = self.eval(fr, rhs)?;
                let l = self.resolve(fr, p)?;
                let cur = self.read(fr, &l)?;
                let cur = convert(&cur, *place_prim, *op_prim);
                let res = arith(*op, *op_prim, &cur, &r)?;
                let res = convert(&res, *op_prim, *place_prim);
                self.write(fr, &l, res.clone())?;
                res
            }
            Ir::IncDec(p, prim, inc, post) => {
                let l = self.resolve(fr, p)?;
                let cur = self.read(fr, &l)?;
                let new = match prim {
                    Prim::I(t) => Value::Int(t.wrap(cur.as_i64().wrapping_add(if *inc { 1 } else { -1 }))),
                    Prim::F32 => Value::F32(cur.as_f64() as f32 + if *inc { 1.0 } else { -1.0 }),
                    Prim::F64 => Value::F64(cur.as_f64() + if *inc { 1.0 } else { -1.0 }),
                    Prim::Bool => return exc("illegal ++"),
                };
                self.write(fr, &l, new.clone())?;
                if *post {
                    cur
                } else {
                    new
                }
            }
            Ir::CopyInto(p, v) => {
                let v = self.eval(fr, v)?;
                let l = self.resolve(fr, p)?;
                let dst = self.read(fr, &l)?;
                match &dst {
                    Value::Ref(Some(o)) => copy_into(o, &v, self.module)?,
                    Value::Ref(None) => return exc("Null pointer access"),
                    _ => self.write(fr, &l, v.clone())?,
                }
                dst
            }
            Ir::Call(c, this, args) => {
                // (the object comes after the arguments, as in AngelScript)
                let (vals, outs) = self.args(fr, args)?;
                let t = self.eval_opt(fr, this)?;
                if let (Some(t), Callee::Direct(_) | Callee::Virtual(_)) = (&t, c) {
                    if t.is_null() {
                        return exc("Null pointer access");
                    }
                }
                self.call_with_outs(fr, c, t, vals, outs)?
            }
            Ir::CallPtr(f, args) => {
                let fv = self.eval(fr, f)?;
                let Value::Func(Some(fp)) = fv else { return exc("Null pointer access") };
                let (vals, _) = self.args(fr, args)?;
                self.call(fp.func, fp.this.clone(), vals)?
            }
            Ir::New(class, ctor, args) => {
                let (vals, _) = self.args(fr, args)?;
                self.construct(*class, *ctor, vals)?
            }
            Ir::SuperCtor(class, ctor, args) => {
                let (vals, _) = self.args(fr, args)?;
                let this = self.this(fr)?;
                self.run_ctor(*class, *ctor, vals, &this)?;
                Value::Void
            }
            Ir::NewArray(elem, len, fill) => {
                let fill = match fill {
                    Some(f) => Some(self.eval(fr, f)?),
                    None => None,
                };
                let n = match len {
                    Some(l) => self.eval(fr, l)?.as_i64() as u32 as usize,
                    None => 0,
                };
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(match &fill {
                        Some(f) => copy_member(f, elem, self.module),
                        None => self.default_value(elem)?,
                    });
                }
                new_obj(Object::Array { elem: elem.clone(), items })
            }
            Ir::ArrayList(elem, items) => {
                let mut out = Vec::with_capacity(items.len());
                for i in items {
                    out.push(self.eval(fr, i)?);
                }
                new_obj(Object::Array { elem: elem.clone(), items: out })
            }
            Ir::NewNativeValue(ty, fields) => {
                let mut out = Vec::with_capacity(fields.len());
                for f in fields {
                    out.push(self.eval(fr, f)?);
                }
                new_obj(Object::NativeValue { ty: *ty, fields: out })
            }
            Ir::Arr(op, a, args) => {
                let vals = self.values(fr, args)?;
                let a = self.eval(fr, a)?;
                self.array_op(*op, &a, vals)?
            }
            Ir::Str(op, s, args) => {
                let vals = self.values(fr, args)?;
                let s = self.eval(fr, s)?;
                super::builtins::string_op(*op, &s, &vals)?
            }
            Ir::Builtin(b, args) => {
                let vals = self.values(fr, args)?;
                super::builtins::builtin(*b, &vals)?
            }
            Ir::Copy(x) => {
                let v = self.eval(fr, x)?;
                deep_copy(&v, self.module)
            }
            Ir::CopyNative(x) => {
                let v = self.eval(fr, x)?;
                copy_native(&v, self.module)
            }
            Ir::FuncPtr(f, this) => {
                let t = self.eval_opt(fr, this)?;
                Value::Func(Some(Rc::new(FuncRef { func: *f, this: t })))
            }
            Ir::CastHandle(x, class) => {
                let v = self.eval(fr, x)?;
                let ok = match &v {
                    Value::Ref(Some(o)) => match &*o.borrow() {
                        Object::Script { class: c, .. } => self.module.is_a(*c, *class),
                        _ => false,
                    },
                    _ => false,
                };
                if ok {
                    v
                } else {
                    Value::Ref(None)
                }
            }
            Ir::Default(dt) => self.default_value(dt)?,
            Ir::Seq(first, last) => {
                for x in first {
                    self.eval(fr, x)?;
                }
                self.eval(fr, last)?
            }
        })
    }

    /// The value a variable of `dt` starts with: objects held by value are made (default-constructed)
    pub fn default_value(&mut self, dt: &DT) -> Result<Value, Exception> {
        if dt.handle {
            return Ok(Value::default_for(dt));
        }
        Ok(match &dt.ty {
            Ty::Class(c) => self.construct(*c, None, Vec::new())?,
            Ty::Array(e) => new_obj(Object::Array { elem: (**e).clone(), items: Vec::new() }),
            Ty::Native(n) if self.module.native_default_ctor.contains_key(n) => self.host.call(self.module.native_default_ctor[n], None, &mut [])?,
            Ty::Native(n) if self.module.native_value_fields.contains_key(n) => {
                let fields = self.module.native_value_fields[n].iter().map(Value::default_for).collect();
                new_obj(Object::NativeValue { ty: *n, fields })
            }
            _ => Value::default_for(dt),
        })
    }

    fn array_op(&mut self, op: ArrOp, a: &Value, mut args: Vec<Value>) -> Result<Value, Exception> {
        let o = obj_of(a)?.clone();
        let elem = match &*o.borrow() {
            Object::Array { elem, .. } => elem.clone(),
            _ => return exc("not an array"),
        };
        if op == ArrOp::Resize {
            let n = args[0].as_i64() as u32 as usize;
            let cur = match &*o.borrow() {
                Object::Array { items, .. } => items.len(),
                _ => 0,
            };
            let mut extra = Vec::new();
            for _ in cur..n {
                extra.push(self.default_value(&elem)?);
            }
            if let Object::Array { items, .. } = &mut *o.borrow_mut() {
                items.truncate(n);
                items.extend(extra);
            }
            return Ok(Value::Void);
        }
        if op == ArrOp::Sort {
            // `CScriptArray::Sort(func, startAt, count)`: a selection sort, the callback given (candidate, best)
            let item = |i: usize| match &*o.borrow() {
                Object::Array { items, .. } => items.get(i).cloned(),
                _ => None,
            };
            let len = match &*o.borrow() {
                Object::Array { items, .. } => items.len() as u64,
                _ => 0,
            };
            let start = args.get(1).map_or(0, |v| v.as_i64() as u32 as u64);
            let count = args.get(2).map_or(u32::MAX as u64, |v| v.as_i64() as u32 as u64);
            if count < 2 {
                return Ok(Value::Void);
            }
            if start >= len {
                return exc("Index out of bounds");
            }
            let end = (start + count).min(len) as usize;
            let Value::Func(Some(f)) = &args[0] else { return exc("Null pointer access") };
            for i in start as usize..end.saturating_sub(1) {
                let mut best = i;
                for j in i + 1..end {
                    let (Some(a), Some(b)) = (item(j), item(best)) else { return exc("Index out of bounds") };
                    if self.call(f.func, f.this.clone(), vec![a, b])?.as_bool() {
                        best = j;
                    }
                }
                if let Object::Array { items, .. } = &mut *o.borrow_mut() {
                    if best != i && best < items.len() {
                        items.swap(i, best);
                    }
                }
            }
            return Ok(Value::Void);
        }
        let module = self.module;
        let mut b = o.borrow_mut();
        let Object::Array { items, .. } = &mut *b else { return exc("not an array") };
        let elem_prim = super::compile::prim_of(&elem);
        Ok(match op {
            ArrOp::Sort => unreachable!(),
            ArrOp::Len => Value::Int(items.len() as u32 as i64),
            ArrOp::IsEmpty => Value::Bool(items.is_empty()),
            ArrOp::InsertLast => {
                let v = copy_member(&args.remove(0), &elem, module);
                items.push(v);
                Value::Void
            }
            ArrOp::InsertAt => {
                let i = args[0].as_i64() as u32 as usize;
                if i > items.len() {
                    return exc("Index out of bounds");
                }
                let v = copy_member(&args.remove(1), &elem, module);
                items.insert(i, v);
                Value::Void
            }
            ArrOp::RemoveAt => {
                let i = args[0].as_i64() as u32 as usize;
                if i >= items.len() {
                    return exc("Index out of bounds");
                }
                items.remove(i);
                Value::Void
            }
            ArrOp::RemoveLast => {
                if items.pop().is_none() {
                    return exc("Index out of bounds");
                }
                Value::Void
            }
            ArrOp::RemoveRange => {
                let s = (args[0].as_i64() as u32 as usize).min(items.len());
                let n = (args[1].as_i64() as u32 as usize).min(items.len() - s);
                items.drain(s..s + n);
                Value::Void
            }
            ArrOp::Reserve | ArrOp::Resize => Value::Void,
            ArrOp::Reverse => {
                items.reverse();
                Value::Void
            }
            ArrOp::SortAsc | ArrOp::SortDesc => {
                if elem.ty == Ty::Str && !elem.handle {
                    // strings by `opCmp` (byte order)
                    items.sort_by(|a, b| match (a, b) {
                        (Value::Str(a), Value::Str(b)) => a.as_bytes().cmp(b.as_bytes()),
                        _ => std::cmp::Ordering::Equal,
                    });
                    if op == ArrOp::SortDesc {
                        items.reverse();
                    }
                    return Ok(Value::Void);
                }
                let Some(p) = elem_prim else { return exc("sort needs a primitive or string array") };
                // a stable sort; AngelScript's is an insertion sort for short arrays, a quicksort past that
                items.sort_by(|a, b| {
                    if compare(Cmp::Lt, p, a, b) {
                        std::cmp::Ordering::Less
                    } else if compare(Cmp::Lt, p, b, a) {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                });
                if op == ArrOp::SortDesc {
                    items.reverse();
                }
                Value::Void
            }
            ArrOp::Find | ArrOp::FindByRef => {
                let (start, v) = if args.len() > 1 { (args[0].as_i64() as u32 as usize, &args[1]) } else { (0, &args[0]) };
                let found = items.iter().enumerate().skip(start).find(|(_, x)| match (elem_prim, op) {
                    (Some(p), ArrOp::Find) => compare(Cmp::Eq, p, x, v),
                    (_, _) => match (x, v) {
                        (Value::Str(a), Value::Str(b)) => a == b,
                        (a, b) => a.same_object(b),
                    },
                });
                Value::Int(found.map(|(i, _)| i as i64).unwrap_or(-1))
            }
        })
    }
}
