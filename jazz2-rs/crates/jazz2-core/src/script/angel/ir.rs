//! The compiled form the interpreter runs: typed expressions with every conversion made explicit (what
//! AngelScript's bytecode does), places for the assignments, and structured statements.

use super::types::{IntTy, Value, DT};

/// A primitive the machine computes with
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prim {
    Bool,
    I(IntTy),
    F32,
    F64,
}

impl Prim {
    /// The kind an arithmetic is done in (`int`, `uint`, `int64`, `uint64`, `float`, `double`)
    pub fn is_float(self) -> bool {
        matches!(self, Prim::F32 | Prim::F64)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    And,
    Or,
    Xor,
    Shl,
    /// `>>`: logical
    Shr,
    /// `>>>`: arithmetic
    Sar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// A string method or operator the engine implements (`scriptstdstring`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrOp {
    Len,
    IsEmpty,
    Substr,
    FindFirst,
    FindLast,
    Insert,
    Erase,
    Resize,
    /// `opIndex`: the byte at
    At,
    ToUpper,
    ToLower,
    Split,
    FindFirstOf,
    FindLastOf,
    FindFirstNotOf,
    FindLastNotOf,
}

/// An `array<T>` method
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrOp {
    /// with a script callback `less(a, b)`
    Sort,
    Len,
    Resize,
    InsertLast,
    InsertAt,
    RemoveAt,
    RemoveLast,
    RemoveRange,
    Reserve,
    IsEmpty,
    SortAsc,
    SortDesc,
    Reverse,
    Find,
    FindByRef,
}

/// A free function the engine implements (math, string formatting)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    /// a `float`/`double` math function of one argument (by name)
    Math1(&'static str, bool),
    /// `atan2`, `pow`, `fmod`... (by name; double precision when set)
    Math2(&'static str, bool),
    Abs(Prim),
    FormatInt,
    FormatUInt,
    FormatFloat,
    ParseInt,
    ParseUInt,
    ParseFloat,
    Join,
    CloseTo,
}

/// A script function to call: direct (`usize`), or through the object's class by signature (virtual)
#[derive(Clone, Debug)]
pub enum Callee {
    Direct(usize),
    /// interned name + signature, looked up in the object's class
    Virtual(usize),
    Native(usize),
}

#[derive(Clone, Debug)]
pub enum Ir {
    K(Value),
    Local(u32),
    Global(u32),
    This,
    /// A field of a script object (the object, the field index)
    Field(Box<Ir>, u32),
    /// An array element (array, uint index)
    Elem(Box<Ir>, Box<Ir>),
    /// A string's byte (as a uint8)
    StrByte(Box<Ir>, Box<Ir>),
    /// A host property (of the object, or a global one)
    NativeProp(Option<Box<Ir>>, usize),
    /// A virtual property read through its getter (`this`, an index argument)
    Get(Callee, Option<Box<Ir>>, Option<Box<Ir>>),
    Conv(Box<Ir>, Prim, Prim),
    /// `Arith` in `Prim`
    Bin(Arith, Prim, Box<Ir>, Box<Ir>),
    Cmp(Cmp, Prim, Box<Ir>, Box<Ir>),
    StrCmp(Cmp, Box<Ir>, Box<Ir>),
    StrAdd(Box<Ir>, Box<Ir>),
    /// a primitive formatted for `string + x`
    ToStr(Box<Ir>, Prim),
    /// A dictionary's value as a number
    FromAny(Box<Ir>, Prim),
    Is(Box<Ir>, Box<Ir>, bool),
    Neg(Prim, Box<Ir>),
    BitNot(Prim, Box<Ir>),
    Not(Box<Ir>),
    And(Box<Ir>, Box<Ir>),
    Or(Box<Ir>, Box<Ir>),
    Ternary(Box<Ir>, Box<Ir>, Box<Ir>),
    /// Stores a value (rhs evaluated first, as AngelScript does); the result is the stored value
    Assign(Box<Place>, Box<Ir>),
    /// `a op= b`: the place read once, converted from `Prim` (the place's) to the operation's, combined, and
    /// converted back
    Compound(Box<Place>, Arith, Prim, Prim, Box<Ir>),
    /// `++a` / `a--`... in the place's own primitive
    IncDec(Box<Place>, Prim, bool, bool),
    /// Value assignment into an existing object (`a = b` for objects: the fields / items are copied)
    CopyInto(Box<Place>, Box<Ir>),
    Call(Callee, Option<Box<Ir>>, Vec<Arg>),
    /// A call through a function handle
    CallPtr(Box<Ir>, Vec<Arg>),
    /// A new script object: the class, its constructor (None: default), the arguments
    New(usize, Option<usize>, Vec<Arg>),
    /// `super(args)` in a constructor: the base class's constructor chain run on `this`
    SuperCtor(usize, Option<usize>, Vec<Arg>),
    /// A new array of `DT` with a length and a fill value (or empty)
    NewArray(DT, Option<Box<Ir>>, Option<Box<Ir>>),
    /// An array from an initialization list (its element type; nested lists are other `ArrayList`s)
    ArrayList(DT, Vec<Ir>),
    /// A new value of a host value type (its type), with its fields
    NewNativeValue(usize, Vec<Ir>),
    Arr(ArrOp, Box<Ir>, Vec<Ir>),
    Str(StrOp, Box<Ir>, Vec<Ir>),
    Builtin(Builtin, Vec<Ir>),
    /// A deep copy of an object (value semantics)
    Copy(Box<Ir>),
    /// A copy of a host value type: a script object it holds (a `jjBEHAVIOR`'s) stays the same object
    CopyNative(Box<Ir>),
    FuncPtr(usize, Option<Box<Ir>>),
    /// A handle cast: null unless the object is (derived from) the class
    CastHandle(Box<Ir>, usize),
    /// A handle to a host value made into a script value (the default value of a type)
    Default(DT),
    /// A string of a byte (`string(uint8)`) and other small constructions done by the machine
    Seq(Vec<Ir>, Box<Ir>),
}

/// Where an assignment stores
#[derive(Clone, Debug)]
pub enum Place {
    Local(u32),
    Global(u32),
    Field(Ir, u32),
    Elem(Ir, Ir),
    /// a byte of the string in a place (a variable, field or element)
    StrByte(Box<Place>, Ir),
    /// what a host's `T& opIndex()` refers to: the function, the object and the index
    HostIndex(usize, Ir, Vec<Arg>),
    NativeProp(Option<Ir>, usize),
    /// What a host reference that leads nowhere reads; writes are lost
    Dummy(Ir),
    /// A virtual property: getter, setter, `this`, index
    Accessor(Option<Callee>, Callee, Option<Ir>, Option<Ir>),
}

/// An argument: a value, or a reference (`&out`/`&inout`) written back from the parameter after the call
#[derive(Clone, Debug)]
pub enum Arg {
    Val(Ir),
    /// the place, and the conversion from the parameter's primitive to the place's (if they differ)
    Out(Place, Option<(Prim, Prim)>),
}

#[derive(Clone, Debug)]
pub enum St {
    Expr(Ir),
    If(Ir, Vec<St>, Vec<St>),
    /// `while`, `for` (condition first) and `do` (`post`): condition, body, the increments
    Loop { cond: Option<Ir>, body: Vec<St>, step: Vec<Ir>, post: bool },
    /// The value, the cases (value, index of their first statement; None = default), the statements
    Switch(Ir, Vec<(Option<i64>, usize)>, Vec<St>),
    Break,
    Continue,
    Return(Option<Ir>),
    Block(Vec<St>),
    Try(Vec<St>, Vec<St>),
}
