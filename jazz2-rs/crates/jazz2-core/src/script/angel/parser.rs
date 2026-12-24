//! AngelScript's parser (`as_parser.cpp`): a script section into declarations. It follows the language's own
//! rules where the grammar is ambiguous: a statement that starts like a type followed by a name is a
//! declaration, `Name<...>` is a template only for a known template name, and at the global or class level
//! `Type name(...)` is a function when a body follows (or a parameter list does), else a variable built with
//! constructor arguments.

use super::ast::*;
use super::lexer::{tokenize, Tok, Token};

#[derive(Debug)]
pub struct ParseError {
    pub line: u32,
    pub msg: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}

type R<T> = Result<T, ParseError>;

/// The primitive type names
const PRIMITIVES: &[&str] = &[
    "void", "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64", "float", "double", "bool", "auto",
];

/// The templates the engine registers (`array`) and the ones JJ2+ scripts may use
const TEMPLATES: &[&str] = &["array", "grid", "weakref", "const_weakref"];

/// Words that end an expression rather than name a variable after a type
const OPERATOR_WORDS: &[&str] = &["is", "and", "or", "xor", "not"];

pub fn parse(src: &str) -> R<Vec<Decl>> {
    let toks = tokenize(src).map_err(|e| ParseError { line: e.line, msg: e.msg })?;
    let mut p = Parser { toks, i: 0, undo: Vec::new(), signatures: false };
    let mut out = Vec::new();
    while !p.at_eof() {
        p.decl(&mut out)?;
    }
    Ok(out)
}

/// Parses a host declaration (`int f(uint8)`): a function there has no body
pub fn parse_signature(src: &str) -> R<Vec<Decl>> {
    let toks = tokenize(src).map_err(|e| ParseError { line: e.line, msg: e.msg })?;
    let mut p = Parser { toks, i: 0, undo: Vec::new(), signatures: true };
    let mut out = Vec::new();
    while !p.at_eof() {
        p.decl(&mut out)?;
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Token>,
    i: usize,
    /// Tokens changed by splitting `>>` while closing template arguments (index, original), for backtracking
    undo: Vec<(usize, Tok)>,
    /// Functions without a body are declarations (host signatures, interface methods)
    signatures: bool,
}

/// A save point for speculative parsing
struct Mark(usize, usize);

impl Parser {
    fn mark(&self) -> Mark {
        Mark(self.i, self.undo.len())
    }

    fn reset(&mut self, m: Mark) {
        while self.undo.len() > m.1 {
            let (i, t) = self.undo.pop().expect("undo");
            self.toks[i].tok = t;
        }
        self.i = m.0;
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.i + n).min(self.toks.len() - 1)].tok
    }

    fn line(&self) -> u32 {
        self.toks[self.i].line
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek(), Tok::Eof)
    }

    fn err<T>(&self, msg: impl Into<String>) -> R<T> {
        Err(ParseError { line: self.line(), msg: format!("{} (at {:?})", msg.into(), self.peek()) })
    }

    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Tok::Op(o) if *o == op)
    }

    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == w)
    }

    fn word_at(&self, n: usize, w: &str) -> bool {
        matches!(self.peek_at(n), Tok::Ident(s) if s == w)
    }

    fn op_at(&self, n: usize, op: &str) -> bool {
        matches!(self.peek_at(n), Tok::Op(o) if *o == op)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        if self.is_op(op) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn eat_word(&mut self, w: &str) -> bool {
        if self.is_word(w) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect_op(&mut self, op: &str) -> R<()> {
        if self.eat_op(op) {
            Ok(())
        } else {
            self.err(format!("expected '{op}'"))
        }
    }

    fn ident(&mut self) -> R<String> {
        if let Tok::Ident(s) = self.peek() {
            let s = s.clone();
            self.i += 1;
            Ok(s)
        } else {
            self.err("expected a name")
        }
    }

    /// Closes template arguments: a `>`, or the first `>` of `>>`, `>>>`, `>=`, `>>=`, `>>>=`
    fn close_angle(&mut self) -> R<()> {
        let rest = match self.peek() {
            Tok::Op(">") => {
                self.i += 1;
                return Ok(());
            }
            Tok::Op(">>") => ">",
            Tok::Op(">>>") => ">>",
            Tok::Op(">=") => "=",
            Tok::Op(">>=") => ">=",
            Tok::Op(">>>=") => ">>=",
            _ => return self.err("expected '>'"),
        };
        let old = std::mem::replace(&mut self.toks[self.i].tok, Tok::Op(rest));
        self.undo.push((self.i, old));
        Ok(())
    }

    // --- declarations ---------------------------------------------------------------------------------------

    fn attrs(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while let Tok::Ident(s) = self.peek() {
            if matches!(s.as_str(), "shared" | "external" | "abstract" | "final" | "mixin" | "private" | "protected") {
                // `final`/`abstract` precede `class`; a type named so is not a thing in practice
                out.push(s.clone());
                self.i += 1;
            } else {
                break;
            }
        }
        out
    }

    fn decl(&mut self, out: &mut Vec<Decl>) -> R<()> {
        if let Tok::Directive(d) = self.peek() {
            out.push(Decl::Directive(d.clone()));
            self.i += 1;
            return Ok(());
        }
        if self.eat_op(";") {
            return Ok(());
        }
        self.metadata();
        let attrs = self.attrs();
        if self.is_word("class") || self.is_word("interface") {
            let c = self.class(attrs)?;
            out.push(Decl::Class(c));
            return Ok(());
        }
        if self.eat_word("enum") {
            out.push(Decl::Enum(self.enum_body()?));
            return Ok(());
        }
        if self.eat_word("funcdef") {
            out.push(Decl::Funcdef(self.funcdef()?));
            return Ok(());
        }
        if self.eat_word("typedef") {
            let ty = self.type_ref()?;
            let name = self.ident()?;
            self.expect_op(";")?;
            out.push(Decl::Typedef(ty, name));
            return Ok(());
        }
        if self.eat_word("namespace") {
            let mut name = self.ident()?;
            while self.eat_op("::") {
                name = format!("{name}::{}", self.ident()?);
            }
            self.expect_op("{")?;
            let mut inner = Vec::new();
            while !self.eat_op("}") {
                if self.at_eof() {
                    return self.err("unterminated namespace");
                }
                self.decl(&mut inner)?;
            }
            out.push(Decl::Namespace(name, inner));
            return Ok(());
        }
        if self.eat_word("import") {
            let f = self.func_after_type(None, Vec::new(), false)?;
            if !self.eat_word("from") {
                return self.err("expected 'from'");
            }
            let Tok::Str(m) = self.peek().clone() else { return self.err("expected a module name") };
            self.i += 1;
            self.expect_op(";")?;
            out.push(Decl::Import(f, m));
            return Ok(());
        }
        // a function, a variable or a virtual property
        match self.member(None, attrs)? {
            Member::Func(f) => out.push(Decl::Func(f)),
            Member::Var(v) => out.push(Decl::Var(v)),
            Member::Prop(p) => out.push(Decl::VirtualProp(p)),
            Member::Funcdef(f) => out.push(Decl::Funcdef(f)),
        }
        Ok(())
    }

    fn enum_body(&mut self) -> R<Enum> {
        let name = self.ident()?;
        let mut values = Vec::new();
        if self.eat_op(";") {
            return Ok(Enum { name, values });
        }
        self.expect_op("{")?;
        while !self.eat_op("}") {
            let v = self.ident()?;
            let e = if self.eat_op("=") { Some(self.assign()?) } else { None };
            values.push((v, e));
            if !self.eat_op(",") {
                self.expect_op("}")?;
                break;
            }
        }
        Ok(Enum { name, values })
    }

    fn funcdef(&mut self) -> R<Funcdef> {
        let ret = self.type_ref()?;
        let ret_ref = self.eat_op("&");
        let name = self.ident()?;
        let params = self.params()?;
        self.expect_op(";")?;
        Ok(Funcdef { name, ret, ret_ref, params })
    }

    /// `[...]` before a declaration: metadata, which the C++ `ScriptLoader` takes out of the source
    fn metadata(&mut self) {
        while self.is_op("[") {
            let mut depth = 0;
            loop {
                match self.peek() {
                    Tok::Op("[") => depth += 1,
                    Tok::Op("]") => depth -= 1,
                    Tok::Eof => return,
                    _ => {}
                }
                self.i += 1;
                if depth == 0 {
                    break;
                }
            }
        }
    }

    fn class(&mut self, attrs: Vec<String>) -> R<Class> {
        let line = self.line();
        let is_interface = self.is_word("interface");
        self.i += 1;
        let name = self.ident()?;
        let mut c = Class { name: name.clone(), bases: Vec::new(), fields: Vec::new(), methods: Vec::new(), props: Vec::new(), funcdefs: Vec::new(), attrs, is_interface, line };
        if self.eat_op(";") {
            return Ok(c);
        }
        if self.eat_op(":") {
            loop {
                let global = if self.eat_op("::") { "::" } else { "" };
                let mut b = format!("{global}{}", self.ident()?);
                while self.eat_op("::") {
                    b = format!("{b}::{}", self.ident()?);
                }
                c.bases.push(b);
                if !self.eat_op(",") {
                    break;
                }
            }
        }
        self.expect_op("{")?;
        while !self.eat_op("}") {
            if self.at_eof() {
                return self.err("unterminated class");
            }
            if self.eat_op(";") {
                continue;
            }
            self.metadata();
            let attrs = self.attrs();
            if self.eat_word("funcdef") {
                c.funcdefs.push(self.funcdef()?);
                continue;
            }
            let outer = self.signatures;
            self.signatures |= is_interface;
            let m = self.member(Some(&name), attrs);
            self.signatures = outer;
            match m? {
                Member::Func(f) => c.methods.push(f),
                Member::Var(v) => c.fields.push(v),
                Member::Prop(p) => c.props.push(p),
                Member::Funcdef(f) => c.funcdefs.push(f),
            }
        }
        Ok(c)
    }

    /// A function, variable or virtual property at the global or class level
    fn member(&mut self, class: Option<&str>, attrs: Vec<String>) -> R<Member> {
        let line = self.line();
        // constructor / destructor
        if let Some(cn) = class {
            if self.is_op("~") && self.word_at(1, cn) {
                self.i += 2;
                let mut f = self.func_rest(cn.to_string(), None, false, attrs, line)?;
                f.is_destructor = true;
                return Ok(Member::Func(f));
            }
            if self.is_word(cn) && self.op_at(1, "(") {
                self.i += 1;
                let f = self.func_rest(cn.to_string(), None, false, attrs, line)?;
                return Ok(Member::Func(f));
            }
        }
        let ty = self.type_ref()?;
        let ret_ref = self.eat_op("&");
        let name = self.ident()?;
        let external = attrs.iter().any(|a| a == "external");
        if self.is_op("(") && (external || self.looks_like_function()) {
            let f = self.func_rest(name, Some(ty), ret_ref, attrs, line)?;
            return Ok(Member::Func(f));
        }
        if self.is_op("{") {
            return Ok(Member::Prop(self.virtual_prop(name, ty)?));
        }
        let v = self.var_rest(ty, name, attrs, line)?;
        Ok(Member::Var(v))
    }

    /// At `(` after `Type name`: whether a function follows (a body after the parentheses, or a parameter list
    /// inside them) rather than a variable with constructor arguments
    fn looks_like_function(&mut self) -> bool {
        // the closing parenthesis
        let mut depth = 0;
        let mut j = self.i;
        loop {
            match &self.toks[j].tok {
                Tok::Op("(") => depth += 1,
                Tok::Op(")") => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Eof => return false,
                _ => {}
            }
            j += 1;
        }
        let mut k = j + 1;
        while matches!(&self.toks[k].tok, Tok::Ident(s) if matches!(s.as_str(), "const" | "override" | "final" | "property" | "explicit" | "delete")) {
            k += 1;
        }
        if matches!(self.toks[k].tok, Tok::Op("{")) {
            return true;
        }
        // `Type name(...);` in a script is a variable with constructor arguments (`asCParser::IsVarDecl()`)
        if !self.signatures {
            return k > j + 1;
        }
        // `name();` or a parameter list
        if j == self.i + 1 {
            return true;
        }
        let m = self.mark();
        self.i += 1;
        let r = self.is_word("void") && self.op_at(1, ")") || self.param().is_ok() && (self.is_op(",") || self.is_op(")"));
        self.reset(m);
        r
    }

    fn func_after_type(&mut self, class: Option<&str>, attrs: Vec<String>, _in_class: bool) -> R<Func> {
        let _ = class;
        let line = self.line();
        let ty = self.type_ref()?;
        let ret_ref = self.eat_op("&");
        let name = self.ident()?;
        self.func_rest(name, Some(ty), ret_ref, attrs, line)
    }

    fn func_rest(&mut self, name: String, ret: Option<TypeRef>, ret_ref: bool, mut attrs: Vec<String>, line: u32) -> R<Func> {
        let params = self.params()?;
        let mut is_const = false;
        loop {
            if self.eat_word("const") {
                is_const = true;
            } else if let Tok::Ident(s) = self.peek() {
                if matches!(s.as_str(), "override" | "final" | "property" | "explicit" | "delete") {
                    attrs.push(s.clone());
                    self.i += 1;
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        let body = if self.eat_op(";") { None } else { Some(self.block()?) };
        Ok(Func { name, ret, ret_ref, params, body, is_const, is_destructor: false, attrs, line })
    }

    fn params(&mut self) -> R<Vec<Param>> {
        self.expect_op("(")?;
        let mut out = Vec::new();
        if self.eat_op(")") {
            return Ok(out);
        }
        if self.is_word("void") && self.op_at(1, ")") {
            self.i += 2;
            return Ok(out);
        }
        loop {
            out.push(self.param()?);
            if self.eat_op(")") {
                break;
            }
            self.expect_op(",")?;
        }
        Ok(out)
    }

    fn param(&mut self) -> R<Param> {
        if self.eat_op("...") {
            return Ok(Param { ty: TypeRef::simple("?"), by_ref: RefKind::None, name: None, default: None, variadic: true });
        }
        let ty = self.type_ref()?;
        let mut by_ref = RefKind::None;
        if self.eat_op("&") {
            by_ref = if self.eat_word("in") {
                RefKind::In
            } else if self.eat_word("out") {
                RefKind::Out
            } else {
                self.eat_word("inout");
                RefKind::InOut
            };
        }
        let mut variadic = false;
        if self.eat_op("...") {
            variadic = true;
        }
        let name = if let Tok::Ident(s) = self.peek() {
            let s = s.clone();
            self.i += 1;
            Some(s)
        } else {
            None
        };
        let default = if self.eat_op("=") {
            let line = self.line();
            Some(if self.eat_word("void") { Expr { kind: ExprKind::Name(vec!["void".into()]), line } } else { self.assign()? })
        } else {
            None
        };
        Ok(Param { ty, by_ref, name, default, variadic })
    }

    fn virtual_prop(&mut self, name: String, ty: TypeRef) -> R<VirtualProp> {
        self.expect_op("{")?;
        let mut p = VirtualProp { name: name.clone(), ty: ty.clone(), get: None, set: None };
        while !self.eat_op("}") {
            let line = self.line();
            let attrs = self.attrs();
            let which = self.ident()?;
            let mut is_const = false;
            let mut attrs = attrs;
            loop {
                if self.eat_word("const") {
                    is_const = true;
                } else if self.eat_word("override") {
                    attrs.push("override".into());
                } else if self.eat_word("final") {
                    attrs.push("final".into());
                } else {
                    break;
                }
            }
            let body = if self.eat_op(";") { None } else { Some(self.block()?) };
            match which.as_str() {
                "get" => p.get = Some(Func { name: format!("get_{name}"), ret: Some(ty.clone()), ret_ref: false, params: Vec::new(), body, is_const, is_destructor: false, attrs, line }),
                "set" => {
                    let param = Param { ty: ty.clone(), by_ref: RefKind::None, name: Some("value".into()), default: None, variadic: false };
                    p.set = Some(Func { name: format!("set_{name}"), ret: Some(TypeRef::simple("void")), ret_ref: false, params: vec![param], body, is_const, is_destructor: false, attrs, line })
                }
                _ => return self.err("expected 'get' or 'set'"),
            }
        }
        Ok(p)
    }

    /// The rest of a variable declaration after `Type name`
    fn var_rest(&mut self, ty: TypeRef, first: String, attrs: Vec<String>, line: u32) -> R<VarDecl> {
        let mut vars = Vec::new();
        let mut name = first;
        loop {
            let init = if self.eat_op("=") {
                if self.is_op("{") {
                    VarInit::List(self.init_list()?)
                } else {
                    VarInit::Expr(self.assign()?)
                }
            } else if self.is_op("(") {
                self.i += 1;
                let mut args = Vec::new();
                if !self.eat_op(")") {
                    loop {
                        args.push(self.assign()?);
                        if self.eat_op(")") {
                            break;
                        }
                        self.expect_op(",")?;
                    }
                }
                VarInit::Args(args)
            } else {
                VarInit::None
            };
            vars.push((name, init));
            if !self.eat_op(",") {
                break;
            }
            name = self.ident()?;
        }
        self.expect_op(";")?;
        Ok(VarDecl { ty, vars, attrs, line })
    }

    fn init_list(&mut self) -> R<InitList> {
        self.expect_op("{")?;
        let mut items = Vec::new();
        if self.eat_op("}") {
            return Ok(InitList(items));
        }
        loop {
            if self.is_op(",") || self.is_op("}") {
                // an empty element (`{1,,3}`)
                items.push(None);
            } else if self.is_op("{") {
                items.push(Some(InitItem::List(self.init_list()?)));
            } else {
                items.push(Some(InitItem::Expr(self.assign()?)));
            }
            if self.eat_op("}") {
                break;
            }
            self.expect_op(",")?;
            if self.eat_op("}") {
                // a trailing comma
                break;
            }
        }
        Ok(InitList(items))
    }

    // --- types ----------------------------------------------------------------------------------------------

    fn type_ref(&mut self) -> R<TypeRef> {
        let is_const = self.eat_word("const");
        let mut name = Vec::new();
        if self.eat_op("::") {
            name.push(String::new());
        }
        if self.eat_op("?") {
            let mut t = TypeRef::simple("?");
            t.is_const = is_const;
            t.is_any = true;
            return Ok(t);
        }
        name.push(self.ident()?);
        while self.is_op("::") && matches!(self.peek_at(1), Tok::Ident(_)) {
            self.i += 1;
            name.push(self.ident()?);
        }
        let mut args = Vec::new();
        if self.is_op("<") && TEMPLATES.contains(&name.last().map(|s| s.as_str()).unwrap_or("")) || self.is_op("<") && self.template_args_follow() {
            self.i += 1;
            loop {
                args.push(self.type_ref()?);
                if !self.eat_op(",") {
                    break;
                }
            }
            self.close_angle()?;
        }
        let mut t = TypeRef { is_const, name, args, arrays: 0, handle: false, handle_const: false, is_any: false };
        loop {
            if self.is_op("[") && self.op_at(1, "]") {
                self.i += 2;
                t.arrays += 1;
            } else if self.eat_op("@") {
                if t.arrays > 0 || t.handle {
                    // `int[]@`: a handle to the array
                }
                t.handle = true;
                if self.eat_word("const") {
                    t.handle_const = true;
                }
            } else {
                break;
            }
        }
        Ok(t)
    }

    /// Whether `<` at the cursor opens template arguments that close and are followed by something a type is
    /// followed by (for templates the parser does not know by name)
    fn template_args_follow(&mut self) -> bool {
        let m = self.mark();
        self.i += 1;
        let ok = (|| -> R<bool> {
            loop {
                self.type_ref()?;
                if !self.eat_op(",") {
                    break;
                }
            }
            self.close_angle()?;
            Ok(matches!(self.peek(), Tok::Ident(_)) || self.is_op("@") || self.is_op("(") || self.is_op("[") || self.is_op("&"))
        })()
        .unwrap_or(false);
        self.reset(m);
        ok
    }

    /// Whether a variable declaration starts here (in a statement)
    fn is_var_decl(&mut self) -> bool {
        match self.peek() {
            Tok::Ident(s) if s == "const" => return true,
            Tok::Ident(s) if PRIMITIVES.contains(&s.as_str()) => {
                // `int(x)` is a conversion
                return !self.op_at(1, "(");
            }
            Tok::Ident(s) if OPERATOR_WORDS.contains(&s.as_str()) || matches!(s.as_str(), "this" | "null" | "true" | "false" | "cast" | "function" | "super") => {
                return false
            }
            Tok::Ident(_) | Tok::Op("::") => {}
            Tok::Op("?") => return true,
            _ => return false,
        }
        let m = self.mark();
        let r = self.type_ref().is_ok() && matches!(self.peek(), Tok::Ident(s) if !OPERATOR_WORDS.contains(&s.as_str()));
        self.reset(m);
        r
    }

    // --- statements -----------------------------------------------------------------------------------------

    fn block(&mut self) -> R<Vec<Stmt>> {
        self.expect_op("{")?;
        let mut out = Vec::new();
        while !self.eat_op("}") {
            if self.at_eof() {
                return self.err("unterminated block");
            }
            out.push(self.stmt()?);
        }
        Ok(out)
    }

    fn stmt(&mut self) -> R<Stmt> {
        if self.is_op("{") {
            return Ok(Stmt::Block(self.block()?));
        }
        if self.eat_op(";") {
            return Ok(Stmt::Empty);
        }
        if let Tok::Ident(w) = self.peek().clone() {
            match w.as_str() {
                "if" => {
                    self.i += 1;
                    self.expect_op("(")?;
                    let c = self.expr()?;
                    self.expect_op(")")?;
                    let t = self.stmt()?;
                    let e = if self.eat_word("else") { Some(Box::new(self.stmt()?)) } else { None };
                    return Ok(Stmt::If(c, Box::new(t), e));
                }
                "while" => {
                    self.i += 1;
                    self.expect_op("(")?;
                    let c = self.expr()?;
                    self.expect_op(")")?;
                    return Ok(Stmt::While(c, Box::new(self.stmt()?)));
                }
                "do" => {
                    self.i += 1;
                    let body = self.stmt()?;
                    if !self.eat_word("while") {
                        return self.err("expected 'while'");
                    }
                    self.expect_op("(")?;
                    let c = self.expr()?;
                    self.expect_op(")")?;
                    self.expect_op(";")?;
                    return Ok(Stmt::DoWhile(Box::new(body), c));
                }
                "for" => return self.for_stmt(),
                "foreach" => {
                    self.i += 1;
                    self.expect_op("(")?;
                    let mut vars = Vec::new();
                    loop {
                        let t = self.type_ref()?;
                        let n = self.ident()?;
                        vars.push((t, n));
                        if !self.eat_op(",") {
                            break;
                        }
                    }
                    self.expect_op(":")?;
                    let e = self.expr()?;
                    self.expect_op(")")?;
                    return Ok(Stmt::Foreach(vars, e, Box::new(self.stmt()?)));
                }
                "switch" => return self.switch_stmt(),
                "break" => {
                    self.i += 1;
                    self.expect_op(";")?;
                    return Ok(Stmt::Break);
                }
                "continue" => {
                    self.i += 1;
                    self.expect_op(";")?;
                    return Ok(Stmt::Continue);
                }
                "return" => {
                    self.i += 1;
                    if self.eat_op(";") {
                        return Ok(Stmt::Return(None));
                    }
                    let e = self.expr()?;
                    self.expect_op(";")?;
                    return Ok(Stmt::Return(Some(e)));
                }
                "try" => {
                    self.i += 1;
                    let t = self.block()?;
                    if !self.eat_word("catch") {
                        return self.err("expected 'catch'");
                    }
                    let c = self.block()?;
                    return Ok(Stmt::Try(t, c));
                }
                _ => {}
            }
        }
        if self.is_var_decl() {
            let line = self.line();
            let ty = self.type_ref()?;
            let name = self.ident()?;
            return Ok(Stmt::Var(self.var_rest(ty, name, Vec::new(), line)?));
        }
        let e = self.expr()?;
        self.expect_op(";")?;
        Ok(Stmt::Expr(e))
    }

    fn for_stmt(&mut self) -> R<Stmt> {
        self.i += 1;
        self.expect_op("(")?;
        let init = if self.eat_op(";") {
            None
        } else if self.is_var_decl() {
            let line = self.line();
            let ty = self.type_ref()?;
            let name = self.ident()?;
            Some(Box::new(Stmt::Var(self.var_rest(ty, name, Vec::new(), line)?)))
        } else {
            let e = self.expr()?;
            self.expect_op(";")?;
            Some(Box::new(Stmt::Expr(e)))
        };
        let cond = if self.is_op(";") { None } else { Some(self.expr()?) };
        self.expect_op(";")?;
        let mut incs = Vec::new();
        if !self.is_op(")") {
            loop {
                incs.push(self.assign()?);
                if !self.eat_op(",") {
                    break;
                }
            }
        }
        self.expect_op(")")?;
        let body = self.stmt()?;
        Ok(Stmt::For(init, cond, incs, Box::new(body)))
    }

    fn switch_stmt(&mut self) -> R<Stmt> {
        self.i += 1;
        self.expect_op("(")?;
        let e = self.expr()?;
        self.expect_op(")")?;
        self.expect_op("{")?;
        let mut cases: Vec<Case> = Vec::new();
        while !self.eat_op("}") {
            if self.eat_word("case") {
                let v = self.expr()?;
                self.expect_op(":")?;
                cases.push(Case { value: Some(v), body: Vec::new() });
            } else if self.eat_word("default") {
                self.expect_op(":")?;
                cases.push(Case { value: None, body: Vec::new() });
            } else {
                let s = self.stmt()?;
                match cases.last_mut() {
                    Some(c) => c.body.push(s),
                    None => return self.err("a statement before the first case"),
                }
            }
        }
        Ok(Stmt::Switch(e, cases))
    }

    // --- expressions ----------------------------------------------------------------------------------------

    /// A comma is not an operator in AngelScript: an expression is an assignment
    fn expr(&mut self) -> R<Expr> {
        self.assign()
    }

    fn assign(&mut self) -> R<Expr> {
        let line = self.line();
        let lhs = self.ternary()?;
        let op = match self.peek() {
            Tok::Op("=") => None,
            Tok::Op("+=") => Some(BinOp::Add),
            Tok::Op("-=") => Some(BinOp::Sub),
            Tok::Op("*=") => Some(BinOp::Mul),
            Tok::Op("/=") => Some(BinOp::Div),
            Tok::Op("%=") => Some(BinOp::Mod),
            Tok::Op("**=") => Some(BinOp::Pow),
            Tok::Op("&=") => Some(BinOp::BitAnd),
            Tok::Op("|=") => Some(BinOp::BitOr),
            Tok::Op("^=") => Some(BinOp::BitXor),
            Tok::Op("<<=") => Some(BinOp::Shl),
            Tok::Op(">>=") => Some(BinOp::Shr),
            Tok::Op(">>>=") => Some(BinOp::UShr),
            _ => return Ok(lhs),
        };
        self.i += 1;
        let rhs = if self.is_op("{") { Expr { kind: ExprKind::List(self.init_list()?), line: self.line() } } else { self.assign()? };
        Ok(Expr { kind: ExprKind::Assign(op, Box::new(lhs), Box::new(rhs)), line })
    }

    fn ternary(&mut self) -> R<Expr> {
        let line = self.line();
        let c = self.binary(0)?;
        if self.eat_op("?") {
            let a = self.assign()?;
            self.expect_op(":")?;
            let b = self.assign()?;
            return Ok(Expr { kind: ExprKind::Ternary(Box::new(c), Box::new(a), Box::new(b)), line });
        }
        Ok(c)
    }

    /// The binary operator at the cursor and its level (0 binds loosest)
    fn bin_op(&self) -> Option<(BinOp, u8)> {
        Some(match self.peek() {
            Tok::Op("||") => (BinOp::Or, 0),
            Tok::Ident(s) if s == "or" => (BinOp::Or, 0),
            Tok::Op("&&") => (BinOp::And, 1),
            Tok::Ident(s) if s == "and" => (BinOp::And, 1),
            Tok::Op("==") => (BinOp::Eq, 2),
            Tok::Op("!=") => (BinOp::Ne, 2),
            Tok::Ident(s) if s == "is" => (BinOp::Is, 2),
            Tok::Op("!is") => (BinOp::NotIs, 2),
            Tok::Op("^^") => (BinOp::Xor, 2),
            Tok::Ident(s) if s == "xor" => (BinOp::Xor, 2),
            Tok::Op("<") => (BinOp::Lt, 3),
            Tok::Op("<=") => (BinOp::Le, 3),
            Tok::Op(">") => (BinOp::Gt, 3),
            Tok::Op(">=") => (BinOp::Ge, 3),
            Tok::Op("|") => (BinOp::BitOr, 4),
            Tok::Op("^") => (BinOp::BitXor, 5),
            Tok::Op("&") => (BinOp::BitAnd, 6),
            Tok::Op("<<") => (BinOp::Shl, 7),
            Tok::Op(">>") => (BinOp::Shr, 7),
            Tok::Op(">>>") => (BinOp::UShr, 7),
            Tok::Op("+") => (BinOp::Add, 8),
            Tok::Op("-") => (BinOp::Sub, 8),
            Tok::Op("*") => (BinOp::Mul, 9),
            Tok::Op("/") => (BinOp::Div, 9),
            Tok::Op("%") => (BinOp::Mod, 9),
            Tok::Op("**") => (BinOp::Pow, 10),
            _ => return None,
        })
    }

    /// Precedence climbing; `**` is right-associative
    fn binary(&mut self, min: u8) -> R<Expr> {
        let mut lhs = self.unary()?;
        while let Some((op, level)) = self.bin_op() {
            if level < min {
                break;
            }
            let line = self.line();
            self.i += 1;
            let next = if op == BinOp::Pow { level } else { level + 1 };
            let rhs = self.binary(next)?;
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), line };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> R<Expr> {
        let line = self.line();
        let op = match self.peek() {
            Tok::Op("-") => Some(UnOp::Neg),
            Tok::Op("+") => Some(UnOp::Plus),
            Tok::Op("!") => Some(UnOp::Not),
            Tok::Ident(s) if s == "not" => Some(UnOp::Not),
            Tok::Op("~") => Some(UnOp::BitNot),
            Tok::Op("++") => Some(UnOp::PreInc),
            Tok::Op("--") => Some(UnOp::PreDec),
            Tok::Op("@") => Some(UnOp::Handle),
            _ => None,
        };
        if let Some(op) = op {
            self.i += 1;
            let e = self.unary()?;
            // fold a negated literal (`-2147483648` must stay an int)
            if op == UnOp::Neg {
                if let ExprKind::Float(v, f) = e.kind {
                    return Ok(Expr { kind: ExprKind::Float(-v, f), line });
                }
            }
            return Ok(Expr { kind: ExprKind::Unary(op, Box::new(e)), line });
        }
        self.postfix()
    }

    fn postfix(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        loop {
            let line = self.line();
            if self.eat_op(".") {
                let name = self.ident()?;
                e = Expr { kind: ExprKind::Member(Box::new(e), name), line };
            } else if self.eat_op("[") {
                let mut idx = Vec::new();
                loop {
                    // named index arguments are rare; plain ones only
                    idx.push(self.assign()?);
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.expect_op("]")?;
                e = Expr { kind: ExprKind::Index(Box::new(e), idx), line };
            } else if self.is_op("(") {
                let args = self.args()?;
                e = Expr { kind: ExprKind::Call(Box::new(e), args), line };
            } else if self.eat_op("++") {
                e = Expr { kind: ExprKind::Unary(UnOp::PostInc, Box::new(e)), line };
            } else if self.eat_op("--") {
                e = Expr { kind: ExprKind::Unary(UnOp::PostDec, Box::new(e)), line };
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn args(&mut self) -> R<Vec<(Option<String>, Expr)>> {
        self.expect_op("(")?;
        let mut out = Vec::new();
        if self.eat_op(")") {
            return Ok(out);
        }
        loop {
            // `name: value` (or the older `name = value`)
            let name = if matches!(self.peek(), Tok::Ident(_)) && self.op_at(1, ":") && !self.op_at(1, "::") {
                let n = self.ident()?;
                self.i += 1;
                Some(n)
            } else {
                None
            };
            let v = if self.is_op("{") { Expr { kind: ExprKind::List(self.init_list()?), line: self.line() } } else { self.assign()? };
            out.push((name, v));
            if self.eat_op(")") {
                break;
            }
            self.expect_op(",")?;
        }
        Ok(out)
    }

    /// `Type(args)`, or `array<int> = {...}` (an anonymous initialization list)
    fn type_expr(&mut self) -> R<Expr> {
        let line = self.line();
        let t = self.type_ref()?;
        if self.is_op("(") {
            let args = self.args()?.into_iter().map(|(_, e)| e).collect();
            return Ok(Expr { kind: ExprKind::Construct(t, args), line });
        }
        if self.is_op("=") && self.op_at(1, "{") {
            self.i += 1;
            return Ok(Expr { kind: ExprKind::TypedList(t, self.init_list()?), line });
        }
        self.err("expected '(' after a type")
    }

    fn primary(&mut self) -> R<Expr> {
        let line = self.line();
        let k = |kind| Ok(Expr { kind, line });
        match self.peek().clone() {
            Tok::Int(v, bits) => {
                self.i += 1;
                k(ExprKind::Int(v, bits))
            }
            Tok::Float(v, f) => {
                self.i += 1;
                k(ExprKind::Float(v, f))
            }
            Tok::Str(s) => {
                self.i += 1;
                let mut s = s;
                // adjacent literals join
                while let Tok::Str(t) = self.peek() {
                    s.push_str(t);
                    self.i += 1;
                }
                k(ExprKind::Str(s))
            }
            Tok::Op("(") => {
                self.i += 1;
                let e = self.expr()?;
                self.expect_op(")")?;
                Ok(e)
            }
            Tok::Op("{") => k(ExprKind::List(self.init_list()?)),
            Tok::Op("::") if matches!(self.peek_at(1), Tok::Ident(w) if TEMPLATES.contains(&w.as_str())) && self.op_at(2, "<") => self.type_expr(),
            Tok::Op("::") => {
                self.i += 1;
                let mut name = vec![String::new(), self.ident()?];
                while self.is_op("::") {
                    self.i += 1;
                    name.push(self.ident()?);
                }
                k(ExprKind::Name(name))
            }
            Tok::Ident(w) => match w.as_str() {
                "true" => {
                    self.i += 1;
                    k(ExprKind::Bool(true))
                }
                "false" => {
                    self.i += 1;
                    k(ExprKind::Bool(false))
                }
                "null" => {
                    self.i += 1;
                    k(ExprKind::Null)
                }
                "this" => {
                    self.i += 1;
                    k(ExprKind::This)
                }
                "super" => {
                    self.i += 1;
                    k(ExprKind::Name(vec!["super".into()]))
                }
                "cast" => {
                    self.i += 1;
                    self.expect_op("<")?;
                    let t = self.type_ref()?;
                    self.close_angle()?;
                    self.expect_op("(")?;
                    let e = self.expr()?;
                    self.expect_op(")")?;
                    k(ExprKind::Cast(t, Box::new(e)))
                }
                "function" if self.op_at(1, "(") => {
                    self.i += 1;
                    self.expect_op("(")?;
                    let mut params = Vec::new();
                    if !self.eat_op(")") {
                        loop {
                            // `a`, or `Type a`, or `Type &in a`
                            let (ty, name) = if matches!(self.peek(), Tok::Ident(_)) && (self.op_at(1, ",") || self.op_at(1, ")")) {
                                (None, self.ident()?)
                            } else {
                                let t = self.type_ref()?;
                                let mut rk = RefKind::None;
                                if self.eat_op("&") {
                                    rk = if self.eat_word("in") {
                                        RefKind::In
                                    } else if self.eat_word("out") {
                                        RefKind::Out
                                    } else {
                                        self.eat_word("inout");
                                        RefKind::InOut
                                    };
                                }
                                let n = self.ident()?;
                                params.push((Some(t), rk, n));
                                if self.eat_op(")") {
                                    break;
                                }
                                self.expect_op(",")?;
                                continue;
                            };
                            params.push((ty, RefKind::None, name));
                            if self.eat_op(")") {
                                break;
                            }
                            self.expect_op(",")?;
                        }
                    }
                    let body = self.block()?;
                    k(ExprKind::Lambda(params, body))
                }
                _ => {
                    // a primitive conversion `int(x)` or a template construction `array<int>(3)`
                    if PRIMITIVES.contains(&w.as_str()) || self.op_at(1, "<") && TEMPLATES.contains(&w.as_str()) || self.word_at(0, "const") {
                        return self.type_expr();
                    }
                    self.i += 1;
                    let mut name = vec![w];
                    while self.is_op("::") && matches!(self.peek_at(1), Tok::Ident(_)) {
                        self.i += 1;
                        name.push(self.ident()?);
                    }
                    k(ExprKind::Name(name))
                }
            },
            _ => self.err("expected an expression"),
        }
    }
}

enum Member {
    Func(Func),
    Var(VarDecl),
    Prop(VirtualProp),
    #[allow(dead_code)]
    Funcdef(Funcdef),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations() {
        let src = r#"
            const uint A = 1;
            array<array<int>> grid(3);
            class C : B { int x = 1, y; C() { x = 2; } ~C() {} int get() const { return x; } int p { get { return 1; } } }
            enum E { a, b = 3 }
            funcdef void F(int);
            void f(int &out a, const string &in s = "x") { a = s.length() > 1 ? 1 : 2; }
            int g() { int[] v = {1, 2}; for (uint i = 0; i < v.length(); i++) { if (v[i] is null) break; } return v[0] >> 1; }
            void h() { array<int>@ a = array<int>(3); Foo @b; C c(1); switch (a.length()) { case 1: case 2: break; default: return; } }
        "#;
        let d = parse(src).unwrap();
        assert_eq!(d.len(), 8);
        assert!(matches!(&d[1], Decl::Var(v) if v.ty.args.len() == 1 && matches!(v.vars[0].1, VarInit::Args(_))));
        assert!(matches!(&d[2], Decl::Class(c) if c.methods.len() == 3 && c.fields.len() == 1 && c.props.len() == 1));
    }
}
