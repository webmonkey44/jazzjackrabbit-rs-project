//! Types and values: the data types the compiler checks (`asCDataType`), the values the interpreter holds, and
//! the description of what the host registers (native object types with their properties and methods, global
//! functions and properties: `RegisterObjectType()`, `RegisterGlobalFunction()`...).

use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntTy {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
}

impl IntTy {
    pub fn signed(self) -> bool {
        matches!(self, IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::I64)
    }
    pub fn bytes(self) -> u32 {
        match self {
            IntTy::I8 | IntTy::U8 => 1,
            IntTy::I16 | IntTy::U16 => 2,
            IntTy::I32 | IntTy::U32 => 4,
            IntTy::I64 | IntTy::U64 => 8,
        }
    }
    /// A value cut to this type (kept in an i64: unsigned types zero-extended, signed ones sign-extended; a
    /// uint64 keeps its bits)
    pub fn wrap(self, v: i64) -> i64 {
        match self {
            IntTy::I8 => v as i8 as i64,
            IntTy::I16 => v as i16 as i64,
            IntTy::I32 => v as i32 as i64,
            IntTy::I64 | IntTy::U64 => v,
            IntTy::U8 => v as u8 as i64,
            IntTy::U16 => v as u16 as i64,
            IntTy::U32 => v as u32 as i64,
        }
    }
}

/// A type (without the handle and const marks)
#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Void,
    Bool,
    Int(IntTy),
    F32,
    F64,
    Str,
    /// A script class
    Class(usize),
    /// `array<T>`
    Array(Rc<DT>),
    /// A registered (native) object type
    Native(usize),
    /// A funcdef
    Func(usize),
    /// An enum (an int32 to the machine)
    Enum(usize),
    /// The type of `null`
    Null,
    /// `?` (a variable type)
    Any,
}

/// `asCDataType`: a type, whether the variable holds a handle (`@`) and whether it is read-only
#[derive(Clone, Debug, PartialEq)]
pub struct DT {
    pub ty: Ty,
    pub handle: bool,
    pub cnst: bool,
}

impl DT {
    pub fn new(ty: Ty) -> Self {
        DT { ty, handle: false, cnst: false }
    }
    pub fn int() -> Self {
        DT::new(Ty::Int(IntTy::I32))
    }
    pub fn uint() -> Self {
        DT::new(Ty::Int(IntTy::U32))
    }
    pub fn void() -> Self {
        DT::new(Ty::Void)
    }
    pub fn boolean() -> Self {
        DT::new(Ty::Bool)
    }
    pub fn handle_of(ty: Ty) -> Self {
        DT { ty, handle: true, cnst: false }
    }
    pub fn is_void(&self) -> bool {
        self.ty == Ty::Void
    }
    /// A reference type: what a handle can point at
    pub fn is_ref_type(&self) -> bool {
        matches!(self.ty, Ty::Class(_) | Ty::Array(_) | Ty::Native(_) | Ty::Func(_) | Ty::Null)
    }
    pub fn is_numeric(&self) -> bool {
        matches!(self.ty, Ty::Int(_) | Ty::F32 | Ty::F64 | Ty::Enum(_))
    }
    pub fn int_ty(&self) -> Option<IntTy> {
        match self.ty {
            Ty::Int(i) => Some(i),
            Ty::Enum(_) => Some(IntTy::I32),
            _ => None,
        }
    }
    /// The same type without `const`
    pub fn unconst(&self) -> DT {
        DT { cnst: false, ..self.clone() }
    }
}

/// A script exception (it ends the call it happens in, as `asEXECUTION_EXCEPTION` does)
#[derive(Clone, Debug)]
pub struct Exception(pub String);

pub type ObjRef = Rc<RefCell<Object>>;

/// A heap object a handle points at
#[derive(Debug)]
pub enum Object {
    Script { class: usize, fields: Vec<Value> },
    Array { elem: DT, items: Vec<Value> },
    /// A value of a host value type (`jjPALCOLOR`): its registered properties are its fields
    NativeValue { ty: usize, fields: Vec<Value> },
    /// An object of the host's own (`jjPAL`, `jjSTREAM`, `jjLAYER`...)
    Host(Box<super::hostobj::HostObj>),
}

/// A value on the interpreter's stack or in a variable
#[derive(Clone, Debug, Default)]
pub enum Value {
    #[default]
    Void,
    Bool(bool),
    /// Any integer, kept wrapped to its type (see [`IntTy::wrap`])
    Int(i64),
    F32(f32),
    F64(f64),
    Str(Rc<str>),
    /// A script object or array (None: a null handle)
    Ref(Option<ObjRef>),
    /// A native object: its type and the host's id for it (None: a null handle)
    Native(Option<(usize, i64)>),
    /// A function handle: a script function (or a delegate: the function and its object)
    Func(Option<Rc<FuncRef>>),
}

#[derive(Debug)]
pub struct FuncRef {
    pub func: usize,
    pub this: Option<Value>,
}

impl Value {
    pub fn as_i64(&self) -> i64 {
        match *self {
            Value::Int(v) => v,
            Value::Bool(b) => b as i64,
            Value::F32(f) => f as i64,
            Value::F64(f) => f as i64,
            _ => 0,
        }
    }
    pub fn as_f64(&self) -> f64 {
        match *self {
            Value::F32(f) => f as f64,
            Value::F64(f) => f,
            Value::Int(v) => v as f64,
            _ => 0.0,
        }
    }
    pub fn as_bool(&self) -> bool {
        match *self {
            Value::Bool(b) => b,
            Value::Int(v) => v != 0,
            _ => false,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Ref(None) | Value::Native(None) | Value::Func(None))
    }
    /// The default value of a variable of `dt` (handles are null; objects are made by the compiler's code)
    pub fn default_for(dt: &DT) -> Value {
        if dt.handle {
            return match dt.ty {
                Ty::Native(_) => Value::Native(None),
                Ty::Func(_) => Value::Func(None),
                _ => Value::Ref(None),
            };
        }
        match &dt.ty {
            Ty::Bool => Value::Bool(false),
            Ty::Int(_) | Ty::Enum(_) => Value::Int(0),
            Ty::F32 => Value::F32(0.0),
            Ty::F64 => Value::F64(0.0),
            Ty::Str => Value::Str(Rc::from("")),
            Ty::Native(_) => Value::Native(None),
            Ty::Func(_) => Value::Func(None),
            Ty::Class(_) | Ty::Array(_) | Ty::Null => Value::Ref(None),
            Ty::Void | Ty::Any => Value::Void,
        }
    }
    /// Whether two handles point at the same object (`is`)
    pub fn same_object(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Ref(a), Value::Ref(b)) => match (a, b) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            },
            (Value::Native(a), Value::Native(b)) => a == b,
            (Value::Func(a), Value::Func(b)) => match (a, b) {
                (Some(a), Some(b)) => a.func == b.func && a.this.as_ref().zip(b.this.as_ref()).is_none_or(|(x, y)| x.same_object(y)),
                (None, None) => true,
                _ => false,
            },
            (a, b) => a.is_null() && b.is_null(),
        }
    }
}

/// What the host registers: native object types, global functions and global properties, each in a namespace
/// ("" for the global one). The interpreter calls the host by the ids given here.
#[derive(Default, Debug, Clone)]
pub struct Registry {
    pub types: Vec<NativeType>,
    pub funcs: Vec<NativeFunc>,
    pub props: Vec<NativeProp>,
    /// Enums: namespace, name, values
    pub enums: Vec<(String, String, Vec<(String, i64)>)>,
    /// Funcdefs (namespace, declaration: `void jjBEHAVIORFUNC(jjOBJ@)`)
    pub funcdefs: Vec<(String, String)>,
    /// Script source compiled ahead of every module (the host's interfaces)
    pub prelude: String,
}

#[derive(Debug, Clone)]
pub struct NativeType {
    pub name: String,
    /// A value type (copied on assignment; its properties are fields), else only handles hold it
    pub value_type: bool,
    pub props: Vec<NativeProp>,
    pub methods: Vec<NativeFunc>,
    /// Constructors (`void f(int, int)` declarations: what `T(args)` calls; the host returns the new value)
    pub ctors: Vec<NativeFunc>,
}

/// A property: its declaration (`int xPos`, `const int8 direction`) and its host id
#[derive(Debug, Clone)]
pub struct NativeProp {
    pub ns: String,
    pub decl: String,
    pub id: usize,
}

/// A function or method: its declaration (`void jjDrawSprite(float, float, int, int = 0)`) and its host id
#[derive(Debug, Clone)]
pub struct NativeFunc {
    pub ns: String,
    pub decl: String,
    pub id: usize,
}

/// A script string's bytes. JJ2's text has one byte a character: a script string holds each byte as the
/// character of that number, whatever the encoding of the script was.
pub fn raw(s: &str) -> std::borrow::Cow<'_, [u8]> {
    if s.is_ascii() {
        return s.as_bytes().into();
    }
    s.chars().map(|c| u8::try_from(c as u32).unwrap_or(b'?')).collect::<Vec<u8>>().into()
}

/// The script string of these bytes ([`raw`])
pub fn text(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// A script string as the rest of the game has its text: UTF-8 if that is what the bytes are
pub fn unicode(s: &str) -> String {
    std::str::from_utf8(&raw(s)).map_or_else(|_| s.to_string(), String::from)
}
