use std::fmt;

use crate::lexer::{Format, Pos};

// Methods of `float` that take no other number, as in `x.sin()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MathFn {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Exp,
    Ln,
    Log2,
    Log10,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UnaryOp {
    Neg,
    Not,
    // `~n`, which flips every bit.
    Flip,
}

impl BinaryOp {
    // The sign of a comparison, or none for any other operation.
    pub fn comparison(&self) -> Option<&'static str> {
        match self {
            BinaryOp::Eq => Some("=="),
            BinaryOp::Ne => Some("!="),
            BinaryOp::Lt => Some("<"),
            BinaryOp::Le => Some("<="),
            BinaryOp::Gt => Some(">"),
            BinaryOp::Ge => Some(">="),
            _ => None,
        }
    }

    // Whether it works on the bits of ints.
    pub fn is_bitwise(&self) -> bool {
        matches!(
            self,
            BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::Shl | BinaryOp::Shr
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LogicalOp {
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Char(char),
    Var(String),
    // `f(x)`, or a call of any expression that gives a function, as in
    // `fs[0](x)` or `(p.f)(x)`. It is located at the name of `f`, and
    // otherwise at `(`.
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    // `a - b + c` is one node with `rest` holding `- b` and `+ c`, evaluated
    // left to right. Nesting each operator in the left operand instead would
    // make the tree as deep as the chain is long.
    Binary {
        left: Box<Expr>,
        rest: Vec<(BinaryOp, Pos, Expr)>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Logical {
        left: Box<Expr>,
        rest: Vec<(LogicalOp, Pos, Expr)>,
    },
    Array(Vec<Expr>),
    // `"a{x}b"` as the parts `"a"`, `x` and `"b"`, each written as `print`
    // writes it.
    Interp(Vec<Expr>),
    // `x:8.2` in `"{x:8.2}"`. The expression is at the colon.
    Formatted {
        value: Box<Expr>,
        format: Format,
    },
    // `["a": 1, "b": 2]`, or `[:]` without entries.
    Map(Vec<(Expr, Expr)>),
    // `start..end`, or `start..=end` with `inclusive`.
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
        inclusive: bool,
    },
    // `(a, b)`, or `(a,)` with one item.
    Tuple(Vec<Expr>),
    // `|x: int| x + n`, or `|x: int| -> int { x + n }` with the type of its
    // value declared, in which case the body is a block.
    Closure {
        params: Vec<Param>,
        ret: Option<Type>,
        body: Box<Expr>,
    },
    // `&a[i]` or `&mut a[i]`. Only a variable, its fields and elements can be
    // borrowed.
    Ref {
        target: Box<Expr>,
        mutable: bool,
    },
    Deref(Box<Expr>),
    // `e?`, located at the `?`.
    Try(Box<Expr>),
    // `Point { x: 1, y: 2 }`, located at the struct name. Each field keeps
    // the position of its name. `Point { x: 1, ..p }` takes the other
    // fields from `base`.
    Struct {
        name: String,
        fields: Vec<(String, Pos, Expr)>,
        base: Option<Box<Expr>>,
    },
    // `a[i].x` is one node, for the same reason as `Binary`. Each step keeps
    // the position of its `[` or of the field name.
    Access {
        target: Box<Expr>,
        path: Vec<(Pos, Access)>,
    },
    Block(Block),
    If {
        cond: Box<Expr>,
        then_branch: Block,
        else_branch: Option<Box<Expr>>,
    },
    // `if let pattern = value && ... { ... } else ...`, whose first branch
    // runs when every condition holds. At least one of them has `let`.
    IfLet {
        conditions: Vec<Condition>,
        then_branch: Block,
        else_branch: Option<Box<Expr>>,
    },
    While {
        cond: Box<Expr>,
        body: Block,
    },
    // `while let pattern = value && ... { ... }`, which runs the body as
    // long as every condition holds.
    WhileLet {
        conditions: Vec<Condition>,
        body: Block,
    },
    // `loop { ... }`, which runs the body until `break` and has its value.
    Loop(Block),
    For {
        var: String,
        var_pos: Pos,
        iter: Box<Expr>,
        body: Block,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<Arm>,
    },
    // `x = v`, `a[i].f += v` or `*r = v`, of type `()`. The expression is at
    // the variable.
    Assign {
        name: String,
        // `*r = v` writes through the reference in `r`.
        deref: bool,
        path: Vec<(Pos, Access)>,
        // The operator of a compound assignment such as `x += 1`.
        op: Option<(BinaryOp, Pos)>,
        value: Box<Expr>,
    },
    // `(a, b[i]) = v`, which finds the whole value first and then assigns its
    // parts from left to right.
    AssignParts {
        target: Target,
        value: Box<Expr>,
    },
    // `*f(a) = v`, `*p.x() += v` or `f(a).x[i] = v`, which writes through
    // the reference that a call returns. The expression is at the call.
    AssignThrough {
        call: Box<Expr>,
        // The fields and indexes after the call, without `*` before it.
        path: Vec<(Pos, Access)>,
        op: Option<(BinaryOp, Pos)>,
        value: Box<Expr>,
    },
    Return(Option<Box<Expr>>),
    Break(Option<Box<Expr>>),
    Continue,
}

impl ExprKind {
    pub fn at(self, pos: Pos) -> Expr {
        Expr { kind: self, pos }
    }
}

// Whether `name` is written anywhere in the expression, even where another
// variable takes it.
impl Expr {
    pub fn mentions(&self, name: &str) -> bool {
        let any = |exprs: &[Expr]| exprs.iter().any(|e| e.mentions(name));
        match &self.kind {
            ExprKind::Int(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Char(_)
            | ExprKind::Float(_)
            | ExprKind::Return(None)
            | ExprKind::Break(None)
            | ExprKind::Continue => false,
            ExprKind::Var(var) => var == name,
            ExprKind::Call { callee, args } => callee.mentions(name) || any(args),
            ExprKind::Binary { left, rest } => {
                left.mentions(name) || rest.iter().any(|(_, _, e)| e.mentions(name))
            }
            ExprKind::Logical { left, rest } => {
                left.mentions(name) || rest.iter().any(|(_, _, e)| e.mentions(name))
            }
            ExprKind::Unary { operand, .. }
            | ExprKind::Ref {
                target: operand, ..
            }
            | ExprKind::Deref(operand)
            | ExprKind::Formatted { value: operand, .. }
            | ExprKind::Try(operand)
            | ExprKind::Return(Some(operand))
            | ExprKind::Break(Some(operand))
            | ExprKind::Closure { body: operand, .. } => operand.mentions(name),
            ExprKind::Array(items) | ExprKind::Tuple(items) | ExprKind::Interp(items) => any(items),
            ExprKind::Map(entries) => {
                (entries.iter()).any(|(k, v)| k.mentions(name) || v.mentions(name))
            }
            ExprKind::Struct { fields, base, .. } => {
                fields.iter().any(|(_, _, e)| e.mentions(name))
                    || base.as_ref().is_some_and(|base| base.mentions(name))
            }
            ExprKind::Access { target, path } => {
                target.mentions(name) || path.iter().any(|(_, step)| step.mentions(name))
            }
            ExprKind::Block(block) | ExprKind::Loop(block) => block.mentions(name),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                cond.mentions(name)
                    || then_branch.mentions(name)
                    || else_branch.as_ref().is_some_and(|e| e.mentions(name))
            }
            ExprKind::IfLet {
                conditions,
                then_branch,
                else_branch,
            } => {
                conditions.iter().any(|c| c.mentions(name))
                    || then_branch.mentions(name)
                    || else_branch.as_ref().is_some_and(|e| e.mentions(name))
            }
            ExprKind::While { cond, body } => cond.mentions(name) || body.mentions(name),
            ExprKind::WhileLet { conditions, body } => {
                conditions.iter().any(|c| c.mentions(name)) || body.mentions(name)
            }
            ExprKind::For { iter, body, .. } => iter.mentions(name) || body.mentions(name),
            ExprKind::Range { start, end, .. } => start.mentions(name) || end.mentions(name),
            ExprKind::Match { scrutinee, arms } => {
                scrutinee.mentions(name)
                    || arms.iter().any(|arm| {
                        arm.guard.as_ref().is_some_and(|guard| guard.mentions(name))
                            || arm.body.mentions(name)
                    })
            }
            ExprKind::Assign {
                name: target,
                path,
                value,
                ..
            } => {
                target == name
                    || path.iter().any(|(_, step)| step.mentions(name))
                    || value.mentions(name)
            }
            ExprKind::AssignParts { target, value } => {
                target.mentions(name) || value.mentions(name)
            }
            ExprKind::AssignThrough {
                call, path, value, ..
            } => {
                call.mentions(name)
                    || path.iter().any(|(_, step)| step.mentions(name))
                    || value.mentions(name)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arm {
    pub pattern: Pattern,
    // The condition after `if`, which the arm needs besides the pattern.
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub kind: PatternKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatternKind {
    // `_`, which matches anything.
    Wildcard,
    // A name, which holds the value in a variable that `mut` lets the
    // program change. It matches anything, or with `name @ pattern` what
    // the pattern does.
    Bind {
        name: String,
        mutable: bool,
        subpattern: Option<Box<Pattern>>,
    },
    Int(i64),
    // `a..=b`, `a..b`, `a..`, `..=b` or `..b`, by the least and the greatest
    // of the ints that it matches.
    Range(i64, i64),
    // The name of a constant, which matches its value.
    Const(Box<Expr>),
    // `'a'..='z'` and such, by the first and the last of its characters.
    CharRange(char, char),
    // A range with a constant at one of its ends, or at both, whose values are
    // known only when the program runs, or with ends of different types, which
    // is an error.
    ConstRange {
        start: Option<Box<Expr>>,
        end: Option<Box<Expr>>,
        inclusive: bool,
    },
    Bool(bool),
    Str(String),
    Char(char),
    // `Shape::Rect(w, _)`, with the qualified name of the variant.
    Variant {
        name: String,
        fields: Vec<Pattern>,
    },
    // `P { x, y: 0, .. }`, with the patterns of the fields given and whether
    // `..` leaves out the others. `x` alone is `x: x`.
    Struct {
        name: String,
        fields: Vec<(String, Pos, Pattern)>,
        rest: bool,
    },
    // `(a, _)`, or `(a,)` with one item.
    Tuple(Vec<Pattern>),
    // `a | b`, which matches what any of the alternatives does.
    Or(Vec<Pattern>),
}

// Where a part of the value goes in `(a, _) = v`.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    // `_`, which leaves the part out.
    Skip,
    // The assignment of the variable `PART`, which stands for the part, to a
    // place. The variable is where the part is in the program.
    Place(Box<Expr>),
    Tuple(Vec<Target>),
}

// No program can use this name.
pub const PART: &str = "(part)";

impl Target {
    fn mentions(&self, name: &str) -> bool {
        match self {
            Target::Skip => false,
            Target::Place(assignment) => assignment.mentions(name),
            Target::Tuple(items) => items.iter().any(|item| item.mentions(name)),
        }
    }
}

// What gives the item `i` of `count` in `value`: an item of `(b, a)`, or all
// of another expression.
pub fn part_of(value: &Expr, i: usize, count: usize) -> &Expr {
    match &value.kind {
        ExprKind::Tuple(items) if items.len() == count => &items[i],
        _ => value,
    }
}

// A part of `a && let pattern = value && b` after `if` or `while`.
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Expr(Expr),
    // It holds when the value matches the pattern, whose variables the next
    // conditions see too.
    Let(Pattern, Expr),
}

impl Condition {
    fn mentions(&self, name: &str) -> bool {
        match self {
            Condition::Expr(value) | Condition::Let(_, value) => value.mentions(name),
        }
    }
}

// One step of `a[i][j..].x`.
#[derive(Debug, Clone, PartialEq)]
pub enum Access {
    Index(Expr),
    // `a[start..end]`, where either bound may be left out.
    Slice {
        start: Option<Expr>,
        end: Option<Expr>,
    },
    Field(String),
    // `a.f(x)`, located at the method name.
    Method {
        name: String,
        args: Vec<Expr>,
    },
}

impl Access {
    pub fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let (first, second) = match self {
            Access::Index(index) => (Some(index), None),
            Access::Slice { start, end } => (start.as_ref(), end.as_ref()),
            Access::Field(_) | Access::Method { .. } => (None, None),
        };
        first.into_iter().chain(second)
    }

    fn mentions(&self, name: &str) -> bool {
        match self {
            Access::Method { args, .. } => args.iter().any(|e| e.mentions(name)),
            _ => self.exprs().any(|e| e.mentions(name)),
        }
    }
}

// The built-in type of maps, which no declaration can take the name of.
pub const MAP: &str = "Map";

// The built-in types with names, which no declaration can take.
pub const BUILTIN_TYPES: [&str; 7] = ["int", "float", "bool", "str", "char", "Range", MAP];

// The traits that no declaration gives, which work for the types that can be
// compared.
pub fn is_builtin_trait(name: &str) -> bool {
    name == "Eq" || name == "Ord"
}

// Stands for the name of a type in the names of the methods of arrays, as in
// `[]::show`. A program cannot write it.
pub const ARRAY: &str = "[]";

// A change through a method would go to the value it returns and be lost.
pub fn has_method(path: &[(Pos, Access)]) -> bool {
    path.iter()
        .any(|(_, step)| matches!(step, Access::Method { .. }))
}

// A call of a function, as in `f(a)`, or of a method, as in `p.x()`.
pub fn is_call(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Call { .. } => true,
        ExprKind::Access { path, .. } => {
            matches!(path.last(), Some((_, Access::Method { .. })))
        }
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub expr: Option<Box<Expr>>,
}

impl Block {
    pub fn mentions(&self, name: &str) -> bool {
        self.stmts.iter().any(|s| s.mentions(name))
            || self.expr.as_ref().is_some_and(|e| e.mentions(name))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Int,
    Float,
    Bool,
    Str,
    Char,
    // `start..end` or `start..=end` of ints.
    Range,
    Unit,
    // The type of `return`, `break` and `continue`; programs cannot write it.
    // It also stands for a part of a type that is not known yet, as the
    // element of `[]` or `T` in `Option::None`, and fits any type there.
    Never,
    // The type of an expression that failed to check. It fits any type,
    // so one mistake is reported once.
    Error,
    Array(Box<Type>),
    // `Map<str, int>`, from keys to values, which keeps the keys in order.
    Map(Box<Type>, Box<Type>),
    // `(int, str)`, or `(int,)` with one part.
    Tuple(Vec<Type>),
    // `fn mut(int) -> int` for a closure that changes its copies of the
    // variables it captures. A function that does not fits there too.
    Fn {
        params: Vec<Type>,
        ret: Box<Type>,
        mutable: bool,
    },
    // A struct or an enum, with its type arguments, as in `Pair<int, str>`.
    Named(String, Vec<Type>),
    // A type parameter, such as `T` in `fn first<T>(a: [T]) -> T`, with its
    // bounds, as in `T: Shape + Eq`. In a trait `Self` is one too, bound by
    // the trait.
    Param {
        name: String,
        bounds: Vec<Bound>,
    },
    // `&T` or `&mut T`, which only a parameter can have.
    Ref {
        target: Box<Type>,
        mutable: bool,
    },
}

impl Type {
    // The name that the methods of this type are kept by, whatever its type
    // arguments are, or none if it cannot have any.
    pub fn impl_name(&self) -> Option<&str> {
        match self {
            Type::Int => Some("int"),
            Type::Float => Some("float"),
            Type::Bool => Some("bool"),
            Type::Str => Some("str"),
            Type::Char => Some("char"),
            Type::Range => Some("Range"),
            Type::Array(_) => Some(ARRAY),
            Type::Map(..) => Some(MAP),
            Type::Named(name, _) => Some(name),
            _ => None,
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Type::Int => write!(f, "int"),
            Type::Float => write!(f, "float"),
            Type::Bool => write!(f, "bool"),
            Type::Str => write!(f, "str"),
            Type::Char => write!(f, "char"),
            Type::Range => write!(f, "Range"),
            Type::Unit => write!(f, "()"),
            Type::Never => write!(f, "_"),
            Type::Error => write!(f, "{{error}}"),
            Type::Array(element) => write!(f, "[{element}]"),
            Type::Map(key, value) => write!(f, "{MAP}<{key}, {value}>"),
            Type::Tuple(parts) => {
                let parts: Vec<String> = parts.iter().map(ToString::to_string).collect();
                let comma = if parts.len() == 1 { "," } else { "" };
                write!(f, "({}{comma})", parts.join(", "))
            }
            Type::Ref {
                target,
                mutable: true,
            } => write!(f, "&mut {target}"),
            Type::Ref { target, .. } => write!(f, "&{target}"),
            Type::Fn {
                params,
                ret,
                mutable,
            } => {
                write!(f, "{}(", if *mutable { "fn mut" } else { "fn" })?;
                for (i, param) in params.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{param}")?;
                }
                write!(f, ")")?;
                if **ret != Type::Unit {
                    write!(f, " -> {ret}")?;
                }
                Ok(())
            }
            Type::Named(name, args) if args.is_empty() => write!(f, "{name}"),
            Type::Named(name, args) => {
                let args: Vec<String> = args.iter().map(ToString::to_string).collect();
                write!(f, "{name}<{}>", args.join(", "))
            }
            Type::Param { name, .. } => write!(f, "{name}"),
        }
    }
}

// What the values of a type parameter can do: `Eq` values can be compared
// with `==` and `!=`, and `Ord` values also with `<`, `<=`, `>` and `>=`.
// Those of a declared trait have its methods.
#[derive(Debug, Clone, PartialEq)]
pub enum Bound {
    Eq,
    Ord,
    Trait(String),
}

impl fmt::Display for Bound {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Bound::Eq => write!(f, "Eq"),
            Bound::Ord => write!(f, "Ord"),
            Bound::Trait(name) => write!(f, "{name}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub mutable: bool,
    pub ty: Type,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    pub name: String,
    pub pos: Pos,
    pub params: Vec<Param>,
    pub ret: Type,
    pub body: Block,
}

impl FnDecl {
    pub fn ty(&self) -> Type {
        Type::Fn {
            params: self.params.iter().map(|p| p.ty.clone()).collect(),
            ret: Box::new(self.ret.clone()),
            mutable: false,
        }
    }

    // `self` is a keyword, so no other parameter can have its name.
    pub fn is_method(&self) -> bool {
        self.params.first().is_some_and(|p| p.name == "self")
    }
}

// `test "adds" { .. }`, or `test "divides" fails "division by zero" { .. }`.
#[derive(Debug, Clone, PartialEq)]
pub struct TestDecl {
    // Without parameters, and its name is any text.
    pub function: FnDecl,
    // The error that the test has to stop with, if any.
    pub fails: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    // Whether other files see it.
    pub is_pub: bool,
    pub ty: Type,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDecl {
    pub name: String,
    pub pos: Pos,
    pub type_params: Vec<(String, Vec<Bound>)>,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    pub name: String,
    pub pos: Pos,
    pub type_params: Vec<(String, Vec<Bound>)>,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub name: String,
    pub pos: Pos,
    pub fields: Vec<Type>,
    // The names of the fields, as in `Rect { w: int, h: int }`, or none, as
    // in `Circle(int)`.
    pub names: Vec<(String, Pos)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImplDecl {
    // The trait in `impl Shape for Rect`.
    pub of: Option<String>,
    // The `impl_name` of `ty`.
    pub name: String,
    pub pos: Pos,
    // The type with its type arguments, as `Stack<T>`.
    pub ty: Type,
    // Both methods, which have `self` as their first parameter, and other
    // functions.
    pub methods: Vec<FnDecl>,
    // The names of the methods that other files do not see.
    pub private: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraitDecl {
    pub name: String,
    pub pos: Pos,
    // What a type must satisfy to implement the trait, as `Ord` in
    // `trait Shape: Ord`.
    pub needs: Vec<Bound>,
    pub methods: Vec<Signature>,
}

// A method of a trait, whose type has `Self` as a type parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub name: String,
    pub pos: Pos,
    pub ty: Type,
    // The body in the trait, as a function whose `self` is of any type that
    // implements it. An `impl` can leave such a method out.
    pub default: Option<FnDecl>,
}

// The name of a function in `impl Point`, such as `Point::len`, which it is
// called by as `Point::len(p)`, or of a variant, such as `Shape::Circle`.
// Only these names contain `::`.
pub fn qualified_name(ty: &str, name: &str) -> String {
    format!("{ty}::{name}")
}

// `text` with the names of declarations as the program writes them, without
// what the parser adds to `helper#1` in a block and to `Point#2@geo` in the
// module `geo`, or `Point#2@shapes/circle` in `shapes::circle`. If two types
// in it would look the same, one of a module becomes `geo::Point`.
pub fn written(text: &str) -> String {
    let parts = name_parts(text);
    let mut written = String::new();
    for (word, own) in &parts {
        let alike = |(other, id): &(&str, &str)| other == word && !id.is_empty() && id != own;
        if let Some((_, module)) = own.split_once('@')
            && parts.iter().any(alike)
        {
            written += &qualified_name(&module.replace('/', "::"), "");
        }
        written += word;
    }
    written
}

// Splits `text` into words and what is between them, each word with what
// the parser added to it, as `#1`.
fn name_parts(text: &str) -> Vec<(&str, &str)> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let end = rest
            .find(|c| is_word(c) != is_word(first))
            .unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        let digits = after.strip_prefix('#').map_or(0, |id| {
            id.find(|c: char| !c.is_ascii_digit()).unwrap_or(id.len())
        });
        let mut len = 0;
        if is_word(first) && digits > 0 {
            len = 1 + digits;
            if let Some(module) = after[len..].strip_prefix('@') {
                let end = module.find(|c| !is_word(c) && c != '/');
                len += 1 + end.unwrap_or(module.len());
            }
        }
        let (own, after) = after.split_at(len);
        parts.push((word, own));
        rest = after;
    }
    parts
}

// The number in a name such as `helper#1` or `P#2::new`.
pub fn name_id(name: &str) -> Option<usize> {
    let (_, id) = name.split_once('#')?;
    let end = id.find(|c: char| !c.is_ascii_digit()).unwrap_or(id.len());
    id[..end].parse().ok()
}

// `const WIDTH: int = 80;`
#[derive(Debug, Clone, PartialEq)]
pub struct ConstDecl {
    pub name: String,
    pub pos: Pos,
    pub ty: Type,
    pub value: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Let {
        name: String,
        mutable: bool,
        ty: Option<Type>,
        value: Expr,
        pos: Pos,
    },
    // `let (a, P { x, .. }) = t;`, with a pattern that has to match any value
    // of its type, or `let Some(n) = x else { return; };`, with a block that
    // runs if it does not and never gets to the statements after it. The
    // block is located at `else`.
    LetPattern {
        pattern: Pattern,
        ty: Option<Type>,
        value: Expr,
        else_branch: Option<Expr>,
    },
    Const(ConstDecl),
    Fn(FnDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Impl(ImplDecl),
    Trait(TraitDecl),
    Test(TestDecl),
    Expr(Expr),
}

impl Stmt {
    // A function cannot see the variables around it, so its body does not
    // mention them.
    pub fn mentions(&self, name: &str) -> bool {
        match self {
            Stmt::Let { value, .. } => value.mentions(name),
            Stmt::LetPattern {
                value, else_branch, ..
            } => value.mentions(name) || else_branch.as_ref().is_some_and(|e| e.mentions(name)),
            Stmt::Expr(expr) => expr.mentions(name),
            Stmt::Const(_)
            | Stmt::Fn(_)
            | Stmt::Struct(_)
            | Stmt::Enum(_)
            | Stmt::Impl(_)
            | Stmt::Trait(_)
            | Stmt::Test(_) => false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Program {
    pub stmts: Vec<Stmt>,
    pub expr: Option<Expr>,
    // Each named type written in a program, such as `Point` in `[Point]`,
    // and each map type, so that the checker can report an unknown one, one
    // with the wrong number of type arguments, or a map with keys that
    // cannot be ordered, where it is written.
    pub type_names: Vec<(Type, Pos)>,
    // Likewise each trait named in a bound or in `impl Shape for Rect`.
    pub trait_names: Vec<(String, Pos)>,
}

impl Program {
    pub fn constants(&self) -> Vec<&ConstDecl> {
        let constants = self.stmts.iter().filter_map(|stmt| match stmt {
            Stmt::Const(decl) => Some(decl),
            _ => None,
        });
        constants.collect()
    }

    // The functions and methods declared in the program, with the names
    // they are called by.
    pub fn functions(&self) -> Vec<(String, &FnDecl)> {
        let mut functions = Vec::new();
        for stmt in &self.stmts {
            match stmt {
                Stmt::Fn(decl) => functions.push((decl.name.clone(), decl)),
                Stmt::Impl(decl) => functions.extend(
                    decl.methods
                        .iter()
                        .map(|method| (qualified_name(&decl.name, &method.name), method)),
                ),
                _ => {}
            }
        }
        functions
    }

    pub fn tests(&self) -> impl Iterator<Item = &TestDecl> {
        self.stmts.iter().filter_map(|stmt| match stmt {
            Stmt::Test(decl) => Some(decl),
            _ => None,
        })
    }

    // The methods with a body in a trait, as `Shape::describe`.
    pub fn defaults(&self) -> Vec<(String, &FnDecl)> {
        let mut defaults = Vec::new();
        for stmt in &self.stmts {
            if let Stmt::Trait(decl) = stmt {
                defaults.extend(decl.methods.iter().filter_map(|method| {
                    let default = method.default.as_ref()?;
                    Some((qualified_name(&decl.name, &method.name), default))
                }));
            }
        }
        defaults
    }
}
