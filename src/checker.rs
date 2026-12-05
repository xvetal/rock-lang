use std::collections::HashMap;
use std::fmt;

use crate::ast::{
    Access, Arm, BinaryOp, Block, Expr, ExprKind, FnDecl, Iterable, Pattern, PatternKind, Program,
    Stmt, Type, UnaryOp, qualified_name,
};
use crate::coverage::{Cases, Pat, Search, Witness};
use crate::lexer::Pos;

#[derive(Debug, Clone, PartialEq)]
pub struct CheckError {
    pub kind: CheckErrorKind,
    pub pos: Pos,
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.pos, self.kind)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CheckErrorKind {
    UndefinedVariable(String),
    UndefinedFunction(String),
    AssignToImmutable(String),
    DuplicateFunction(String),
    Mismatch {
        expected: Type,
        found: Type,
    },
    NotAFunction(Type),
    ArgumentCount {
        name: String,
        expected: usize,
        found: usize,
    },
    CannotCompare(Type),
    EmptyArray,
    NotIndexable(Type),
    NotSliceable(Type),
    AssignToSlice,
    NotIterable(Type),
    UnknownType(String),
    BuiltinType(String),
    DuplicateType(String),
    DuplicateField(String),
    DuplicateVariant(String),
    RecursiveType(String),
    MissingField {
        field: String,
        name: String,
    },
    UnknownField {
        field: String,
        name: String,
    },
    NoFields(Type),
    UnknownMethod {
        method: String,
        name: String,
    },
    UnknownFunction {
        function: String,
        name: String,
    },
    UnknownVariant {
        variant: String,
        name: String,
    },
    NotAStruct(String),
    NotAVariant(String),
    PatternFields {
        name: String,
        expected: usize,
        found: usize,
    },
    // The values that no arm matches, or none if only `_` could show them.
    NotExhaustive(Vec<String>),
    NotInEveryAlternative(String),
    NoMethods(Type),
    RefAsValue,
    BorrowValue,
    BorrowImmutable(String),
    NotARef(Type),
    ChangeBehindRef(String),
    UseBorrowed(String),
    AssignBorrowed(String),
    ReassignRef(String),
    // `mutable` tells how `name` is borrowed a second time, `earlier` how it
    // was borrowed before in the same call.
    BorrowConflict {
        name: String,
        mutable: bool,
        earlier: bool,
    },
}

impl CheckErrorKind {
    fn at(self, pos: Pos) -> CheckError {
        CheckError { kind: self, pos }
    }
}

impl fmt::Display for CheckErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            CheckErrorKind::UndefinedVariable(name) => write!(f, "undefined variable: {name}"),
            CheckErrorKind::UndefinedFunction(name) => write!(f, "undefined function: {name}"),
            CheckErrorKind::AssignToImmutable(name) => {
                write!(f, "cannot assign to immutable variable: {name}")
            }
            CheckErrorKind::DuplicateFunction(name) => write!(f, "duplicate function: {name}"),
            CheckErrorKind::Mismatch { expected, found } => {
                write!(f, "expected {expected}, found {found}")
            }
            CheckErrorKind::NotAFunction(found) => write!(f, "expected function, found {found}"),
            CheckErrorKind::ArgumentCount {
                name,
                expected,
                found,
            } => {
                let s = if *expected == 1 { "" } else { "s" };
                write!(f, "{name} expects {expected} argument{s}, got {found}")
            }
            CheckErrorKind::CannotCompare(ty) => write!(f, "cannot compare values of type {ty}"),
            CheckErrorKind::EmptyArray => write!(f, "cannot infer the type of an empty array"),
            CheckErrorKind::NotIndexable(ty) => write!(f, "cannot index a value of type {ty}"),
            CheckErrorKind::NotSliceable(ty) => write!(f, "cannot slice a value of type {ty}"),
            CheckErrorKind::AssignToSlice => write!(f, "cannot assign to a slice"),
            CheckErrorKind::NotIterable(ty) => {
                write!(f, "cannot iterate over a value of type {ty}")
            }
            CheckErrorKind::UnknownType(name) => write!(f, "unknown type: {name}"),
            CheckErrorKind::BuiltinType(name) => write!(f, "{name} is a built-in type"),
            CheckErrorKind::DuplicateType(name) => write!(f, "duplicate type: {name}"),
            CheckErrorKind::DuplicateField(field) => write!(f, "duplicate field: {field}"),
            CheckErrorKind::DuplicateVariant(variant) => {
                write!(f, "duplicate variant: {variant}")
            }
            CheckErrorKind::RecursiveType(name) => write!(f, "recursive type: {name}"),
            CheckErrorKind::MissingField { field, name } => {
                write!(f, "missing field {field} in {name}")
            }
            CheckErrorKind::UnknownField { field, name } => {
                write!(f, "unknown field {field} in {name}")
            }
            CheckErrorKind::NoFields(ty) => write!(f, "{ty} has no fields"),
            CheckErrorKind::UnknownMethod { method, name } => {
                write!(f, "no method {method} on {name}")
            }
            CheckErrorKind::UnknownFunction { function, name } => {
                write!(f, "no function {function} on {name}")
            }
            CheckErrorKind::UnknownVariant { variant, name } => {
                write!(f, "no variant or function {variant} on {name}")
            }
            CheckErrorKind::NotAStruct(name) => write!(f, "{name} is not a struct"),
            CheckErrorKind::NotAVariant(name) => write!(f, "{name} is not a variant"),
            CheckErrorKind::PatternFields {
                name,
                expected,
                found,
            } => {
                let s = if *expected == 1 { "" } else { "s" };
                write!(
                    f,
                    "{name} has {expected} field{s}, but the pattern has {found}"
                )
            }
            CheckErrorKind::NotExhaustive(missing) => match missing.as_slice() {
                [] => write!(f, "match is not exhaustive: add a _ arm"),
                [case] => write!(f, "match is not exhaustive: {case} is not covered"),
                [first, second, third, rest @ ..] if !rest.is_empty() => {
                    let more = rest.len();
                    write!(
                        f,
                        "match is not exhaustive: {first}, {second}, {third} and {more} more are not covered"
                    )
                }
                _ => {
                    let cases = missing.join(", ");
                    write!(f, "match is not exhaustive: {cases} are not covered")
                }
            },
            CheckErrorKind::NotInEveryAlternative(name) => {
                write!(f, "{name} is not bound in every alternative")
            }
            CheckErrorKind::NoMethods(ty) => write!(f, "{ty} has no methods"),
            CheckErrorKind::RefAsValue => {
                write!(
                    f,
                    "a reference can only be passed as an argument or taken with & in a let"
                )
            }
            CheckErrorKind::BorrowValue => {
                write!(f, "can only borrow a variable or an element of one")
            }
            CheckErrorKind::BorrowImmutable(name) => {
                write!(f, "cannot borrow immutable variable as mutable: {name}")
            }
            CheckErrorKind::NotARef(ty) => write!(f, "{ty} cannot be dereferenced"),
            CheckErrorKind::ChangeBehindRef(name) => {
                write!(f, "cannot change a value behind a & reference: {name}")
            }
            CheckErrorKind::UseBorrowed(name) => {
                write!(f, "cannot use {name} because it is borrowed as mutable")
            }
            CheckErrorKind::AssignBorrowed(name) => {
                write!(f, "cannot assign to {name} because it is borrowed")
            }
            CheckErrorKind::ReassignRef(name) => {
                write!(f, "cannot assign a new reference to {name}")
            }
            CheckErrorKind::BorrowConflict {
                name,
                mutable: true,
                earlier: true,
            } => write!(
                f,
                "cannot borrow {name} as mutable more than once at a time"
            ),
            CheckErrorKind::BorrowConflict { name, mutable, .. } => {
                let (now, before) = if *mutable {
                    ("mutable", "immutable")
                } else {
                    ("immutable", "mutable")
                };
                write!(
                    f,
                    "cannot borrow {name} as {now} because it is also borrowed as {before}"
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Warning {
    pub kind: WarningKind,
    pub pos: Pos,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.pos, self.kind)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WarningKind {
    UnusedVariable(String),
    UnusedMut(String),
    UnreachablePattern,
}

impl WarningKind {
    fn at(self, pos: Pos) -> Warning {
        Warning { kind: self, pos }
    }
}

impl fmt::Display for WarningKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            WarningKind::UnusedVariable(name) => write!(f, "unused variable: {name}"),
            WarningKind::UnusedMut(name) => {
                write!(f, "variable does not need to be mutable: {name}")
            }
            WarningKind::UnreachablePattern => write!(f, "unreachable pattern"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Env {
    locals: Vec<Local>,
    // Also the variants of enums, as in `Shape::Circle(1)` and `Shape::Empty`.
    functions: Vec<(String, Type)>,
    // The functions in `functions` that take `self`.
    methods: Vec<String>,
    types: Vec<TypeInfo>,
}

#[derive(Debug, Clone)]
struct TypeInfo {
    name: String,
    kind: TypeKind,
    pos: Pos,
}

#[derive(Debug, Clone)]
enum TypeKind {
    Struct(Vec<(String, Type)>),
    // Each variant with the types of its fields.
    Enum(Vec<(String, Vec<Type>)>),
}

impl TypeInfo {
    // The types of the values that a value of this type holds.
    fn parts(&self) -> Vec<&Type> {
        match &self.kind {
            TypeKind::Struct(fields) => fields.iter().map(|(_, ty)| ty).collect(),
            TypeKind::Enum(variants) => variants.iter().flat_map(|(_, fields)| fields).collect(),
        }
    }

    fn resolved(&self, types: &[TypeInfo]) -> TypeKind {
        match &self.kind {
            TypeKind::Struct(fields) => TypeKind::Struct(
                fields
                    .iter()
                    .map(|(name, ty)| (name.clone(), resolve(ty, types)))
                    .collect(),
            ),
            TypeKind::Enum(variants) => TypeKind::Enum(
                variants
                    .iter()
                    .map(|(name, fields)| {
                        let fields = fields.iter().map(|ty| resolve(ty, types)).collect();
                        (name.clone(), fields)
                    })
                    .collect(),
            ),
        }
    }

    // The type of each variant that a function makes, such as
    // `fn(int) -> Shape` for `Shape::Circle`, and of each other one, which
    // is a value, such as `Shape` for `Shape::Empty`.
    fn variants(&self) -> Vec<(String, Type)> {
        let TypeKind::Enum(variants) = &self.kind else {
            return Vec::new();
        };
        let ty = Type::Named(self.name.clone());
        variants
            .iter()
            .map(|(variant, fields)| {
                let name = qualified_name(&self.name, variant);
                if fields.is_empty() {
                    (name, ty.clone())
                } else {
                    let params = fields.clone();
                    let ret = Box::new(ty.clone());
                    (name, Type::Fn { params, ret })
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
struct Local {
    name: String,
    ty: Type,
    mutable: bool,
    assigned: bool,
    used: bool,
    pos: Pos,
    // The places that a reference made by `let r = &a` leads to: `a`, and
    // what `a` leads to if it is such a reference too.
    loans: Vec<Loan>,
    // The statement of its block after which the variable is not mentioned,
    // so its loans end, or `None` once they have.
    until: Option<usize>,
}

impl Local {
    fn new(name: &str, ty: Type, mutable: bool, pos: Pos) -> Self {
        Self {
            name: name.to_string(),
            ty,
            mutable,
            assigned: false,
            used: false,
            pos,
            loans: Vec::new(),
            until: None,
        }
    }

    fn warnings(&self) -> Vec<Warning> {
        let mut warnings = Vec::new();
        // A method cannot leave out `self`, so it is not asked to use it.
        let unused = !self.used && !self.name.starts_with('_') && self.name != "self";
        if unused {
            warnings.push(WarningKind::UnusedVariable(self.name.clone()).at(self.pos));
        }
        if self.mutable && !self.assigned {
            warnings.push(WarningKind::UnusedMut(self.name.clone()).at(self.pos));
        }
        warnings
    }
}

// What each field and method name refers to, by its position. Only the
// checker knows which struct `p` in `p.x` is.
#[derive(Debug, Default)]
pub struct Resolved {
    // The place of the field in its struct.
    pub fields: HashMap<Pos, usize>,
    pub methods: HashMap<Pos, Method>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Method {
    // The function that the method compiles to, and whether it takes
    // `&mut self`.
    User { name: String, borrow: bool },
    Len,
    Push,
    Bytes,
}

#[derive(Debug)]
pub struct Checked {
    pub env: Env,
    pub errors: Vec<CheckError>,
    pub warnings: Vec<Warning>,
    pub resolved: Resolved,
}

pub fn check(program: &Program, env: &Env) -> Checked {
    let (types, type_errors) = declare_types(program, env);
    let decls = program.functions();
    let mut functions = env.functions.clone();
    functions.extend(types[env.types.len()..].iter().flat_map(TypeInfo::variants));
    let declared = functions.len();
    functions.extend(
        decls
            .iter()
            .map(|(name, decl)| (name.clone(), resolve(&decl.ty(), &types))),
    );
    let mut methods = env.methods.clone();
    methods.extend(
        decls
            .iter()
            .filter(|(_, decl)| decl.is_method())
            .map(|(name, _)| name.clone()),
    );

    let mut checker = Checker::new(&functions, &methods, &types, env.locals.clone(), Type::Unit);
    checker.errors.extend(type_errors);
    for (i, (name, decl)) in decls.iter().enumerate() {
        let twice = decls[..i].iter().any(|(other, _)| other == name);
        // Unlike other functions, those in `impl` cannot be declared again on
        // a later line of the REPL, as a type cannot, nor take the name of a
        // variant.
        let earlier =
            name != &decl.name && functions[..declared].iter().any(|(other, _)| other == name);
        if twice || earlier {
            checker.error(CheckErrorKind::DuplicateFunction(name.clone()), decl.pos);
        }
        checker.function(decl);
    }
    checker.stmts(&program.stmts, program.expr.as_ref(), 0);
    if let Some(expr) = &program.expr {
        checker.expr(expr);
    }

    let Checker {
        mut locals,
        mut errors,
        warnings,
        resolved,
        ..
    } = checker;
    errors.sort_by_key(|e| e.pos);
    // A later line of the REPL may mention a variable again, so its loans
    // last for the rest of the session, unless another variable takes its
    // name.
    for i in 0..locals.len() {
        let shadowed = locals[i + 1..].iter().any(|l| l.name == locals[i].name);
        let live = !locals[i].loans.is_empty() && !shadowed;
        locals[i].until = live.then_some(usize::MAX);
    }
    Checked {
        env: Env {
            locals,
            functions,
            methods,
            types,
        },
        errors,
        warnings,
        resolved,
    }
}

// Adds the types declared in `program` to those in `env`. A type can be
// used before its declaration, so names in types are resolved only after
// all of them are known.
fn declare_types(program: &Program, env: &Env) -> (Vec<TypeInfo>, Vec<CheckError>) {
    let mut types = env.types.clone();
    let mut errors = Vec::new();
    for stmt in &program.stmts {
        let (name, pos, kind) = match stmt {
            Stmt::Struct(decl) => {
                for (i, field) in decl.fields.iter().enumerate() {
                    if decl.fields[..i].iter().any(|f| f.name == field.name) {
                        let kind = CheckErrorKind::DuplicateField(field.name.clone());
                        errors.push(kind.at(field.pos));
                    }
                }
                let fields = decl
                    .fields
                    .iter()
                    .map(|field| (field.name.clone(), field.ty.clone()))
                    .collect();
                (&decl.name, decl.pos, TypeKind::Struct(fields))
            }
            Stmt::Enum(decl) => {
                for (i, variant) in decl.variants.iter().enumerate() {
                    if decl.variants[..i].iter().any(|v| v.name == variant.name) {
                        let kind = CheckErrorKind::DuplicateVariant(variant.name.clone());
                        errors.push(kind.at(variant.pos));
                    }
                }
                let variants = decl
                    .variants
                    .iter()
                    .map(|variant| (variant.name.clone(), variant.fields.clone()))
                    .collect();
                (&decl.name, decl.pos, TypeKind::Enum(variants))
            }
            _ => continue,
        };
        let name = name.clone();
        if ["int", "bool", "str"].contains(&name.as_str()) {
            errors.push(CheckErrorKind::BuiltinType(name).at(pos));
        } else if types.iter().any(|s| s.name == name) {
            errors.push(CheckErrorKind::DuplicateType(name).at(pos));
        } else {
            types.push(TypeInfo { name, kind, pos });
        }
    }
    for (name, pos) in &program.type_names {
        if !types.iter().any(|s| &s.name == name) {
            errors.push(CheckErrorKind::UnknownType(name.clone()).at(*pos));
        }
    }
    let new = env.types.len();
    for i in new..types.len() {
        types[i].kind = types[i].resolved(&types);
    }
    for info in &types[new..] {
        let mut seen = Vec::new();
        let recursive = info
            .parts()
            .into_iter()
            .any(|ty| holds(ty, &info.name, &types, &mut seen));
        if recursive {
            errors.push(CheckErrorKind::RecursiveType(info.name.clone()).at(info.pos));
        }
    }
    (types, errors)
}

// An unknown type name is reported where it is written, so here it
// becomes `Error`, which fits any type.
fn resolve(ty: &Type, types: &[TypeInfo]) -> Type {
    match ty {
        Type::Named(name) if !types.iter().any(|s| &s.name == name) => Type::Error,
        Type::Array(element) => Type::Array(Box::new(resolve(element, types))),
        Type::Ref { target, mutable } => Type::Ref {
            target: Box::new(resolve(target, types)),
            mutable: *mutable,
        },
        Type::Fn { params, ret } => Type::Fn {
            params: params.iter().map(|p| resolve(p, types)).collect(),
            ret: Box::new(resolve(ret, types)),
        },
        ty => ty.clone(),
    }
}

// Whether a value of type `ty` contains a `target` value other than through
// an array. Such a value could never be built. `seen` keeps a cycle that
// does not pass through `target` from repeating forever.
fn holds(ty: &Type, target: &str, types: &[TypeInfo], seen: &mut Vec<String>) -> bool {
    let Type::Named(name) = ty else {
        return false;
    };
    if name == target {
        return true;
    }
    if seen.contains(name) {
        return false;
    }
    seen.push(name.clone());
    types.iter().find(|s| &s.name == name).is_some_and(|info| {
        info.parts()
            .into_iter()
            .any(|ty| holds(ty, target, types, seen))
    })
}

// Warnings for top-level variables, once no more code can use them.
pub fn finish(env: &Env) -> Vec<Warning> {
    env.locals.iter().flat_map(Local::warnings).collect()
}

// `r.x` and `r[0]` read through the reference in `r`.
fn auto_deref(ty: Type) -> Type {
    match ty {
        Type::Ref { target, .. } => *target,
        ty => ty,
    }
}

// A place that a reference leads to: a variable and the fields that follow
// it. The path ends at the first index, as any two indexes may be equal.
#[derive(Debug, Clone)]
struct Loan {
    // The index of the variable among the locals, as a later one may take
    // its name.
    var: usize,
    name: String,
    fields: Vec<String>,
    mutable: bool,
    pos: Pos,
}

impl Loan {
    // Two places overlap when one of them is inside the other.
    fn overlaps(&self, other: &Loan) -> bool {
        self.var == other.var && self.fields.iter().zip(&other.fields).all(|(a, b)| a == b)
    }
}

// How a place is used, to check it against the references that variables
// hold to it.
#[derive(Clone, Copy)]
enum Use {
    Read,
    Write,
    Borrow { mutable: bool },
}

// The variable that a method is called on, with its position and the path
// to the place in it, as in `a[0].f()`.
type Receiver<'a> = (&'a str, Pos, &'a [(Pos, Access)]);

// The place `target` names, if it is a variable followed only by fields and
// indexes.
fn place_of(target: &Expr) -> Option<(&str, &[(Pos, Access)])> {
    let (var, path) = match &target.kind {
        ExprKind::Access { target, path } => (&**target, &path[..]),
        _ => (target, &[][..]),
    };
    let place = path
        .iter()
        .all(|(_, step)| matches!(step, Access::Index(_) | Access::Field(_)));
    match &var.kind {
        ExprKind::Var(name) if place => Some((name, path)),
        _ => None,
    }
}

fn value_pos(expr: &Expr) -> Pos {
    match &expr.kind {
        ExprKind::Block(block) => block_value_pos(block, expr.pos),
        _ => expr.pos,
    }
}

fn block_value_pos(block: &Block, fallback: Pos) -> Pos {
    block.expr.as_deref().map_or(fallback, value_pos)
}

fn cases(types: &[TypeInfo], ty: &Type) -> Option<Cases> {
    match ty {
        Type::Bool => Some(vec![
            ("false".to_string(), Vec::new()),
            ("true".to_string(), Vec::new()),
        ]),
        Type::Named(name) => {
            let info = types.iter().find(|info| &info.name == name)?;
            let TypeKind::Enum(variants) = &info.kind else {
                return None;
            };
            let cases = variants
                .iter()
                .map(|(variant, fields)| (qualified_name(name, variant), fields.clone()));
            Some(cases.collect())
        }
        _ => None,
    }
}

fn fits(found: &Type, expected: &Type) -> bool {
    match (found, expected) {
        (Type::Array(found), Type::Array(expected)) => fits(found, expected),
        // `&mut T` can be passed where `&T` is expected, not the other way.
        (
            Type::Ref {
                target: found,
                mutable: found_mutable,
            },
            Type::Ref { target, mutable },
        ) => (*found_mutable || !mutable) && fits(found, target),
        _ => {
            found == expected
                || matches!(found, Type::Never | Type::Error)
                || *expected == Type::Error
        }
    }
}

// `[]` has the type `[!]`, which fits any array type, as `!` fits any type.
// A variable needs the element type, so it cannot take `[!]` from its value.
fn has_empty_array(ty: &Type) -> bool {
    match ty {
        Type::Array(element) => **element == Type::Never || has_empty_array(element),
        _ => false,
    }
}

// `seen` holds the types already being checked, as a type can contain
// itself through an array.
fn comparable(ty: &Type, types: &[TypeInfo], seen: &mut Vec<String>) -> bool {
    match ty {
        Type::Fn { .. } => false,
        Type::Array(element) => comparable(element, types, seen),
        Type::Named(name) if !seen.contains(name) => {
            seen.push(name.clone());
            types.iter().find(|s| &s.name == name).is_none_or(|info| {
                info.parts()
                    .into_iter()
                    .all(|ty| comparable(ty, types, seen))
            })
        }
        _ => true,
    }
}

// `print` takes an argument of any type, which a function type cannot
// express, so it is not a value and is checked on its own.
const PRINT: &str = "print";

struct Checker<'a> {
    functions: &'a [(String, Type)],
    methods: &'a [String],
    types: &'a [TypeInfo],
    locals: Vec<Local>,
    ret: Type,
    diverges: bool,
    errors: Vec<CheckError>,
    warnings: Vec<Warning>,
    resolved: Resolved,
}

impl<'a> Checker<'a> {
    fn new(
        functions: &'a [(String, Type)],
        methods: &'a [String],
        types: &'a [TypeInfo],
        locals: Vec<Local>,
        ret: Type,
    ) -> Self {
        Self {
            functions,
            methods,
            types,
            locals,
            ret,
            diverges: false,
            errors: Vec::new(),
            warnings: Vec::new(),
            resolved: Resolved::default(),
        }
    }

    fn error(&mut self, kind: CheckErrorKind, pos: Pos) -> Type {
        self.errors.push(kind.at(pos));
        Type::Error
    }

    fn expect(&mut self, expected: &Type, found: &Type, pos: Pos) {
        if !fits(found, expected) {
            let kind = CheckErrorKind::Mismatch {
                expected: expected.clone(),
                found: found.clone(),
            };
            self.error(kind, pos);
        }
    }

    fn join(&mut self, first: Type, second: Type, pos: Pos) -> Type {
        let arrays = matches!((&first, &second), (Type::Array(_), Type::Array(_)));
        if matches!(first, Type::Never | Type::Error) || arrays && fits(&first, &second) {
            return second;
        }
        self.expect(&first, &second, pos);
        first
    }

    fn function(&mut self, decl: &FnDecl) {
        let params = decl
            .params
            .iter()
            .map(|p| Local::new(&p.name, resolve(&p.ty, self.types), p.mutable, p.pos))
            .collect();
        let ret = resolve(&decl.ret, self.types);
        let mut body = Checker::new(
            self.functions,
            self.methods,
            self.types,
            params,
            ret.clone(),
        );
        let ty = body.block(&decl.body);
        body.expect(&ret, &ty, block_value_pos(&decl.body, decl.pos));
        body.end_scope(0);
        self.errors.extend(body.errors);
        self.warnings.extend(body.warnings);
        self.resolved.fields.extend(body.resolved.fields);
        self.resolved.methods.extend(body.resolved.methods);
    }

    // `expr` is the value of the block that `stmts` start, and `outer` the
    // number of locals declared outside of it. The top level of the REPL is
    // one block over all of its lines.
    fn stmts(&mut self, stmts: &[Stmt], expr: Option<&Expr>, outer: usize) {
        for (i, stmt) in stmts.iter().enumerate() {
            match stmt {
                Stmt::Let {
                    name,
                    mutable,
                    ty,
                    value,
                    pos,
                } => {
                    let found = self.value(value);
                    let ty = match ty {
                        Some(ty) => {
                            let ty = resolve(ty, self.types);
                            self.expect(&ty, &found, value_pos(value));
                            ty
                        }
                        None if has_empty_array(&found) => {
                            self.error(CheckErrorKind::EmptyArray, value_pos(value))
                        }
                        None => found,
                    };
                    let mut local = Local::new(name, ty, *mutable, *pos);
                    if matches!(local.ty, Type::Ref { .. })
                        && let ExprKind::Ref { target, mutable } = &value.kind
                        && let Some((var, path)) = place_of(target)
                    {
                        local.loans = self.lend(var, path, *mutable, value.pos);
                        let later = stmts[i + 1..].iter().rposition(|s| s.mentions(name));
                        local.until = Some(match later {
                            _ if expr.is_some_and(|e| e.mentions(name)) => usize::MAX,
                            Some(k) => i + 1 + k,
                            None => i,
                        });
                    }
                    // Nothing can mention a variable once another one in its block
                    // takes its name.
                    for local in &mut self.locals[outer..] {
                        if local.name == *name {
                            local.until = None;
                        }
                    }
                    self.locals.push(local);
                }
                Stmt::Assign {
                    name,
                    deref,
                    path,
                    op: None,
                    value,
                    pos,
                } => {
                    let found = self.value(value);
                    let ty = self.target(name, *deref, path, *pos);
                    self.expect(&ty, &found, value_pos(value));
                }
                Stmt::Assign {
                    name,
                    deref,
                    path,
                    op: Some((op, _)),
                    value,
                    pos,
                } => {
                    let ty = self.target(name, *deref, path, *pos);
                    self.compound(op, ty, *pos, value);
                }
                Stmt::Expr(expr) => {
                    self.expr(expr);
                }
                Stmt::Fn(_) | Stmt::Struct(_) | Stmt::Enum(_) | Stmt::Impl(_) => {}
            }
            for local in &mut self.locals[outer..] {
                if local.until == Some(i) {
                    local.until = None;
                }
            }
        }
    }

    // The loans of `let r = &a.x`: `a.x`, and the places `a` leads to, as
    // `r` leads there through `a`.
    fn lend(&mut self, var: &str, path: &[(Pos, Access)], mutable: bool, pos: Pos) -> Vec<Loan> {
        let Some(loan) = self.loan(var, path, mutable, pos) else {
            return Vec::new();
        };
        let mut loans = self.locals[loan.var].loans.clone();
        loans.push(loan);
        loans
    }

    fn loan(&self, name: &str, path: &[(Pos, Access)], mutable: bool, pos: Pos) -> Option<Loan> {
        let var = self.locals.iter().rposition(|local| local.name == name)?;
        let fields = path
            .iter()
            .map_while(|(_, step)| match step {
                Access::Field(field) => Some(field.clone()),
                _ => None,
            })
            .collect();
        Some(Loan {
            var,
            name: name.to_string(),
            fields,
            mutable,
            pos,
        })
    }

    // A place cannot be used in a way that a reference held to it forbids:
    // nothing but that reference uses a place behind a `&mut`, and nothing
    // changes a place behind a `&`.
    fn use_place(&mut self, name: &str, path: &[(Pos, Access)], how: Use, pos: Pos) {
        let changes = matches!(how, Use::Write | Use::Borrow { mutable: true });
        let Some(place) = self.loan(name, path, changes, pos) else {
            return;
        };
        let held = self
            .locals
            .iter()
            .filter(|local| local.until.is_some())
            .flat_map(|local| &local.loans)
            .find(|loan| (loan.mutable || changes) && loan.overlaps(&place));
        let Some(held) = held else {
            return;
        };
        let name = name.to_string();
        let kind = match how {
            Use::Read => CheckErrorKind::UseBorrowed(name),
            Use::Write => CheckErrorKind::AssignBorrowed(name),
            Use::Borrow { mutable } => CheckErrorKind::BorrowConflict {
                name,
                mutable,
                earlier: held.mutable,
            },
        };
        self.error(kind, pos);
    }

    // `let` and `=` can take a new reference, as in `let r = &a;`, though
    // not one that is already in a variable.
    fn value(&mut self, value: &Expr) -> Type {
        match value.kind {
            ExprKind::Ref { .. } => self.expr_or_ref(value),
            _ => self.expr(value),
        }
    }

    fn block(&mut self, block: &Block) -> Type {
        let outer = self.locals.len();
        self.stmts(&block.stmts, block.expr.as_deref(), outer);
        let ty = match &block.expr {
            Some(value) => self.expr(value),
            None if self.diverges => Type::Never,
            None => Type::Unit,
        };
        self.end_scope(outer);
        ty
    }

    fn end_scope(&mut self, outer: usize) {
        let ended = self.locals.split_off(outer);
        self.warnings.extend(ended.iter().flat_map(Local::warnings));
    }

    fn local(&mut self, name: &str) -> Option<&mut Local> {
        self.locals.iter_mut().rfind(|local| local.name == name)
    }

    fn lookup(&mut self, name: &str) -> Option<Type> {
        if let Some(local) = self.local(name) {
            local.used = true;
            return Some(local.ty.clone());
        }
        let (_, ty) = self.functions.iter().rfind(|(n, _)| n == name)?;
        Some(ty.clone())
    }

    // A reference can only be passed as an argument, taken by `let`, or read
    // through, as in `*r` and `r.x`, so only those places check it with
    // `expr_or_ref`.
    fn expr(&mut self, expr: &Expr) -> Type {
        match self.expr_or_ref(expr) {
            Type::Ref { .. } => self.error(CheckErrorKind::RefAsValue, value_pos(expr)),
            ty => ty,
        }
    }

    fn expr_or_ref(&mut self, expr: &Expr) -> Type {
        let pos = expr.pos;
        match &expr.kind {
            ExprKind::Int(_) => Type::Int,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Str(_) => Type::Str,
            ExprKind::Var(name) => self.variable(name, &[], pos),
            ExprKind::Call { name, args } => {
                let callee = match self.lookup(name) {
                    Some(ty) => {
                        self.use_place(name, &[], Use::Read, pos);
                        ty
                    }
                    None if name == PRINT => return self.print(args, pos),
                    None => {
                        let kind = CheckErrorKind::UndefinedFunction(name.clone());
                        self.undefined(name, kind, pos)
                    }
                };
                let ty = self.call(name, callee, args, pos);
                let loans = self.loans(args);
                self.exclusive(loans);
                ty
            }
            ExprKind::Unary { op, operand } => {
                let ty = match op {
                    UnaryOp::Neg => Type::Int,
                    UnaryOp::Not => Type::Bool,
                };
                let found = self.expr(operand);
                self.expect(&ty, &found, value_pos(operand));
                ty
            }
            ExprKind::Binary { left, rest } => {
                let mut ty = self.expr(left);
                let mut ty_pos = value_pos(left);
                for (op, pos, right) in rest {
                    ty = self.binary(op, ty, ty_pos, right, *pos);
                    ty_pos = *pos;
                }
                ty
            }
            ExprKind::Logical { left, rest } => {
                let found = self.expr(left);
                self.expect(&Type::Bool, &found, value_pos(left));
                let diverges = self.diverges;
                for (_, _, right) in rest {
                    let found = self.expr(right);
                    self.expect(&Type::Bool, &found, value_pos(right));
                }
                self.diverges = diverges;
                Type::Bool
            }
            ExprKind::Array(items) => {
                let Some((first, rest)) = items.split_first() else {
                    return Type::Array(Box::new(Type::Never));
                };
                let mut ty = self.expr(first);
                for item in rest {
                    let found = self.expr(item);
                    ty = self.join(ty, found, value_pos(item));
                }
                Type::Array(Box::new(ty))
            }
            ExprKind::Struct { name, fields } => self.struct_literal(name, fields, pos),
            ExprKind::Ref { target, mutable } => self.borrow(target, *mutable, pos),
            ExprKind::Deref(operand) => match self.expr_or_ref(operand) {
                Type::Ref { target, .. } => *target,
                ty @ (Type::Error | Type::Never) => ty,
                ty => self.error(CheckErrorKind::NotARef(ty), value_pos(operand)),
            },
            ExprKind::Access { target, path } => {
                let ty = match &target.kind {
                    ExprKind::Var(name) => self.variable(name, path, target.pos),
                    _ => self.expr_or_ref(target),
                };
                let ty = auto_deref(ty);
                let receiver = match &target.kind {
                    ExprKind::Var(name) => Some((name.as_str(), target.pos)),
                    _ => None,
                };
                self.access(ty, value_pos(target), path, receiver)
            }
            ExprKind::Block(block) => self.block(block),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let found = self.expr(cond);
                self.expect(&Type::Bool, &found, value_pos(cond));
                let diverges = self.diverges;
                let then_ty = self.block(then_branch);
                self.else_branch(then_branch, then_ty, else_branch.as_deref(), diverges, pos)
            }
            ExprKind::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
            } => {
                let ty = self.expr(value);
                let diverges = self.diverges;
                let outer = self.locals.len();
                self.pattern(pattern, &ty);
                let then_ty = self.block(then_branch);
                self.end_scope(outer);
                self.else_branch(then_branch, then_ty, else_branch.as_deref(), diverges, pos)
            }
            ExprKind::While { cond, body } => {
                let found = self.expr(cond);
                self.expect(&Type::Bool, &found, value_pos(cond));
                let diverges = self.diverges;
                let body_ty = self.block(body);
                self.expect(&Type::Unit, &body_ty, block_value_pos(body, pos));
                self.diverges = diverges;
                Type::Unit
            }
            ExprKind::WhileLet {
                pattern,
                value,
                body,
            } => {
                let ty = self.expr(value);
                let diverges = self.diverges;
                let outer = self.locals.len();
                self.pattern(pattern, &ty);
                let body_ty = self.block(body);
                self.expect(&Type::Unit, &body_ty, block_value_pos(body, pos));
                self.end_scope(outer);
                self.diverges = diverges;
                Type::Unit
            }
            ExprKind::For {
                var,
                var_pos,
                iter,
                body,
            } => {
                let ty = self.iterable(iter);
                let diverges = self.diverges;
                let outer = self.locals.len();
                self.locals.push(Local::new(var, ty, false, *var_pos));
                let body_ty = self.block(body);
                self.expect(&Type::Unit, &body_ty, block_value_pos(body, pos));
                self.end_scope(outer);
                self.diverges = diverges;
                Type::Unit
            }
            ExprKind::Return(value) => {
                let (found, pos) = match value {
                    Some(value) => (self.expr(value), value_pos(value)),
                    None => (Type::Unit, pos),
                };
                let ret = self.ret.clone();
                self.expect(&ret, &found, pos);
                self.diverges = true;
                Type::Never
            }
            ExprKind::Match { scrutinee, arms } => self.match_expr(scrutinee, arms, pos),
            ExprKind::Break | ExprKind::Continue => {
                self.diverges = true;
                Type::Never
            }
        }
    }

    // Checks what follows the first branch of `if` or `if let`, given the
    // type of that branch, and gives the type of the whole. `diverges` tells
    // whether the code before the branches never finishes.
    fn else_branch(
        &mut self,
        then_branch: &Block,
        then_ty: Type,
        else_branch: Option<&Expr>,
        diverges: bool,
        pos: Pos,
    ) -> Type {
        match else_branch {
            Some(else_branch) => {
                let then_diverges = self.diverges;
                self.diverges = diverges;
                let else_ty = self.expr(else_branch);
                self.diverges = then_diverges && self.diverges;
                self.join(then_ty, else_ty, value_pos(else_branch))
            }
            None => {
                self.expect(&Type::Unit, &then_ty, block_value_pos(then_branch, pos));
                self.diverges = diverges;
                Type::Unit
            }
        }
    }

    fn match_expr(&mut self, scrutinee: &Expr, arms: &[Arm], pos: Pos) -> Type {
        let ty = self.expr(scrutinee);
        let types = self.types;
        let mut search = Search::new(|ty: &Type| cases(types, ty));
        // A value or a pattern with an error leaves unknown which arms are
        // needed.
        let mut known = !matches!(ty, Type::Error | Type::Never);
        // What the arms without a guard match.
        let mut pats = Vec::new();
        let diverges = self.diverges;
        let mut arms_diverge = true;
        let mut result = Type::Never;
        for arm in arms {
            let outer = self.locals.len();
            let errors = self.errors.len();
            let pat = self.pattern(&arm.pattern, &ty);
            known &= self.errors.len() == errors;
            if known {
                for pos in search.unreachable(&pats, &pat, &ty, arm.pattern.pos) {
                    self.warnings.push(WarningKind::UnreachablePattern.at(pos));
                }
            }
            self.diverges = diverges;
            match &arm.guard {
                Some(guard) => {
                    let found = self.expr(guard);
                    self.expect(&Type::Bool, &found, value_pos(guard));
                }
                None => pats.push(pat),
            }
            let body = self.expr(&arm.body);
            arms_diverge &= self.diverges;
            self.end_scope(outer);
            result = self.join(result, body, value_pos(&arm.body));
        }
        self.diverges = diverges || arms_diverge;
        let missing = if known {
            search.missing(&pats, &ty)
        } else {
            Vec::new()
        };
        if !missing.is_empty() {
            let shown = match missing.as_slice() {
                [Witness::Any] => Vec::new(),
                _ => missing.iter().map(ToString::to_string).collect(),
            };
            self.error(CheckErrorKind::NotExhaustive(shown), pos);
        }
        result
    }

    // Checks `pattern` against the type of the value that it matches,
    // declares the variables that it binds and tells what it matches.
    fn pattern(&mut self, pattern: &Pattern, ty: &Type) -> Pat {
        let pos = pattern.pos;
        let found = match &pattern.kind {
            PatternKind::Wildcard => return Pat::Any,
            PatternKind::Bind(_) => {
                self.bind(pattern, ty.clone());
                return Pat::Any;
            }
            PatternKind::Variant { name, fields } => {
                return self.variant_pattern(name, fields, ty, pos);
            }
            PatternKind::Or(alternatives) => return self.alternatives(alternatives, ty),
            PatternKind::Int(_) | PatternKind::Range(..) => Type::Int,
            PatternKind::Bool(_) => Type::Bool,
            PatternKind::Str(_) => Type::Str,
        };
        self.expect(ty, &found, pos);
        match &pattern.kind {
            _ if ty != &found => Pat::NOTHING,
            PatternKind::Bool(b) => Pat::Case(usize::from(*b), Vec::new()),
            PatternKind::Int(n) => Pat::Range(*n, *n),
            PatternKind::Range(least, greatest) => Pat::Range(*least, *greatest),
            PatternKind::Str(s) => Pat::Literal(format!("{s:?}")),
            _ => unreachable!("only literals have a type of their own"),
        }
    }

    fn variant_pattern(&mut self, name: &str, fields: &[Pattern], ty: &Type, pos: Pos) -> Pat {
        let (enum_name, variant) = name
            .split_once("::")
            .expect("a variant pattern has a qualified name");
        let types = self.types;
        let variants = match types.iter().find(|s| s.name == enum_name).map(|s| &s.kind) {
            Some(TypeKind::Enum(variants)) => Ok(variants),
            Some(TypeKind::Struct(_)) => Err(CheckErrorKind::NotAVariant(name.to_string())),
            None => Err(CheckErrorKind::UnknownType(enum_name.to_string())),
        };
        let found = variants.and_then(|variants| {
            let index = variants.iter().position(|(v, _)| v == variant);
            let index = index.ok_or_else(|| CheckErrorKind::NotAVariant(name.to_string()))?;
            Ok((index, &variants[index].1))
        });
        let (index, declared) = match found {
            Ok(found) => found,
            Err(kind) => {
                self.error(kind, pos);
                for field in fields {
                    self.pattern(field, &Type::Error);
                }
                return Pat::NOTHING;
            }
        };
        if fields.len() != declared.len() {
            let kind = CheckErrorKind::PatternFields {
                name: name.to_string(),
                expected: declared.len(),
                found: fields.len(),
            };
            self.error(kind, pos);
        }
        let mut pats: Vec<Pat> = (fields.iter().enumerate())
            .map(|(i, field)| self.pattern(field, declared.get(i).unwrap_or(&Type::Error)))
            .collect();
        // With the wrong number of fields, the variant is still matched as if
        // the fields left out were `_`.
        pats.resize(declared.len(), Pat::Any);
        let expected = Type::Named(enum_name.to_string());
        self.expect(ty, &expected, pos);
        if ty == &expected {
            Pat::Case(index, pats)
        } else {
            Pat::NOTHING
        }
    }

    // Checks the alternatives of `|`, which have to bind the same names with
    // the same types. Only the variables of the first one stay declared.
    fn alternatives(&mut self, alternatives: &[Pattern], ty: &Type) -> Pat {
        let (first, others) = alternatives.split_first().expect("`|` has alternatives");
        let start = self.locals.len();
        let mut pats = vec![(self.pattern(first, ty), first.pos)];
        let end = self.locals.len();
        for alternative in others {
            pats.push((self.pattern(alternative, ty), alternative.pos));
            let bound = self.locals.split_off(end);
            let declared: Vec<(String, Type)> = (self.locals[start..].iter())
                .map(|local| (local.name.clone(), local.ty.clone()))
                .collect();
            for (name, ty) in &declared {
                match bound.iter().find(|local| &local.name == name) {
                    Some(local) => self.expect(ty, &local.ty, local.pos),
                    None => {
                        let kind = CheckErrorKind::NotInEveryAlternative(name.clone());
                        self.error(kind, alternative.pos);
                    }
                }
            }
            for local in &bound {
                if !declared.iter().any(|(name, _)| name == &local.name) {
                    let kind = CheckErrorKind::NotInEveryAlternative(local.name.clone());
                    self.error(kind, first.pos);
                }
            }
        }
        Pat::Or(pats)
    }

    fn bind(&mut self, pattern: &Pattern, ty: Type) {
        if let PatternKind::Bind(name) = &pattern.kind {
            self.locals.push(Local::new(name, ty, false, pattern.pos));
        }
    }

    fn struct_literal(&mut self, name: &str, fields: &[(String, Pos, Expr)], pos: Pos) -> Type {
        let info = self.types.iter().find(|s| s.name == name);
        let Some(TypeKind::Struct(declared)) = info.map(|info| &info.kind) else {
            let kind = match info {
                Some(_) => CheckErrorKind::NotAStruct(name.to_string()),
                None => CheckErrorKind::UnknownType(name.to_string()),
            };
            self.error(kind, pos);
            for (_, _, value) in fields {
                self.expr(value);
            }
            return Type::Error;
        };
        for (i, (field, field_pos, value)) in fields.iter().enumerate() {
            let found = self.expr(value);
            if fields[..i].iter().any(|(other, _, _)| other == field) {
                self.error(CheckErrorKind::DuplicateField(field.clone()), *field_pos);
            } else if let Some((_, ty)) = declared.iter().find(|(n, _)| n == field) {
                self.expect(ty, &found, value_pos(value));
            } else {
                let kind = CheckErrorKind::UnknownField {
                    field: field.clone(),
                    name: name.to_string(),
                };
                self.error(kind, *field_pos);
            }
        }
        for (field, _) in declared {
            if !fields.iter().any(|(given, _, _)| given == field) {
                let kind = CheckErrorKind::MissingField {
                    field: field.clone(),
                    name: name.to_string(),
                };
                self.error(kind, pos);
            }
        }
        Type::Named(name.to_string())
    }

    fn call(&mut self, name: &str, callee: Type, args: &[Expr], pos: Pos) -> Type {
        let Type::Fn { params, ret } = callee else {
            if callee != Type::Error {
                self.error(CheckErrorKind::NotAFunction(callee), pos);
            }
            self.args(args);
            return Type::Error;
        };
        if args.len() != params.len() {
            let kind = CheckErrorKind::ArgumentCount {
                name: name.to_string(),
                expected: params.len(),
                found: args.len(),
            };
            self.error(kind, pos);
            self.args(args);
            return *ret;
        }
        for (arg, param) in args.iter().zip(&params) {
            let found = self.expr_or_ref(arg);
            self.expect(param, &found, value_pos(arg));
        }
        *ret
    }

    fn args(&mut self, args: &[Expr]) {
        for arg in args {
            self.expr_or_ref(arg);
        }
    }

    // The places that the references among `args` lead to.
    fn loans(&mut self, args: &[Expr]) -> Vec<Loan> {
        let mut loans = Vec::new();
        for arg in args {
            let loan = match &arg.kind {
                ExprKind::Ref { target, mutable } => place_of(target)
                    .and_then(|(name, path)| self.loan(name, path, *mutable, arg.pos)),
                ExprKind::Var(name) => match self.local(name).map(|local| local.ty.clone()) {
                    Some(Type::Ref { mutable, .. }) => self.loan(name, &[], mutable, arg.pos),
                    _ => None,
                },
                _ => None,
            };
            loans.extend(loan);
        }
        loans
    }

    // One call cannot take a `&mut` to a place along with any other reference
    // to it.
    fn exclusive(&mut self, loans: Vec<Loan>) {
        for (i, loan) in loans.iter().enumerate() {
            let earlier = loans[..i]
                .iter()
                .find(|earlier| (earlier.mutable || loan.mutable) && earlier.overlaps(loan));
            if let Some(earlier) = earlier {
                let kind = CheckErrorKind::BorrowConflict {
                    name: loan.name.clone(),
                    mutable: loan.mutable,
                    earlier: earlier.mutable,
                };
                self.error(kind, loan.pos);
            }
        }
    }

    fn binary(
        &mut self,
        op: &BinaryOp,
        left_ty: Type,
        left_pos: Pos,
        right: &Expr,
        pos: Pos,
    ) -> Type {
        let right_ty = self.expr(right);
        if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
            let ty = self.join(left_ty, right_ty, value_pos(right));
            if !comparable(&ty, self.types, &mut Vec::new()) {
                self.error(CheckErrorKind::CannotCompare(ty), pos);
            }
            return Type::Bool;
        }
        let strings = matches!(
            op,
            BinaryOp::Add | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
        ) && (left_ty == Type::Str || right_ty == Type::Str);
        let operand = if strings { Type::Str } else { Type::Int };
        self.expect(&operand, &left_ty, left_pos);
        self.expect(&operand, &right_ty, value_pos(right));
        match op {
            BinaryOp::Add => operand,
            BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => Type::Int,
            _ => Type::Bool,
        }
    }

    // Unlike in `binary`, only the place decides whether the operands are
    // strings, so `x += "a"` with an int `x` blames the value.
    fn compound(&mut self, op: &BinaryOp, ty: Type, pos: Pos, value: &Expr) {
        let operand = match (op, ty) {
            (BinaryOp::Add, Type::Str) => Type::Str,
            (_, ty) => {
                self.expect(&Type::Int, &ty, pos);
                Type::Int
            }
        };
        let found = self.expr(value);
        self.expect(&operand, &found, value_pos(value));
    }

    // `pos` locates the value of type `ty`, so an error can point at the
    // part of `a[i][j]` that is not an array. `receiver` is the variable that
    // starts the path, which `push` and `&mut self` methods can change.
    fn access(
        &mut self,
        mut ty: Type,
        mut pos: Pos,
        path: &[(Pos, Access)],
        receiver: Option<(&str, Pos)>,
    ) -> Type {
        for (i, (step_pos, step)) in path.iter().enumerate() {
            let place = path[..i]
                .iter()
                .all(|(_, step)| matches!(step, Access::Index(_) | Access::Field(_)));
            let receiver = receiver
                .filter(|_| place)
                .map(|(name, var_pos)| (name, var_pos, &path[..i]));
            ty = match (ty, step) {
                (Type::Array(element), Access::Index(_)) => *element,
                (ty @ (Type::Str | Type::Array(_)), Access::Slice { .. }) => ty,
                (Type::Named(name), Access::Field(field)) => self.field(&name, field, *step_pos),
                (Type::Named(name), Access::Method { name: method, args }) => {
                    self.method(&name, method, args, receiver, *step_pos)
                }
                (ty @ (Type::Str | Type::Array(_)), Access::Method { name: method, args }) => {
                    self.builtin_method(ty, method, args, receiver, *step_pos)
                }
                (ty @ (Type::Error | Type::Never), _) => ty,
                (other, Access::Index(_)) => self.error(CheckErrorKind::NotIndexable(other), pos),
                (other, Access::Slice { .. }) => {
                    self.error(CheckErrorKind::NotSliceable(other), pos)
                }
                (other, Access::Field(_)) => self.error(CheckErrorKind::NoFields(other), *step_pos),
                (other, Access::Method { args, .. }) => {
                    self.args(args);
                    self.error(CheckErrorKind::NoMethods(other), *step_pos)
                }
            };
            for bound in step.exprs() {
                let found = self.expr(bound);
                self.expect(&Type::Int, &found, value_pos(bound));
            }
            pos = *step_pos;
        }
        ty
    }

    fn field(&mut self, name: &str, field: &str, pos: Pos) -> Type {
        let info = self.types.iter().find(|s| s.name == name);
        let info = info.expect("a named type is declared");
        let TypeKind::Struct(fields) = &info.kind else {
            return self.error(CheckErrorKind::NoFields(Type::Named(name.to_string())), pos);
        };
        let Some(place) = fields.iter().position(|(n, _)| n == field) else {
            let kind = CheckErrorKind::UnknownField {
                field: field.to_string(),
                name: name.to_string(),
            };
            return self.error(kind, pos);
        };
        self.resolved.fields.insert(pos, place);
        fields[place].1.clone()
    }

    // `a.push(v)` and `c.inc()`, where `inc` takes `&mut self`, borrow `a` and
    // `c` as `&mut a` and `&mut c` would, and `c.get()`, where `get` takes
    // `&self`, as `&c` would. `a.len()` and a method with `self` read it.
    fn use_receiver(&mut self, receiver: Option<Receiver>, how: Use, pos: Pos) {
        let Some((name, var_pos, path)) = receiver else {
            if let Use::Borrow { .. } = how {
                self.error(CheckErrorKind::BorrowValue, pos);
            }
            return;
        };
        if let Use::Borrow { mutable: true } = how {
            self.assign(name, var_pos, CheckErrorKind::BorrowImmutable);
        }
        if let Some(local) = self.local(name) {
            local.used = true;
        }
        self.use_place(name, path, how, var_pos);
    }

    // A variable read on its own or at the start of `a[i].x`. A method called
    // right on the place in it uses the place as its receiver instead.
    fn variable(&mut self, name: &str, path: &[(Pos, Access)], pos: Pos) -> Type {
        let Some(ty) = self.lookup(name) else {
            return self.undefined(
                name,
                CheckErrorKind::UndefinedVariable(name.to_string()),
                pos,
            );
        };
        let end = path
            .iter()
            .position(|(_, step)| !matches!(step, Access::Index(_) | Access::Field(_)))
            .unwrap_or(path.len());
        if !matches!(path.get(end), Some((_, Access::Method { .. }))) {
            self.use_place(name, &path[..end], Use::Read, pos);
        }
        ty
    }

    // A name that is not declared. `kind` is the error for a name without
    // `::`, which may be a variable or a function.
    fn undefined(&mut self, name: &str, kind: CheckErrorKind, pos: Pos) -> Type {
        let Some((ty, item)) = name.split_once("::") else {
            return self.error(kind, pos);
        };
        let (item, name) = (item.to_string(), ty.to_string());
        let kind = match self.types.iter().find(|s| s.name == ty).map(|s| &s.kind) {
            None => CheckErrorKind::UnknownType(name),
            Some(TypeKind::Struct(_)) => CheckErrorKind::UnknownFunction {
                function: item,
                name,
            },
            Some(TypeKind::Enum(_)) => CheckErrorKind::UnknownVariant {
                variant: item,
                name,
            },
        };
        self.error(kind, pos)
    }

    fn method(
        &mut self,
        name: &str,
        method: &str,
        args: &[Expr],
        receiver: Option<Receiver>,
        pos: Pos,
    ) -> Type {
        let full = qualified_name(name, method);
        let is_method = self.methods.contains(&full);
        let ty = self.functions.iter().rev().find(|(f, _)| *f == full);
        let Some((_, ty)) = ty.filter(|_| is_method) else {
            self.args(args);
            let kind = CheckErrorKind::UnknownMethod {
                method: method.to_string(),
                name: name.to_string(),
            };
            return self.error(kind, pos);
        };
        let Type::Fn { params, ret } = ty.clone() else {
            panic!("a method is a function");
        };
        let mut loans = Vec::new();
        let borrow = match params[0] {
            Type::Ref { mutable, .. } => {
                self.use_receiver(receiver, Use::Borrow { mutable }, pos);
                if let Some((name, _, path)) = receiver {
                    loans.extend(self.loan(name, path, mutable, pos));
                }
                true
            }
            _ => {
                self.use_receiver(receiver, Use::Read, pos);
                false
            }
        };
        self.resolved
            .methods
            .insert(pos, Method::User { name: full, borrow });
        let callee = Type::Fn {
            params: params[1..].to_vec(),
            ret,
        };
        let ty = self.call(method, callee, args, pos);
        loans.extend(self.loans(args));
        self.exclusive(loans);
        ty
    }

    // The methods of `str` and arrays. `receiver` is the variable that `push`
    // changes, if the array is in one.
    fn builtin_method(
        &mut self,
        ty: Type,
        method: &str,
        args: &[Expr],
        receiver: Option<Receiver>,
        pos: Pos,
    ) -> Type {
        let (resolved, params, ret) = match (&ty, method) {
            (_, "len") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Len, vec![], Type::Int)
            }
            (Type::Str, "bytes") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Bytes, vec![], Type::Array(Box::new(Type::Int)))
            }
            (Type::Array(element), "push") => {
                self.use_receiver(receiver, Use::Borrow { mutable: true }, pos);
                (Method::Push, vec![(**element).clone()], Type::Unit)
            }
            _ => {
                self.args(args);
                let kind = CheckErrorKind::UnknownMethod {
                    method: method.to_string(),
                    name: ty.to_string(),
                };
                return self.error(kind, pos);
            }
        };
        self.resolved.methods.insert(pos, resolved);
        let callee = Type::Fn {
            params,
            ret: Box::new(ret),
        };
        self.call(method, callee, args, pos)
    }

    // The type of a variable, possibly followed by indexes and fields, that is
    // about to change.
    // A slice is a new value, so a change to it would be lost.
    fn place(
        &mut self,
        name: &str,
        deref: bool,
        path: &[(Pos, Access)],
        pos: Pos,
        immutable: fn(String) -> CheckErrorKind,
    ) -> Type {
        // Only a reference can be written through, so a variable of another
        // type is not reported as immutable as well.
        if deref
            && let Some(local) = self.local(name)
            && !matches!(local.ty, Type::Ref { .. } | Type::Error)
        {
            let ty = local.ty.clone();
            return self.error(CheckErrorKind::NotARef(ty), pos);
        }
        let ty = self.assign(name, pos, immutable);
        let ty = if deref || !path.is_empty() {
            auto_deref(ty)
        } else {
            ty
        };
        let slice = path
            .iter()
            .find(|(_, step)| matches!(step, Access::Slice { .. }));
        if let Some((bracket, _)) = slice {
            self.error(CheckErrorKind::AssignToSlice, *bracket);
        }
        self.access(ty, pos, path, None)
    }

    // `name = v`, `*name = v` or `name.x = v`. A variable that holds a
    // reference cannot be given another one.
    fn target(&mut self, name: &str, deref: bool, path: &[(Pos, Access)], pos: Pos) -> Type {
        let is_ref = matches!(
            self.local(name),
            Some(Local {
                ty: Type::Ref { .. },
                ..
            })
        );
        if is_ref && !deref && path.is_empty() {
            return self.error(CheckErrorKind::ReassignRef(name.to_string()), pos);
        }
        self.use_place(name, path, Use::Write, pos);
        self.place(name, deref, path, pos, CheckErrorKind::AssignToImmutable)
    }

    // The type of a variable that is about to change. A `&mut` reference can
    // always change its place, and doing so uses it, as the caller sees the
    // change.
    fn assign(&mut self, name: &str, pos: Pos, immutable: fn(String) -> CheckErrorKind) -> Type {
        match self.local(name) {
            Some(local) => {
                local.assigned = true;
                let is_ref = matches!(local.ty, Type::Ref { .. });
                local.used |= is_ref;
                let (mutable, ty) = (local.mutable, local.ty.clone());
                if let Type::Ref { mutable: false, .. } = ty {
                    self.error(CheckErrorKind::ChangeBehindRef(name.to_string()), pos);
                } else if !mutable && !is_ref {
                    self.error(immutable(name.to_string()), pos);
                }
                ty
            }
            None => self.error(CheckErrorKind::UndefinedVariable(name.to_string()), pos),
        }
    }

    // `&a[i]` and `&mut a[i]`. Only a variable, its fields and elements can be
    // borrowed. A function is not a variable, though its name reads as one.
    fn borrow(&mut self, target: &Expr, mutable: bool, pos: Pos) -> Type {
        let place = place_of(target).filter(|(name, _)| self.local(name).is_some());
        let ty = match place {
            Some((name, path)) => {
                self.use_place(name, path, Use::Borrow { mutable }, pos);
                if mutable {
                    let kind = CheckErrorKind::BorrowImmutable;
                    let ty = self.place(name, false, path, target.pos, kind);
                    if let Some(local) = self.local(name) {
                        local.used = true;
                    }
                    ty
                } else {
                    let ty = self.lookup(name).expect("only a local is borrowed");
                    let ty = if path.is_empty() { ty } else { auto_deref(ty) };
                    self.access(ty, target.pos, path, None)
                }
            }
            None => {
                if self.expr(target) == Type::Error {
                    return Type::Error;
                }
                return self.error(CheckErrorKind::BorrowValue, value_pos(target));
            }
        };
        match ty {
            Type::Error => Type::Error,
            ty => Type::Ref {
                target: Box::new(ty),
                mutable,
            },
        }
    }

    // The type of the loop variable.
    fn iterable(&mut self, iter: &Iterable) -> Type {
        let array = match iter {
            Iterable::Range { start, end, .. } => {
                for bound in [start, end] {
                    let found = self.expr(bound);
                    self.expect(&Type::Int, &found, value_pos(bound));
                }
                return Type::Int;
            }
            Iterable::Array(array) => array,
        };
        let ty = self.expr(array);
        let pos = value_pos(array);
        if has_empty_array(&ty) {
            return self.error(CheckErrorKind::EmptyArray, pos);
        }
        match ty {
            Type::Array(element) => *element,
            ty @ (Type::Error | Type::Never) => ty,
            other => self.error(CheckErrorKind::NotIterable(other), pos),
        }
    }

    fn print(&mut self, args: &[Expr], pos: Pos) -> Type {
        if let [arg] = args {
            self.expr(arg);
        } else {
            let kind = CheckErrorKind::ArgumentCount {
                name: PRINT.to_string(),
                expected: 1,
                found: args.len(),
            };
            self.error(kind, pos);
            self.args(args);
        }
        Type::Unit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    fn parse(input: &str) -> Program {
        Parser::new(tokenize(input).unwrap()).parse().unwrap()
    }

    fn check_program(input: &str) -> Checked {
        let mut checked = check(&parse(input), &Env::default());
        checked.warnings.extend(finish(&checked.env));
        checked
    }

    fn warnings(input: &str) -> Vec<String> {
        let checked = check_program(input);
        assert_eq!(checked.errors, [], "{input}");
        checked.warnings.iter().map(|w| w.to_string()).collect()
    }

    fn errors(input: &str) -> Vec<String> {
        let checked = check_program(input);
        checked.errors.iter().map(|e| e.to_string()).collect()
    }

    fn error(input: &str) -> String {
        let [error] = errors(input).try_into().unwrap_or_else(|errors| {
            panic!("expected one error in {input}, got {errors:?}");
        });
        error
    }

    #[test]
    fn well_typed_programs() {
        for input in [
            "(1 + 2 * 3 < 7) == true",
            "let mut x = 1; x = x + 1; x",
            "if true { 1 } else { 2 }",
            "if true { print(1); }",
            "print(1) == print(2)",
            "let mut i = 0; while i < 3 { i = i + 1; if i == 2 { break; } }",
            "fn f() {} let g = f; g()",
            "fn print(x: bool) -> bool { x } print(true) && true",
            "fn twice(f: fn(int) -> int, x: int) -> int { f(f(x)) }
             fn inc(x: int) -> int { x + 1 }
             twice(inc, 1)",
            "fn even(n: int) -> bool { if n == 0 { true } else { odd(n - 1) } }
             fn odd(n: int) -> bool { if n == 0 { false } else { even(n - 1) } }",
            "let mut x = 1; { let x = true; } x = 2;",
            "fn f(n: int) -> int { let mut n = n; n = n + 1; n }",
            r#"fn greet(name: str) -> str { "hi, " + name } greet("Rock") == "hi, Rock""#,
            r#"let mut s = ""; s = s + "a"; print(s); s != "b""#,
            r#""a" < "b" && "b" >= "a""#,
            r#""abc".len() + 1"#,
            "fn len(n: int) -> int { n } len(1)",
            "let a = [[1, 2], [3]]; a[1][0] + a.len() + a[0].len()",
            "fn f(xs: [str]) -> str { xs[0] } f([\"a\"]) == \"a\"",
            "[1] == [2] && [[true]] != [[false]]",
            "fn f(n: int) -> [int] { [n, return [n]] }",
            "let mut a = [[1], [2]]; a[1][0] = a[0][0]; a",
            "let mut a: [int] = []; a = []; a = [1]; a",
            "let mut a: [[int]] = [[]]; a.push([]); a[1].push(2); a",
            "fn push(n: int) -> int { n } push(1)",
            "let a: [[str]] = [[], [\"x\"]]; a",
            "fn f(xs: [int]) -> [int] { if xs.len() == 0 { return []; } xs } f([])",
            "fn g() -> [int] { [] }",
            "let a = if true { [] } else { [1] }; a[0] + 1",
            "let a = [[1], []]; let n: int = a.len(); a == [] || n == 2",
            "fn f(mut xs: [int]) -> [int] { xs[0] = 1; xs }",
            r#"let s = "hello"; let t: str = s[1..3] + s[..1] + s[3..] + s[..]; t"#,
            "let a = [[1, 2], [3]]; let b: [[int]] = a[1..]; a[..1][0][1..][0] + b.len()",
            "let mut a = [[1, 2]]; a[0] = a[0][..1]; a.push(a[0][1..]); a",
            "[][0..0] == [1]",
            r#""ab".bytes()[1] - "a".bytes()[0] + "".bytes().len()"#,
            "fn bytes(n: int) -> int { n } bytes(1)",
            "let mut sum = 0; for i in 0..[1, 2].len() { if i == 1 { continue; } sum = sum + i; } sum",
            "fn root(n: int) -> int { for i in 0..n { if i * i >= n { return i; } } n }",
            "let i = true; for i in 0..1 { print(i + 1); } i && true",
            "let a = [[1], [2, 3]]; let mut n = 0; for row in a { for x in row { n = n + x; } } n",
            r#"let mut s = ""; for w in ["a", "b"] { s = s + w; } s"#,
            r#"for b in "ab".bytes() { print(b + 1); }"#,
            "let a: [int] = []; for _ in a {}",
            "fn first(xs: [int]) -> int { for x in xs { return x; } 0 }",
            "let mut x = 10; x += 1; x -= 2; x *= 3; x /= 4; x %= 5; x",
            r#"let mut s = "a"; s += "b" + s; s"#,
            r#"let mut a = [["a"]]; a[0][0] += "b"; let mut n = [1]; n[0] *= a.len(); n"#,
            "struct P { x: int, y: int } P { y: 1, x: 2 } == P { x: 2, y: 1 }",
            r#"let t = T { kids: [T { kids: [], name: "a" }], name: "b" }; struct T { kids: [T], name: str } t == t"#,
            "struct P { x: int } fn f(p: P) -> [P] { [p, P { x: 1 }] } f(P { x: 0 })",
            "struct E {} let e: E = E {}; if e == (E {}) { print(e); }",
            "struct A { b: B } struct B { f: fn(A) -> A } fn g(a: A) -> A { a } A { b: B { f: g } }",
            "struct P { x: int, kids: [P] } let p = P { x: 1, kids: [] };
             p.x + p.kids.len() + P { x: 2, kids: [p] }.kids[0].x",
            r#"struct S { name: str } fn f(s: S) -> str { s.name[1..] } f(S { name: "ab" })"#,
            "struct P { f: fn(int) -> int } fn g(n: int) -> int { n } let f = P { f: g }.f; f(1)",
            "struct P { x: int, a: [int] } let mut p = P { x: 1, a: [] };
             p.x = 2; p.x += 1; p.a.push(p.x); p.a[0] -= 1; p",
            r#"struct P { s: str } let mut ps = [P { s: "a" }]; ps[0].s += "b"; ps"#,
            "impl P { fn twice(self) -> P { P { x: self.add(self.x) } } }
             struct P { x: int }
             impl P { fn add(mut self, n: int) -> int { self.x += n; self.x } fn x(self) {} }
             let p = P { x: 1 }; p.twice().x + p.add(2)",
            "struct P {} impl P { fn f(self) -> int { 1 } } fn f(self_: P) -> int { self_.f() } f(P {})",
            "struct S { items: [int] } impl S { fn len(self) -> int { self.items.len() } }
             let mut s = S { items: [] }; s.items.push(1); s.len() + [s][0].items.len()",
            "struct P { x: int }
             impl P { fn new(x: int) -> P { P { x: x } } fn get(self) -> int { self.x } }
             let f = P::new; P::get(f(1)) + P::new(2).get()",
            "struct C { n: int } fn inc(c: &mut C) { c.n += 1; set(&mut c.n, c.n * 2); }
             fn set(x: &mut int, v: int) { *x = v; *x += 1; }
             fn add(v: &mut [int]) -> int { v.push(v.len()); v[0] += 1; v[1] + (*v).len() }
             let mut c = C { n: 0 }; let mut a = [1]; let f: fn(&mut C) = inc;
             inc(&mut c); f(&mut c); add(&mut a) + c.n",
            "struct C { n: int }
             impl C { fn inc(&mut self) { self.n += 1; } fn add(&mut self, k: int) -> int { self.inc(); self.n + k } }
             fn f(c: &mut C) -> int { c.inc(); c.add(1) }
             let mut cs = [C { n: 0 }]; let g: fn(&mut C, int) -> int = C::add;
             cs[0].inc(); C::inc(&mut cs[0]); f(&mut cs[0]) + g(&mut cs[0], 2)",
            "struct P { x: int, y: int } impl P { fn len2(&self) -> int { self.x * self.x } }
             fn sum(a: &[int], p: &P) -> int { a[0] + (*a).len() + p.x + p.len2() }
             fn swap(x: &mut int, y: &mut int) { let t = *x; *x = *y; *y = t; }
             fn g(a: &mut [int], p: &mut P) -> int { swap(&mut p.x, &mut p.y); sum(a, p) }
             let a = [1]; let mut b = [2]; let mut p = P { x: 1, y: 2 }; let f: fn(&[int], &P) -> int = sum;
             sum(&a, &p) + f(&a, &p) + sum(&mut b, &p) + g(&mut b, &mut p) + p.len2()",
            "struct P { x: int, y: int } impl P { fn grow(&mut self) { self.x += 1; } }
             fn f(v: &mut [P]) -> int { let r = &mut v[0]; r.grow(); let s = &r.y; let n = *s; n + v.len() }
             let mut ps = [P { x: 1, y: 2 }]; let p = &mut ps[0]; p.x += 1; p.grow();
             let mut q = P { x: 1, y: 2 }; let x = &mut q.x; let y: &int = &mut q.y; *x += *y;
             let a = &ps; let b = &ps[0]; let n = a.len() + b.x + ps.len(); n + f(&mut ps) + q.x",
            "fn area(s: &Shape) -> int { if *s == Shape::Empty { 0 } else { s.size() } }
             enum Shape { Circle(int), Rect(Size, Size), Empty }
             struct Size { n: int }
             impl Shape { fn size(self) -> int { 1 } fn unit() -> Shape { Shape::Circle(1) } }
             enum Tree { Leaf(int), Node([Tree]) }
             let make: fn(int) -> Shape = Shape::Circle; let mut s = make(2); s = Shape::Empty;
             let t = Tree::Node([Tree::Leaf(1)]); let r = Shape::Rect(Size { n: 1 }, Size { n: 2 });
             area(&s) + Shape::unit().size() + r.size() + if t == Tree::Leaf(1) { 1 } else { 0 }",
            "enum E { A, B(int, str), C(E2) } enum E2 { D } enum Never {}
             fn f(e: E) -> int { match e { E::A => 0, E::B(n, _) => n, E::C(_) => return 1 } }
             fn g(b: bool, s: str) -> str { match b { true => s, false => match s { \"a\" => \"b\", t => t } } }
             fn h(n: int) -> int { match n { -1 => 1, 0 => { 2 } m => m } }
             fn never(x: Never) -> int { match x {} }
             fn k(e: E) -> int { let n = match e { E::A => return 0, _ => 1 }; n }
             let x = 5; match x { 5 => print(1), _ => {} }
             f(E::B(1, \"a\")) + h(3) + k(E::C(E2::D)) + g(true, \"a\").len()",
            "enum E { A(int, str), B(str, int), C(bool) } enum O { S(E), N }
             fn f(o: O) -> int {
                 match o {
                     O::S(E::A(n, s) | E::B(s, n)) if s.len() > n => n + s.len(),
                     O::S(E::C(true | false)) | O::N => 0,
                     O::S(E::A(n, \"a\") | E::B(_, n)) => n,
                     O::S(_) => 1,
                 }
             }
             let n = 2; match n { 0 | 1 => 1, m if m > n => m, _ => 0 } + f(O::N)",
            "enum E { A(int), B } fn f(e: E) -> int {
                 let n = if let E::A(n) = e { n } else if let E::B = e { return 0 } else { 2 };
                 if let E::A(1 | 2) | E::B = e { print(n); }
                 n
             }
             f(E::B)",
            "enum L { C(int, [L]), N } fn sum(l: L) -> int {
                 let mut total = 0; let mut rest = l;
                 while let L::C(n, tail) = rest { total += n; rest = tail[0]; }
                 total
             }
             sum(L::N)",
        ] {
            assert_eq!(check_program(input).errors, [], "{input}");
        }
    }

    #[test]
    fn used_variables_are_not_warned() {
        for input in [
            "let mut x = 1; x = 2; x",
            "let mut i = 0; while i < 3 { i = i + 1; }",
            "fn f(mut n: int) -> int { n = n + 1; n }",
            "let x = 1; { let mut y = x; y = 2; y }",
            "fn f(g: fn()) { g() }",
            "let mut a = [1]; a[0] = 2; a",
            "let mut a = [1]; a.push(2); a",
            "let mut x = 0; x += x;",
            "let mut a = [1]; a[0] += 1; a",
        ] {
            assert_eq!(warnings(input), [] as [String; 0], "{input}");
        }
    }

    #[test]
    fn unused_mut() {
        assert_eq!(
            warnings("let mut x = 1; x"),
            ["1:9: variable does not need to be mutable: x"]
        );
        assert_eq!(
            warnings("fn f(mut n: int) -> int { n }"),
            ["1:10: variable does not need to be mutable: n"]
        );
        assert_eq!(
            warnings("let mut x = 1; let mut x = x; x = 3; x"),
            ["1:9: variable does not need to be mutable: x"]
        );
        assert_eq!(
            warnings("let mut x = 1; { let mut y = x; y }"),
            [
                "1:26: variable does not need to be mutable: y",
                "1:9: variable does not need to be mutable: x"
            ]
        );
    }

    #[test]
    fn unused_variables() {
        assert_eq!(warnings("let x = 1;"), ["1:5: unused variable: x"]);
        assert_eq!(warnings("fn f(n: int) {}"), ["1:6: unused variable: n"]);
        assert_eq!(
            warnings("let mut x = 1; x = 2;"),
            ["1:9: unused variable: x"]
        );
        assert_eq!(
            warnings("let x = 1; let x = 2; x"),
            ["1:5: unused variable: x"]
        );
        assert_eq!(
            warnings("let mut x = 1;"),
            [
                "1:9: unused variable: x",
                "1:9: variable does not need to be mutable: x"
            ]
        );
    }

    #[test]
    fn compound_assignment_is_not_a_use() {
        assert_eq!(
            warnings("let mut x = 0; x += 1;"),
            ["1:9: unused variable: x"]
        );
    }

    #[test]
    fn writing_through_a_reference_is_a_use() {
        assert_eq!(
            warnings("fn f(x: &mut int) { *x = 1; } let mut a = 0; f(&mut a);"),
            [] as [String; 0]
        );
    }

    #[test]
    fn shared_borrow_does_not_need_mut() {
        assert_eq!(
            warnings("fn f(x: &int) -> int { *x } let mut a = 1; f(&a);"),
            ["1:37: variable does not need to be mutable: a"]
        );
    }

    #[test]
    fn underscore_allows_unused_variables() {
        for input in ["let _x = 1;", "let _ = 1;", "fn f(_n: int) {}"] {
            assert_eq!(warnings(input), [] as [String; 0], "{input}");
        }
        assert_eq!(
            warnings("let mut _x = 1;"),
            ["1:9: variable does not need to be mutable: _x"]
        );
    }

    #[test]
    fn for_variable_warnings() {
        assert_eq!(warnings("for i in 0..3 {}"), ["1:5: unused variable: i"]);
        assert_eq!(warnings("for _ in 0..3 {}"), [] as [String; 0]);
        assert_eq!(
            warnings("for i in 0..3 { let x = i; }"),
            ["1:21: unused variable: x"]
        );
        assert_eq!(warnings("for x in [1] {}"), ["1:5: unused variable: x"]);
    }

    #[test]
    fn match_warnings() {
        assert_eq!(
            warnings("match 1 { _ => 1, 2 => 2 };"),
            ["1:19: unreachable pattern"]
        );
        assert_eq!(
            warnings("match true { true => 1, false => 2, _ => 3 };"),
            ["1:37: unreachable pattern"]
        );
        assert_eq!(
            warnings("enum E { A, B } match E::A { E::A => 1, E::A => 2, E::B => 3 };"),
            ["1:41: unreachable pattern"]
        );
        assert_eq!(
            warnings("match \"a\" { \"a\" => 1, \"a\" => 2, _ => 3 };"),
            ["1:23: unreachable pattern"]
        );
        assert_eq!(
            warnings("enum E { A(int) } match E::A(1) { E::A(n) => 1 };"),
            ["1:40: unused variable: n"]
        );
        assert_eq!(
            warnings("match 1 { n => n, m => 2 };"),
            ["1:19: unreachable pattern", "1:19: unused variable: m"]
        );
        // An arm with a guard may not match, so it leaves later arms needed.
        assert_eq!(
            warnings("match 1 { n if n > 0 => n, _ => 2 };"),
            [] as [&str; 0]
        );
        assert_eq!(
            warnings("match 1 { 0 | 1 | 0 => 1, 1 | 2 => 2, _ => 3 };"),
            ["1:19: unreachable pattern", "1:27: unreachable pattern"]
        );
        // Only the whole arm is reported, not the alternatives inside it.
        assert_eq!(
            warnings(
                "enum E { A(int), B } \
                 match E::B { E::A(0 | 1) => 1, E::A(1 | 2) | E::B => 2, E::A(0 | 1) => 3, _ => 4 };"
            ),
            ["1:58: unreachable pattern", "1:78: unreachable pattern"]
        );
    }

    #[test]
    fn range_match_warnings() {
        assert_eq!(
            warnings("match 1 { 0..=9 => 1, 5 => 2, _ => 3 };"),
            ["1:23: unreachable pattern"]
        );
        assert_eq!(
            warnings("match 1 { ..0 => 1, 0.. => 2, _ => 3 };"),
            ["1:31: unreachable pattern"]
        );
        assert_eq!(
            warnings("match 1 { 0..=5 | 2 | 6 => 1, _ => 2 };"),
            ["1:19: unreachable pattern"]
        );
        assert!(warnings("match 1 { 0..=5 => 1, 3..=9 => 2, _ => 3 };").is_empty());
    }

    #[test]
    fn top_level_warnings_wait_for_finish() {
        let checked = check(&parse("let mut x = 1; x"), &Env::default());
        assert_eq!(checked.warnings, []);
        assert_eq!(finish(&checked.env).len(), 1);
        let checked = check(&parse("x = 2;"), &checked.env);
        assert_eq!(checked.errors, []);
        assert_eq!(finish(&checked.env), []);
    }

    #[test]
    fn return_break_and_continue_fit_any_type() {
        for input in [
            "fn f(n: int) -> int { if n < 0 { return 0 } else { n } }",
            "fn f() -> int { return 1; }",
            "fn f() -> int { 1 + return 2; }",
            "fn f() -> int { { { return 1; } } }",
            "fn f() -> int { while true { return 1; } 0 }",
            "while true { 1 + break; }",
            "while true { let x = if true { continue } else { 1 }; }",
        ] {
            assert_eq!(check_program(input).errors, [], "{input}");
        }
    }

    #[test]
    fn undefined_variables() {
        assert_eq!(error("x"), "1:1: undefined variable: x");
        assert_eq!(error("y = 1;"), "1:1: undefined variable: y");
        assert_eq!(error("{ let a = 1; } a"), "1:16: undefined variable: a");
        assert_eq!(error("let x = x;"), "1:9: undefined variable: x");
        assert_eq!(
            error("let y = x; let x = 1; y"),
            "1:9: undefined variable: x"
        );
        assert_eq!(error("if false { y }"), "1:12: undefined variable: y");
    }

    #[test]
    fn functions_do_not_see_outer_variables() {
        assert_eq!(
            error("let base = 10; fn f(x: int) -> int { base + x } f(1)"),
            "1:38: undefined variable: base"
        );
        assert_eq!(
            error("fn f() -> int { y } { let y = 1; f() }"),
            "1:17: undefined variable: y"
        );
        assert_eq!(
            error("let count = 0; fn reset() { count = 0; }"),
            "1:29: undefined variable: count"
        );
    }

    #[test]
    fn function_name_errors() {
        assert_eq!(error("f()"), "1:1: undefined function: f");
        assert_eq!(error("fn f() {} fn f() {}"), "1:14: duplicate function: f");
        assert_eq!(error("fn f() {} f = 1;"), "1:11: undefined variable: f");
        assert_eq!(error("print(1, 2)"), "1:1: print expects 1 argument, got 2");
    }

    #[test]
    fn operand_types() {
        assert_eq!(error("1 +\n  true"), "2:3: expected int, found bool");
        assert_eq!(error("-false"), "1:2: expected int, found bool");
        assert_eq!(error("!1"), "1:2: expected bool, found int");
        assert_eq!(error("false < 1"), "1:1: expected int, found bool");
        assert_eq!(error("true && 1"), "1:9: expected bool, found int");
        assert_eq!(error("1 || true"), "1:1: expected bool, found int");
        assert_eq!(error("print(1) + 1"), "1:1: expected int, found ()");
        assert_eq!(
            error("let x = true;\nx + 1"),
            "2:1: expected int, found bool"
        );
        assert_eq!(error("1 + { 2; true }"), "1:10: expected int, found bool");
    }

    #[test]
    fn comparison_types() {
        assert_eq!(error("1 == true"), "1:6: expected int, found bool");
        assert_eq!(
            error("fn f() {} f == f"),
            "1:13: cannot compare values of type fn()"
        );
    }

    #[test]
    fn condition_and_branch_types() {
        assert_eq!(error("if 1 {}"), "1:4: expected bool, found int");
        assert_eq!(error("while 1 {}"), "1:7: expected bool, found int");
        assert_eq!(error("if true { 1 }"), "1:11: expected (), found int");
        assert_eq!(
            error("if true { 1 } else { false }"),
            "1:22: expected int, found bool"
        );
        assert_eq!(error("while true { 1 }"), "1:14: expected (), found int");
    }

    #[test]
    fn assignment_keeps_type() {
        assert_eq!(
            error("let mut x = 1; x = true;"),
            "1:20: expected int, found bool"
        );
    }

    #[test]
    fn assignment_needs_mut() {
        assert_eq!(
            error("let x = 1; x = 2;"),
            "1:12: cannot assign to immutable variable: x"
        );
        assert_eq!(
            error("fn f(n: int) { n = 1; }"),
            "1:16: cannot assign to immutable variable: n"
        );
        assert_eq!(
            error("fn f(mut n: int) { let n = 1; n = 2; }"),
            "1:31: cannot assign to immutable variable: n"
        );
        assert_eq!(
            error("let mut x = 1; { let x = 2; x = 3; }"),
            "1:29: cannot assign to immutable variable: x"
        );
    }

    #[test]
    fn return_types() {
        assert_eq!(
            error("fn f() -> int { true }"),
            "1:17: expected int, found bool"
        );
        assert_eq!(error("fn f() -> int {}"), "1:4: expected int, found ()");
        assert_eq!(
            error("fn f() -> int { return; }"),
            "1:17: expected int, found ()"
        );
        assert_eq!(
            error("fn f() { return 1; }"),
            "1:17: expected (), found int"
        );
        assert_eq!(
            error("fn f() -> int { while true { return 1; } }"),
            "1:17: expected int, found ()"
        );
    }

    #[test]
    fn call_errors() {
        assert_eq!(
            error("fn add(a: int, b: int) -> int { a + b } add(1)"),
            "1:41: add expects 2 arguments, got 1"
        );
        assert_eq!(
            error("fn add(a: int, b: int) -> int { a + b } add(1, true)"),
            "1:48: expected int, found bool"
        );
        assert_eq!(
            error("let f = 2; f()"),
            "1:12: expected function, found int"
        );
        assert_eq!(
            error("let print = 1; print(2)"),
            "1:16: expected function, found int"
        );
        assert_eq!(
            error(
                "fn add(a: int, b: int) -> int { a + b } fn h(f: fn(int) -> int) -> int { f(1) } h(add)"
            ),
            "1:83: expected fn(int) -> int, found fn(int, int) -> int"
        );
    }

    #[test]
    fn several_errors() {
        assert_eq!(
            errors("false < true"),
            [
                "1:1: expected int, found bool",
                "1:9: expected int, found bool"
            ]
        );
        assert_eq!(
            errors("let a = b;\nfn f() -> int { true }\na = 1;"),
            [
                "1:9: undefined variable: b",
                "2:17: expected int, found bool",
                "3:1: cannot assign to immutable variable: a"
            ]
        );
        assert_eq!(
            errors("fn f(a: int) -> int { a } f(1, y)"),
            [
                "1:27: f expects 1 argument, got 2",
                "1:32: undefined variable: y"
            ]
        );
        assert_eq!(
            errors("print(y, 1)"),
            [
                "1:1: print expects 1 argument, got 2",
                "1:7: undefined variable: y"
            ]
        );
    }

    #[test]
    fn errors_do_not_cascade() {
        for (input, expected) in [
            ("let x = y; x + 1", "1:9: undefined variable: y"),
            ("let x = y; x()", "1:9: undefined variable: y"),
            ("f(1) + 1", "1:1: undefined function: f"),
            ("let f = g; f(1, 2) == true", "1:9: undefined variable: g"),
            ("let mut x = y; x = true;", "1:13: undefined variable: y"),
            (
                "if true { y } else { 1 } + 1",
                "1:11: undefined variable: y",
            ),
        ] {
            assert_eq!(error(input), expected);
        }
    }

    #[test]
    fn warnings_come_with_errors() {
        let checked = check_program("let x = 1; y");
        let warnings: Vec<String> = checked.warnings.iter().map(|w| w.to_string()).collect();
        assert_eq!(warnings, ["1:5: unused variable: x"]);
        assert_eq!(checked.errors.len(), 1);
    }

    #[test]
    fn string_operand_types() {
        assert_eq!(error(r#""a" + 1"#), "1:7: expected str, found int");
        assert_eq!(error(r#"1 + "a""#), "1:1: expected str, found int");
        assert_eq!(error(r#""a" == 1"#), "1:8: expected str, found int");
        assert_eq!(error(r#"-"a""#), "1:2: expected int, found str");
        assert_eq!(error(r#""a" < 1"#), "1:7: expected str, found int");
        assert_eq!(error(r#""a" % 2"#), "1:1: expected int, found str");
        assert_eq!(
            errors(r#""a" - "b""#),
            [
                "1:1: expected int, found str",
                "1:7: expected int, found str"
            ]
        );
    }

    #[test]
    fn len_errors() {
        assert_eq!(error("1.len();"), "1:3: int has no methods");
        assert_eq!(
            error(r#""a".len(1);"#),
            "1:5: len expects 0 arguments, got 1"
        );
        assert_eq!(error(r#"len("a");"#), "1:1: undefined function: len");
        assert_eq!(error("let f = len;"), "1:9: undefined variable: len");
    }

    #[test]
    fn array_errors() {
        assert_eq!(error("[1, true]"), "1:5: expected int, found bool");
        assert_eq!(
            error("let a = [];"),
            "1:9: cannot infer the type of an empty array"
        );
        assert_eq!(
            error("let mut a = [[]]; a[0] = [1];"),
            "1:13: cannot infer the type of an empty array"
        );
        assert_eq!(error("1[0]"), "1:1: cannot index a value of type int");
        assert_eq!(error("[1][0][0]"), "1:4: cannot index a value of type int");
        assert_eq!(error("\"ab\"[0]"), "1:1: cannot index a value of type str");
        assert_eq!(error("[1][true]"), "1:5: expected int, found bool");
        assert_eq!(
            error("fn f() {} [f] == [f]"),
            "1:15: cannot compare values of type [fn()]"
        );
        assert_eq!(
            error("fn f(xs: [int]) {} f([true])"),
            "1:22: expected [int], found [bool]"
        );
        assert_eq!(
            error("let a = [y]; a[0] + 1"),
            "1:10: undefined variable: y"
        );
    }

    #[test]
    fn index_assignment_errors() {
        assert_eq!(
            error("let a = [1]; a[0] = 2; a"),
            "1:14: cannot assign to immutable variable: a"
        );
        assert_eq!(
            error("let mut a = [1]; a[0] = true; a"),
            "1:25: expected int, found bool"
        );
        assert_eq!(
            error("let mut a = [1]; a[true] = 2; a"),
            "1:20: expected int, found bool"
        );
        assert_eq!(
            error("let mut x = 1; x[0] = 2; x"),
            "1:16: cannot index a value of type int"
        );
        assert_eq!(error("b[0] = 1;"), "1:1: undefined variable: b");
    }

    #[test]
    fn let_type_errors() {
        assert_eq!(
            error("let a: int = true; a"),
            "1:14: expected int, found bool"
        );
        assert_eq!(
            error("let a: [int] = [true]; a"),
            "1:16: expected [int], found [bool]"
        );
        assert_eq!(
            error("let a: [int] = [1]; a[0] + true"),
            "1:28: expected int, found bool"
        );
    }

    #[test]
    fn push_errors() {
        assert_eq!(
            error("let a = [1]; a.push(2); a"),
            "1:14: cannot borrow immutable variable as mutable: a"
        );
        assert_eq!(
            error("let a = [[1]]; a[0].push(2); a"),
            "1:16: cannot borrow immutable variable as mutable: a"
        );
        assert_eq!(
            error("let mut a = [1]; a.push(true); a"),
            "1:25: expected int, found bool"
        );
        assert_eq!(error(r#""a".push(1);"#), "1:5: no method push on str");
        assert_eq!(
            error("[1].push(2);"),
            "1:5: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("fn f() -> [int] { [] } f().push(1);"),
            "1:28: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("let mut a = [1]; a.push(); a"),
            "1:20: push expects 1 argument, got 0"
        );
        assert_eq!(error("push([1], 2);"), "1:1: undefined function: push");
    }

    #[test]
    fn slice_errors() {
        assert_eq!(error("1[0..1]"), "1:1: cannot slice a value of type int");
        assert_eq!(error("[1][0][..]"), "1:4: cannot slice a value of type int");
        assert_eq!(error(r#""ab"[true..]"#), "1:6: expected int, found bool");
        assert_eq!(error(r#""ab"[..""]"#), "1:8: expected int, found str");
        assert_eq!(
            error("let a: [bool] = [1, 2][..1];"),
            "1:23: expected [bool], found [int]"
        );
    }

    #[test]
    fn slice_assignment_errors() {
        assert_eq!(
            error(r#"let mut s = "abc"; s[1..] = "x"; s"#),
            "1:21: cannot assign to a slice"
        );
        assert_eq!(
            error("let mut a = [[1]]; a[..1][0] = [2]; a"),
            "1:21: cannot assign to a slice"
        );
        assert_eq!(
            error("let mut a = [1]; a[0..1].push(2); a"),
            "1:26: can only borrow a variable or an element of one"
        );
        assert_eq!(
            errors(r#"let s = "abc"; s[..1] = "x"; s"#),
            [
                "1:16: cannot assign to immutable variable: s",
                "1:17: cannot assign to a slice"
            ]
        );
    }

    #[test]
    fn bytes_errors() {
        assert_eq!(error("1.bytes();"), "1:3: int has no methods");
        assert_eq!(error(r#"["a"].bytes();"#), "1:7: no method bytes on [str]");
        assert_eq!(
            error(r#""a".bytes("b");"#),
            "1:5: bytes expects 0 arguments, got 1"
        );
        assert_eq!(error(r#"bytes("a");"#), "1:1: undefined function: bytes");
        assert_eq!(
            error(r#"let b: [str] = "a".bytes();"#),
            "1:20: expected [str], found [int]"
        );
    }

    #[test]
    fn for_errors() {
        assert_eq!(
            error("for i in 0..3 { i = 1; }"),
            "1:17: cannot assign to immutable variable: i"
        );
        assert_eq!(
            error("for _ in true..3 {}"),
            "1:10: expected int, found bool"
        );
        assert_eq!(
            error(r#"for _ in 0.."3" {}"#),
            "1:13: expected int, found str"
        );
        assert_eq!(error("for i in 0..3 { i }"), "1:17: expected (), found int");
        assert_eq!(error("for _ in 0..3 {} i"), "1:18: undefined variable: i");
        assert_eq!(
            error("let x: int = for _ in 0..3 {}; x"),
            "1:14: expected int, found ()"
        );
    }

    #[test]
    fn for_array_errors() {
        assert_eq!(
            error("for x in 5 {}"),
            "1:10: cannot iterate over a value of type int"
        );
        assert_eq!(
            error(r#"for c in "ab" {}"#),
            "1:10: cannot iterate over a value of type str"
        );
        assert_eq!(
            error("for x in [] {}"),
            "1:10: cannot infer the type of an empty array"
        );
        assert_eq!(
            error("for x in [[]] {}"),
            "1:10: cannot infer the type of an empty array"
        );
        assert_eq!(
            error("for x in [1] { x = 2; }"),
            "1:16: cannot assign to immutable variable: x"
        );
        assert_eq!(
            error(r#"for x in ["a"] { x - 1; }"#),
            "1:18: expected int, found str"
        );
        assert_eq!(error("for x in y { x; }"), "1:10: undefined variable: y");
    }

    #[test]
    fn compound_assignment_errors() {
        assert_eq!(
            error(r#"let mut x = 1; x += "a";"#),
            "1:21: expected int, found str"
        );
        assert_eq!(
            error("let mut b = true; b += 1;"),
            "1:19: expected int, found bool"
        );
        assert_eq!(
            errors(r#"let mut s = "a"; s -= "b"; s"#),
            [
                "1:18: expected int, found str",
                "1:23: expected int, found str"
            ]
        );
        assert_eq!(
            error("let mut a = [true]; a[0] *= 2; a"),
            "1:21: expected int, found bool"
        );
        assert_eq!(
            error("let x = 1; x += 1;"),
            "1:12: cannot assign to immutable variable: x"
        );
        assert_eq!(
            error(r#"let mut s = "a"; s[1..] += "b"; s"#),
            "1:19: cannot assign to a slice"
        );
        assert_eq!(error("y += 1;"), "1:1: undefined variable: y");
        assert_eq!(
            error("let mut a = [1]; a[true] += 2; a"),
            "1:20: expected int, found bool"
        );
    }

    #[test]
    fn struct_declaration_errors() {
        assert_eq!(error("struct int {}"), "1:8: int is a built-in type");
        assert_eq!(
            error("struct P {} struct P { x: int }"),
            "1:20: duplicate type: P"
        );
        assert_eq!(
            error("struct P { x: int, x: bool }"),
            "1:20: duplicate field: x"
        );
        assert_eq!(error("struct A { a: A }"), "1:8: recursive type: A");
        assert_eq!(
            errors("struct B { c: C } struct C { b: [B], c: B }"),
            ["1:8: recursive type: B", "1:26: recursive type: C"]
        );
    }

    #[test]
    fn unknown_types() {
        assert_eq!(error("fn f(a: string) {}"), "1:9: unknown type: string");
        assert_eq!(
            errors("struct P { q: [Q] } let p: fn(R) -> P = f; fn f(r: R) -> P { P { q: [] } } p"),
            [
                "1:16: unknown type: Q",
                "1:31: unknown type: R",
                "1:52: unknown type: R"
            ]
        );
        assert_eq!(error("let a: Foo = 1; a"), "1:8: unknown type: Foo");
    }

    #[test]
    fn struct_literal_errors() {
        assert_eq!(
            errors(r#"struct P { x: int, y: str } P { x: "a", z: 1, x: 2 }"#),
            [
                "1:29: missing field y in P",
                "1:36: expected int, found str",
                "1:41: unknown field z in P",
                "1:47: duplicate field: x"
            ]
        );
        assert_eq!(
            errors("struct P { x: int, y: int } P {}"),
            ["1:29: missing field x in P", "1:29: missing field y in P"]
        );
        assert_eq!(
            errors("Nope { a: 1 + true }"),
            ["1:1: unknown type: Nope", "1:15: expected int, found bool"]
        );
        assert_eq!(
            error("struct P { x: int } let p: P = 1; p"),
            "1:32: expected P, found int"
        );
    }

    #[test]
    fn struct_comparison_errors() {
        assert_eq!(
            error("struct P { f: fn() } fn g() {} P { f: g } == P { f: g }"),
            "1:43: cannot compare values of type P"
        );
        assert_eq!(
            errors("struct P {} P {} < P {}"),
            ["1:13: expected int, found P", "1:20: expected int, found P"]
        );
    }

    #[test]
    fn field_errors() {
        assert_eq!(
            errors("struct P { x: int } let p = P { x: 1 }; p.y + p.x.z"),
            ["1:43: unknown field y in P", "1:51: int has no fields"]
        );
        assert_eq!(error("[1].x"), "1:5: [int] has no fields");
        assert_eq!(error("q.x"), "1:1: undefined variable: q");
        assert_eq!(
            error("struct P { x: int } let s: str = P { x: 1 }.x; s"),
            "1:45: expected str, found int"
        );
    }

    #[test]
    fn field_assignment_errors() {
        assert_eq!(
            error("struct P { x: int } let p = P { x: 1 }; p.x = 2;"),
            "1:41: cannot assign to immutable variable: p"
        );
        assert_eq!(
            errors(
                r#"struct P { x: int } let mut p = P { x: 1 }; p.y = 2; p.x = "a"; p.x += "b";"#
            ),
            [
                "1:47: unknown field y in P",
                "1:60: expected int, found str",
                "1:72: expected int, found str"
            ]
        );
        assert_eq!(error("let mut n = 1; n.x = 2;"), "1:18: int has no fields");
        assert_eq!(
            error("struct P { x: int } let mut p = P { x: 1 }; p.x.push(1);"),
            "1:49: int has no methods"
        );
    }

    #[test]
    fn method_errors() {
        assert_eq!(
            errors(
                "struct P { x: int } impl P { fn f(self) {} fn f(self) {} } impl P { fn f(self) {} }"
            ),
            [
                "1:47: duplicate function: P::f",
                "1:72: duplicate function: P::f"
            ]
        );
        assert_eq!(
            errors(
                r#"struct P { x: int } impl P { fn f(self, n: int) -> int { n } }
                   let p = P { x: 1 }; p.g(); p.x(); p.f(); p.f("a"); p.f(1) + true;"#
            ),
            [
                "2:42: no method g on P",
                "2:49: no method x on P",
                "2:56: f expects 1 argument, got 0",
                "2:65: expected int, found str",
                "2:80: expected int, found bool"
            ]
        );
        assert_eq!(
            errors("let n = 1; n.f(m); [1].f(); impl Q { fn f(self) {} }"),
            [
                "1:14: int has no methods",
                "1:16: undefined variable: m",
                "1:24: no method f on [int]",
                "1:34: unknown type: Q"
            ]
        );
        assert_eq!(
            warnings("struct P {} impl P { fn f(mut self) {} }"),
            ["1:31: variable does not need to be mutable: self"]
        );
    }

    #[test]
    fn qualified_name_errors() {
        assert_eq!(error("Q::new();"), "1:1: unknown type: Q");
        assert_eq!(error("let f = Q::new;"), "1:9: unknown type: Q");
        assert_eq!(error("str::len();"), "1:1: unknown type: str");
        assert_eq!(error("struct P {} P::new();"), "1:13: no function new on P");
        assert_eq!(
            error("struct P {} let f = P::new;"),
            "1:21: no function new on P"
        );
        assert_eq!(
            error("struct P {} impl P { fn new() -> P { P {} } } P::new().new();"),
            "1:56: no method new on P"
        );
        assert_eq!(
            error("struct P {} impl P { fn f(self) {} } P::f();"),
            "1:38: P::f expects 1 argument, got 0"
        );
        assert_eq!(
            error("struct P {} impl P { fn f() {} fn f(self) {} }"),
            "1:35: duplicate function: P::f"
        );
    }

    #[test]
    fn reference_errors() {
        assert_eq!(
            error("let mut a = 1; let r = &mut a; let s = r;"),
            "1:40: a reference can only be passed as an argument or taken with & in a let"
        );
        assert_eq!(
            errors("fn f(x: &mut int) -> bool { print(x); x == x }"),
            [
                "1:35: a reference can only be passed as an argument or taken with & in a let",
                "1:39: a reference can only be passed as an argument or taken with & in a let",
                "1:44: a reference can only be passed as an argument or taken with & in a let"
            ]
        );
        assert_eq!(
            error("fn f(x: &mut int) {} let a = 1; f(&mut a);"),
            "1:40: cannot borrow immutable variable as mutable: a"
        );
        assert_eq!(
            error("fn f(x: &mut int) {} f(&mut 1);"),
            "1:29: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("fn f(x: &mut [int]) {} let mut a = [1]; f(&mut a[0..1]); a"),
            "1:49: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("fn f(x: &mut int) {} let mut a = 1; f(a); a"),
            "1:39: expected &mut int, found int"
        );
        assert_eq!(
            error("fn f(x: int) {} let mut a = 1; f(&mut a);"),
            "1:34: expected int, found &mut int"
        );
        assert_eq!(
            error("fn f(x: &mut int) { x = 5; }"),
            "1:21: cannot assign a new reference to x"
        );
        assert_eq!(
            errors("let x = 1; *x = 2; print(*x);"),
            [
                "1:13: int cannot be dereferenced",
                "1:27: int cannot be dereferenced"
            ]
        );
        assert_eq!(
            error("fn f(x: &mut int) {} fn g(y: &mut int) { f(&mut y); }"),
            "1:44: expected &mut int, found &mut &mut int"
        );
        assert_eq!(
            error("fn f(x: &mut int) {} f(&mut y);"),
            "1:29: undefined variable: y"
        );
    }

    #[test]
    fn ref_self_errors() {
        assert_eq!(
            error("struct C {} impl C { fn f(&mut self) {} } let c = C {}; c.f();"),
            "1:57: cannot borrow immutable variable as mutable: c"
        );
        assert_eq!(
            error("struct C {} impl C { fn f(&mut self) {} } C {}.f();"),
            "1:48: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("struct C {} impl C { fn f(&mut self) {} } let mut a = [C {}]; a[..1][0].f(); a"),
            "1:73: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("struct C {} impl C { fn f(&mut self) {} fn g(self) { self.f(); } }"),
            "1:54: cannot borrow immutable variable as mutable: self"
        );
        assert_eq!(
            error("struct C {} impl C { fn f(&mut self) {} } let mut c = C {}; C::f(c); c"),
            "1:66: expected &mut C, found C"
        );
        assert_eq!(
            error("struct C {} impl C { fn f(&mut self) -> C { self } }"),
            "1:45: a reference can only be passed as an argument or taken with & in a let"
        );
    }

    #[test]
    fn shared_reference_errors() {
        assert_eq!(
            error("fn f(r: &int) { *r = 1; }"),
            "1:18: cannot change a value behind a & reference: r"
        );
        assert_eq!(
            errors("fn f(r: &[int]) { r[0] += 1; r.push(1); }"),
            [
                "1:19: cannot change a value behind a & reference: r",
                "1:30: cannot change a value behind a & reference: r"
            ]
        );
        assert_eq!(
            error("struct C { n: int } impl C { fn f(&self) { self.n = 1; } }"),
            "1:44: cannot change a value behind a & reference: self"
        );
        assert_eq!(
            error("struct C {} impl C { fn f(&mut self) {} } fn g(r: &C) { r.f(); }"),
            "1:57: cannot change a value behind a & reference: r"
        );
        assert_eq!(
            error("fn f(r: &mut int) {} fn g(r: &int) { f(r); }"),
            "1:40: expected &mut int, found &int"
        );
        assert_eq!(
            error("fn f(x: &int) {} f(&1);"),
            "1:21: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("fn f(x: &int) {} fn g() {} f(&g);"),
            "1:31: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("let a = 1; let b = [&a];"),
            "1:21: a reference can only be passed as an argument or taken with & in a let"
        );
        assert_eq!(
            error("struct C {} impl C { fn f(&self) {} } fn g() -> C { C {} } g().f();"),
            "1:64: can only borrow a variable or an element of one"
        );
    }

    #[test]
    fn borrow_conflict_errors() {
        assert_eq!(
            error("fn f(x: &mut int, y: &mut int) {} let mut a = [1]; f(&mut a[0], &mut a[1]);"),
            "1:65: cannot borrow a as mutable more than once at a time"
        );
        assert_eq!(
            error("fn f(x: &mut [int], y: &int) {} let mut a = [1]; f(&mut a, &a[0]);"),
            "1:60: cannot borrow a as immutable because it is also borrowed as mutable"
        );
        assert_eq!(
            error("fn f(y: &int, x: &mut [int]) {} let mut a = [1]; f(&a[0], &mut a);"),
            "1:59: cannot borrow a as mutable because it is also borrowed as immutable"
        );
        assert_eq!(
            error("fn f(x: &mut [int], y: &mut [int]) {} fn g(r: &mut [int]) { f(r, r); }"),
            "1:66: cannot borrow r as mutable more than once at a time"
        );
        assert_eq!(
            error("struct C {} impl C { fn f(&mut self, o: &C) {} } let mut c = C {}; c.f(&c);"),
            "1:72: cannot borrow c as immutable because it is also borrowed as mutable"
        );
        assert_eq!(
            error(
                "struct C { n: int } impl C { fn f(&self, n: &mut int) {} } let mut c = C { n: 0 }; c.f(&mut c.n);"
            ),
            "1:88: cannot borrow c as mutable because it is also borrowed as immutable"
        );
        assert_eq!(
            error(
                "struct P { x: int } fn f(a: &mut int, b: &P) {} let mut p = P { x: 1 }; f(&mut p.x, &p);"
            ),
            "1:85: cannot borrow p as immutable because it is also borrowed as mutable"
        );
    }

    #[test]
    fn local_reference_errors() {
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; print(a); r.push(2);"),
            "1:40: cannot use a because it is borrowed as mutable"
        );
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; a.push(2); r.push(2);"),
            "1:34: cannot borrow a as mutable more than once at a time"
        );
        assert_eq!(
            error("let mut a = [1]; let r = &a; a[0] = 2; r.len();"),
            "1:30: cannot assign to a because it is borrowed"
        );
        assert_eq!(
            error("let mut a = [1]; let r = &a; let s = &mut a; r.len(); s.push(1);"),
            "1:38: cannot borrow a as mutable because it is also borrowed as immutable"
        );
        assert_eq!(
            error(
                "struct P { x: int } impl P { fn get(&self) {} } let mut p = P { x: 1 }; let r = &mut p; p.get(); r.x = 1;"
            ),
            "1:89: cannot borrow p as immutable because it is also borrowed as mutable"
        );
        assert_eq!(
            error(
                "struct P { x: int, y: int } let mut p = P { x: 1, y: 2 }; let r = &mut p.x; p.y = 3; print(p.x); *r = 1;"
            ),
            "1:92: cannot use p because it is borrowed as mutable"
        );
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; let s = &mut r[0]; print(a); *s = 1;"),
            "1:59: cannot use a because it is borrowed as mutable"
        );
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; while true { print(a.len()); r.push(1); }"),
            "1:53: cannot use a because it is borrowed as mutable"
        );
        assert_eq!(
            error("let mut a = 1; let mut b = 2; let mut r = &mut a; r = &mut b;"),
            "1:51: cannot assign a new reference to r"
        );
        assert_eq!(
            error("let a = 1; let r: &mut int = &a;"),
            "1:30: expected &mut int, found &int"
        );
    }

    #[test]
    fn enum_errors() {
        assert_eq!(error("enum E { A, B, A }"), "1:16: duplicate variant: A");
        assert_eq!(error("struct E {} enum E { A }"), "1:18: duplicate type: E");
        assert_eq!(error("enum E { A(E) }"), "1:6: recursive type: E");
        assert_eq!(error("enum E { A(Q) }"), "1:12: unknown type: Q");
        assert_eq!(
            error("enum E { A } E::B"),
            "1:14: no variant or function B on E"
        );
        assert_eq!(
            error("enum E { A } E::A()"),
            "1:14: expected function, found E"
        );
        assert_eq!(
            error("enum E { A(int) } E::A(true)"),
            "1:24: expected int, found bool"
        );
        assert_eq!(
            error("enum E { A(int) } E::A(1, 2)"),
            "1:19: E::A expects 1 argument, got 2"
        );
        assert_eq!(error("enum E { A } E {}"), "1:14: E is not a struct");
        assert_eq!(
            error("enum E { A } let e = E::A; e.x"),
            "1:30: E has no fields"
        );
        assert_eq!(
            error("enum E { A } impl E { fn A() {} }"),
            "1:26: duplicate function: E::A"
        );
        assert_eq!(
            error("fn f() {} enum E { A(fn()) } E::A(f) == E::A(f)"),
            "1:38: cannot compare values of type E"
        );
    }

    #[test]
    fn match_errors() {
        let e = "enum E { A, B(int), C } ";
        assert_eq!(
            error(&format!("{e}match E::A {{ E::A => 1 }}")),
            "1:25: match is not exhaustive: E::B(_), E::C are not covered"
        );
        assert_eq!(
            error(&format!("{e}match E::A {{ E::A => 1, E::B(_) => 2 }}")),
            "1:25: match is not exhaustive: E::C is not covered"
        );
        assert_eq!(
            error("match true { true => 1 }"),
            "1:1: match is not exhaustive: false is not covered"
        );
        assert_eq!(
            error("match \"a\" { \"a\" => 1 }"),
            "1:1: match is not exhaustive: add a _ arm"
        );
        assert_eq!(
            error(&format!("{e}match E::A {{ E::B(x, y) => x, _ => 0 }}")),
            "1:38: E::B has 1 field, but the pattern has 2"
        );
        assert_eq!(
            error(&format!("{e}match E::A {{ E::Z => 1, _ => 2 }}")),
            "1:38: E::Z is not a variant"
        );
        assert_eq!(
            error("struct P {} match 1 { P::new => 1, _ => 2 }"),
            "1:23: P::new is not a variant"
        );
        assert_eq!(
            error("match 1 { Q::A => 1, _ => 2 }"),
            "1:11: unknown type: Q"
        );
        assert_eq!(
            error(&format!(
                "{e}enum F {{ D }} match E::A {{ F::D => 1, _ => 2 }}"
            )),
            "1:51: expected E, found F"
        );
        assert_eq!(
            error("match 1 { \"a\" => 1, _ => 2 }"),
            "1:11: expected int, found str"
        );
        assert_eq!(
            error("match 1 { 1 => true, _ => 2 }"),
            "1:27: expected bool, found int"
        );
        assert_eq!(
            error("let a = 1; let r = &a; match r { _ => 1 }"),
            "1:30: a reference can only be passed as an argument or taken with & in a let"
        );
    }

    #[test]
    fn nested_match_errors() {
        let e = "enum S { C(int), R(int, int), E } enum O { S(S), N } ";
        assert_eq!(
            error(&format!(
                "{e}match O::N {{ O::S(S::R(_, _)) => 1, O::N => 2 }}"
            )),
            "1:54: match is not exhaustive: O::S(S::C(_)), O::S(S::E) are not covered"
        );
        assert_eq!(
            error(&format!(
                "{e}match O::N {{ O::S(S::C(1 | 2)) | O::N => 1 }}"
            )),
            "1:54: match is not exhaustive: O::S(S::C(..=0)), O::S(S::C(3..)), O::S(S::R(_, _)) and 1 more are not covered"
        );
        assert_eq!(
            error(&format!(
                "{e}match O::N {{ O::S(s) if s == S::E => 1, O::N => 2 }}"
            )),
            "1:54: match is not exhaustive: O::S(_) is not covered"
        );
        assert_eq!(
            error("enum E { A, B, C, D, E } match E::A { E::A => 1 }"),
            "1:26: match is not exhaustive: E::B, E::C, E::D and 1 more are not covered"
        );
        assert_eq!(
            error("match 1 { m if m > 0 => 1 }"),
            "1:1: match is not exhaustive: add a _ arm"
        );
        assert_eq!(
            error("match 1 { m if m => 1, _ => 2 }"),
            "1:16: expected bool, found int"
        );
        assert_eq!(
            error("enum E { A(int), B(int) } match E::A(1) { E::A(x) | E::B(_) => x }"),
            "1:53: x is not bound in every alternative"
        );
        assert_eq!(
            error("enum E { A(int), B(int) } match E::A(1) { E::A(_) | E::B(x) => 1 }"),
            "1:43: x is not bound in every alternative"
        );
        assert_eq!(
            error("enum E { A(int), B(str) } match E::A(1) { E::A(x) | E::B(x) => 1 }"),
            "1:58: expected int, found str"
        );
        assert_eq!(
            error("enum E { A(int) } match E::A(1) { E::A(\"a\" | 1) => 1, _ => 2 }"),
            "1:40: expected int, found str"
        );
    }

    #[test]
    fn let_pattern_errors() {
        let e = "enum E { A(int), B } ";
        assert_eq!(error("if let 1 = \"a\" {}"), "1:8: expected str, found int");
        assert_eq!(
            error(&format!("{e}if let E::A(x) = E::B {{ x }}")),
            "1:46: expected (), found int"
        );
        // The names of the pattern are bound only in the first branch.
        assert_eq!(
            error(&format!("{e}if let E::A(x) = E::B {{ x; }} else {{ x; }}")),
            "1:58: undefined variable: x"
        );
        assert_eq!(
            error(&format!("{e}if let E::A(x) | E::B = E::B {{ x; }}")),
            "1:39: x is not bound in every alternative"
        );
        assert_eq!(
            error(&format!("{e}while let E::A(x) = E::B {{ x }}")),
            "1:49: expected (), found int"
        );
        assert_eq!(
            error(&format!("{e}while let E::A(x) = E::B {{ x; }} x")),
            "1:54: undefined variable: x"
        );
    }

    #[test]
    fn range_match_errors() {
        assert_eq!(
            error("match \"a\" { 1..2 => 1, _ => 2 }"),
            "1:13: expected str, found int"
        );
        assert_eq!(
            error("match 1 { 1 => 1 }"),
            "1:1: match is not exhaustive: ..=0, 2.. are not covered"
        );
        assert_eq!(
            error("match 1 { 0..=5 => 1, 3..=10 => 2, 12 => 3 }"),
            "1:1: match is not exhaustive: ..=-1, 11, 13.. are not covered"
        );
        assert_eq!(
            error("match 1 { ..=0 => 1 }"),
            "1:1: match is not exhaustive: 1.. is not covered"
        );
        assert_eq!(
            error(
                "enum E { P(int, bool) } match E::P(1, true) { E::P(0.., true) => 1, E::P(_, false) => 2 }"
            ),
            "1:25: match is not exhaustive: E::P(..=-1, true) is not covered"
        );
    }
}
