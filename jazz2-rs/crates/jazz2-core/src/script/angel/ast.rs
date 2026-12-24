//! The syntax tree of an AngelScript module, as the parser leaves it (names unresolved, types as written)

/// A type as written: `const Foo<int, Bar@>@ const` or `int[]`
#[derive(Clone, Debug, PartialEq)]
pub struct TypeRef {
    pub is_const: bool,
    /// `Ns::Name` parts
    pub name: Vec<String>,
    pub args: Vec<TypeRef>,
    /// `[]` suffixes (each wraps the type in an `array<>`)
    pub arrays: u32,
    /// `@`, and whether the handle itself is `const` (`@ const`)
    pub handle: bool,
    pub handle_const: bool,
    /// `@` with `auto` / `?`: the `?` var type
    pub is_any: bool,
}

impl TypeRef {
    pub fn simple(name: &str) -> Self {
        TypeRef { is_const: false, name: vec![name.to_string()], args: Vec::new(), arrays: 0, handle: false, handle_const: false, is_any: false }
    }
    pub fn base_name(&self) -> &str {
        self.name.last().map(|s| s.as_str()).unwrap_or("")
    }
}

/// `&in`, `&out`, `&inout` (or `&` alone: inout)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    None,
    In,
    Out,
    InOut,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub ty: TypeRef,
    pub by_ref: RefKind,
    pub name: Option<String>,
    pub default: Option<Expr>,
    /// `...` (variadic)
    pub variadic: bool,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    /// None for a constructor or destructor
    pub ret: Option<TypeRef>,
    pub ret_ref: bool,
    pub params: Vec<Param>,
    pub body: Option<Vec<Stmt>>,
    pub is_const: bool,
    pub is_destructor: bool,
    /// `private`, `protected`, `override`, `final`, `explicit`, `property`, `shared`, `external`...
    pub attrs: Vec<String>,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct VarDecl {
    pub ty: TypeRef,
    pub vars: Vec<(String, VarInit)>,
    pub attrs: Vec<String>,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub enum VarInit {
    None,
    Expr(Expr),
    /// `= {a, b, {c}}`
    List(InitList),
    /// `Type name(args)`
    Args(Vec<Expr>),
}

#[derive(Clone, Debug)]
pub struct InitList(pub Vec<Option<InitItem>>);

#[derive(Clone, Debug)]
pub enum InitItem {
    Expr(Expr),
    List(InitList),
}

#[derive(Clone, Debug)]
pub struct Class {
    pub name: String,
    pub bases: Vec<String>,
    pub fields: Vec<VarDecl>,
    pub methods: Vec<Func>,
    /// virtual properties: name, type, getter, setter
    pub props: Vec<VirtualProp>,
    pub funcdefs: Vec<Funcdef>,
    pub attrs: Vec<String>,
    pub is_interface: bool,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct VirtualProp {
    pub name: String,
    pub ty: TypeRef,
    pub get: Option<Func>,
    pub set: Option<Func>,
}

#[derive(Clone, Debug)]
pub struct Enum {
    pub name: String,
    pub values: Vec<(String, Option<Expr>)>,
}

#[derive(Clone, Debug)]
pub struct Funcdef {
    pub name: String,
    pub ret: TypeRef,
    pub ret_ref: bool,
    pub params: Vec<Param>,
}

#[derive(Clone, Debug)]
pub enum Decl {
    Var(VarDecl),
    Func(Func),
    Class(Class),
    Enum(Enum),
    Funcdef(Funcdef),
    Typedef(TypeRef, String),
    Namespace(String, Vec<Decl>),
    /// `import void f() from "module";`
    Import(Func, String),
    VirtualProp(VirtualProp),
    Directive(String),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Var(VarDecl),
    Expr(Expr),
    Block(Vec<Stmt>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    /// init (a declaration or expressions), condition, increments
    For(Option<Box<Stmt>>, Option<Expr>, Vec<Expr>, Box<Stmt>),
    /// `foreach (T a, T b : expr)` (AngelScript 2.37)
    Foreach(Vec<(TypeRef, String)>, Expr, Box<Stmt>),
    Switch(Expr, Vec<Case>),
    Break,
    Continue,
    Return(Option<Expr>),
    Try(Vec<Stmt>, Vec<Stmt>),
    Empty,
}

#[derive(Clone, Debug)]
pub struct Case {
    /// None for `default`
    pub value: Option<Expr>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
    And,
    Or,
    Xor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Is,
    NotIs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Plus,
    Not,
    BitNot,
    PreInc,
    PreDec,
    PostInc,
    PostDec,
    /// `@expr`: the handle of
    Handle,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    /// the value, and whether it is a bits constant (hex/binary/octal: `uint`)
    Int(u64, bool),
    Float(f64, bool),
    Str(String),
    Bool(bool),
    Null,
    This,
    /// A (possibly scoped) name: `a`, `Ns::a`, `::a`
    Name(Vec<String>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// `a = b`, `a += b` (None: plain)
    Assign(Option<BinOp>, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Vec<Expr>),
    /// `array<T> = {...}`: an initialization list with its type
    TypedList(TypeRef, InitList),
    /// A call: the callee, the arguments (`name: value` named arguments keep their name)
    Call(Box<Expr>, Vec<(Option<String>, Expr)>),
    /// `cast<T>(e)`
    Cast(TypeRef, Box<Expr>),
    /// `T(args)` for a type that is not a plain name (`array<int>(3)`), or `int(x)`
    Construct(TypeRef, Vec<Expr>),
    /// `function(a, b) { ... }`
    Lambda(Vec<(Option<TypeRef>, RefKind, String)>, Vec<Stmt>),
    /// `{...}` where a value is expected (`array<int> a = {1,2}` is a `VarInit::List`; this is `Type = {..}`)
    List(InitList),
}
