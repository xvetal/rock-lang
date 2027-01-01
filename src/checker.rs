use std::collections::{HashMap, HashSet};
use std::{fmt, mem};

use crate::ast::{
    ARRAY, Access, Arm, BUILTIN_TYPES, BinaryOp, Block, Bound, Condition, ConstDecl, Expr,
    ExprKind, FnDecl, ImplDecl, MAP, MathFn, PART, Param, Pattern, PatternKind, Program, Stmt,
    Target, Type, UnaryOp, is_builtin_trait, is_call, name_id, part_of, qualified_name, written,
};
use crate::coverage::{Case, Cases, Pat, Search, Witness};
use crate::lexer::{Base, Fill, Pos, quote};
use crate::prelude::{
    APPEND_FILE, ARGS, ASSERT, CLOCK, EPRINT, EXISTS, EXIT, IS_DIR, LIST_DIR, MAKE_DIR, NOW,
    OPTION, PANIC, PRINT, RANDOM_SEED, READ_FILE, READ_LINE, REMOVE_DIR, REMOVE_FILE, RENAME,
    RESULT, SLEEP, WRITE_FILE, short_name,
};

#[derive(Debug, Clone, PartialEq)]
pub struct CheckError {
    pub kind: CheckErrorKind,
    pub pos: Pos,
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.pos, written(&self.kind.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CheckErrorKind {
    UndefinedVariable(String),
    UndefinedFunction(String),
    AssignToImmutable(String),
    DuplicateConstant(String),
    ChangeConstant(String),
    // Constants that need each other.
    ConstantCycle(String),
    // What the value of a constant cannot do.
    ConstantValue(&'static str),
    // The type of `x` in `{x:.2}`, `{x:e}` or `{x:08}`.
    NotAFloat {
        format: String,
        found: Type,
    },
    ZerosBefore(Type),
    NotAnInt {
        base: Base,
        found: Type,
    },
    CallImmutable(String),
    CaptureRef(String),
    NestedBorrowing(Type),
    BorrowingAsValue(Type),
    RefToBorrowing(Type),
    RepointField(String),
    CannotInferParam(String),
    DuplicateFunction(String),
    DuplicateTest(String),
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
    TooManyArguments {
        name: String,
        most: usize,
        found: usize,
    },
    CannotCompare(Type),
    CannotOrder(Type),
    // A type with parts that are not known, such as `[_]` for `[]`.
    CannotInfer(Type),
    // The variable `name` is used at `used`, before the code that would give
    // it the rest of its type.
    UsedTooEarly {
        ty: Type,
        name: String,
        used: Pos,
    },
    NotIndexable(Type),
    NotSliceable(Type),
    AssignToSlice,
    NotIterable(Type),
    UnknownType(String),
    // `geo` in `geo::area`, which may lack `use geo;`.
    UnknownPrefix(String),
    TypeArgumentCount {
        name: String,
        expected: usize,
        found: usize,
    },
    BuiltinType(String),
    UnknownTrait(String),
    BuiltinTrait(String),
    // A trait that needs itself, as `A` and `B` in `trait A: B` and
    // `trait B: A`.
    RecursiveTrait(String),
    // A trait written where a type goes.
    TraitAsType(String),
    AlreadyImplemented {
        of: String,
        name: String,
    },
    // A trait has a method that a built-in type already has.
    BuiltinMethod {
        method: String,
        ty: Type,
    },
    NotImplemented {
        method: String,
        of: String,
        name: String,
    },
    NotInTrait {
        method: String,
        of: String,
    },
    TraitMethodType {
        method: String,
        of: String,
        // The expected type and the found one.
        types: Box<(Type, Type)>,
    },
    TraitMethodSelf {
        method: String,
        of: String,
    },
    // The traits, both bounds of one type parameter, that have the method.
    AmbiguousMethod {
        method: String,
        first: String,
        second: String,
    },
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
    // A field or a method that another file declares without `pub`.
    PrivateField {
        field: String,
        name: String,
    },
    PrivateMethod {
        method: String,
        name: String,
    },
    // A literal that cannot give a value to a private field.
    PrivateLiteral {
        field: String,
        name: String,
    },
    // A pattern without `..` for such fields.
    PrivatePattern(String),
    NoFields(Type),
    UnknownMethod {
        method: String,
        name: String,
    },
    FieldNotMethod {
        field: String,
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
    // A constant of a type that has no literals in patterns.
    ConstantPattern(Type),
    NotAVariant(String),
    NamedFields(String),
    UnnamedFields(String),
    UpdateVariant(String),
    PatternFields {
        name: String,
        expected: usize,
        found: usize,
    },
    // The values that no arm matches, or none if only `_` could show them.
    NotExhaustive(Vec<String>),
    // The values that the pattern of `let` or `for` leaves out, shown as
    // for `NotExhaustive`.
    Refutable(Vec<String>),
    // An `else` of `let` that may get to the statements after it.
    ElseStays,
    BreakValue,
    NotInEveryAlternative(String),
    MutInSomeAlternatives(String),
    NoMethods(Type),
    NotTryable(Type),
    // `?` on an `Option` or a `Result`, named by `needs`, where the
    // function returns `ret`.
    TryReturn {
        needs: &'static str,
        ret: Type,
    },
    TryError {
        error: Type,
        ret: Type,
    },
    RefAsValue,
    RefForTypeParam,
    Unsatisfied {
        param: String,
        bound: Bound,
        ty: Type,
    },
    BorrowValue,
    BorrowImmutable(String),
    NotARef(Type),
    ChangeBehindRef(String),
    ChangeBehindReturnedRef,
    AssignToReturnedValue,
    UseBorrowed(String),
    AssignBorrowed(String),
    // A reference cannot lead to a variable that ends before the variable
    // that holds it, nor to a value that is in none.
    OutlivedBorrow {
        borrowed: Option<String>,
        holder: String,
    },
    // A function returns a reference to its own variable, or to a value
    // that is in none.
    ReturnedBorrow(Option<String>),
    // `mutable` tells how `name` is borrowed a second time, `earlier` how it
    // was borrowed before in the same call.
    BorrowConflict {
        name: String,
        mutable: bool,
        earlier: bool,
    },
}

fn not_covered(missing: &[String]) -> String {
    match missing {
        [case] => format!("{case} is not covered"),
        [first, second, third, rest @ ..] if !rest.is_empty() => {
            let more = rest.len();
            format!("{first}, {second}, {third} and {more} more are not covered")
        }
        _ => format!("{} are not covered", missing.join(", ")),
    }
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
            CheckErrorKind::CallImmutable(name) => {
                write!(f, "cannot call a fn mut through immutable variable: {name}")
            }
            CheckErrorKind::CannotInferParam(name) => {
                write!(f, "type annotations needed for parameter {name}")
            }
            CheckErrorKind::CaptureRef(name) => {
                write!(
                    f,
                    "a closure cannot capture {name}, which holds a reference"
                )
            }
            CheckErrorKind::NestedBorrowing(ty) => {
                write!(f, "a field cannot hold {ty}, which holds references")
            }
            CheckErrorKind::BorrowingAsValue(ty) => {
                write!(
                    f,
                    "{ty} holds references, so it can only be passed as an argument, taken by a let or returned"
                )
            }
            CheckErrorKind::RefToBorrowing(ty) => {
                write!(f, "cannot take a reference to {ty}, which holds references")
            }
            CheckErrorKind::RepointField(name) => {
                write!(f, "cannot point {name} at another place")
            }
            CheckErrorKind::DuplicateFunction(name) => write!(f, "duplicate function: {name}"),
            CheckErrorKind::DuplicateTest(name) => {
                write!(f, "test {} is already defined", quote(name))
            }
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
                let name = short_name(name);
                write!(f, "{name} expects {expected} argument{s}, got {found}")
            }
            CheckErrorKind::TypeArgumentCount {
                name,
                expected,
                found,
            } => {
                let s = if *expected == 1 { "" } else { "s" };
                write!(f, "{name} expects {expected} type argument{s}, got {found}")
            }
            CheckErrorKind::TooManyArguments { name, most, found } => {
                let s = if *most == 1 { "" } else { "s" };
                write!(f, "{name} expects at most {most} argument{s}, got {found}")
            }
            CheckErrorKind::CannotCompare(ty) => write!(f, "cannot compare values of type {ty}"),
            CheckErrorKind::CannotOrder(ty) => write!(f, "cannot order values of type {ty}"),
            CheckErrorKind::CannotInfer(ty) => write!(f, "type annotations needed for {ty}"),
            CheckErrorKind::UsedTooEarly { ty, name, used } => {
                let Pos { line, col, .. } = used;
                write!(
                    f,
                    "type annotations needed for {ty}: {name} is used at {line}:{col} before its type is known"
                )
            }
            CheckErrorKind::NotIndexable(ty) => write!(f, "cannot index a value of type {ty}"),
            CheckErrorKind::NotSliceable(ty) => write!(f, "cannot slice a value of type {ty}"),
            CheckErrorKind::DuplicateConstant(name) => write!(f, "duplicate constant: {name}"),
            CheckErrorKind::ChangeConstant(name) => write!(f, "cannot change constant {name}"),
            CheckErrorKind::ConstantCycle(name) => {
                write!(f, "constant {name} needs its own value")
            }
            CheckErrorKind::ConstantValue(what) => {
                write!(f, "the value of a constant cannot {what}")
            }
            CheckErrorKind::NotAFloat { format, found } => {
                write!(f, "'{format}' needs a float, found {found}")
            }
            CheckErrorKind::NotAnInt { base, found } => {
                write!(f, "'{base}' needs an int, found {found}")
            }
            CheckErrorKind::ZerosBefore(ty) => {
                write!(f, "'0' before a width needs a number, found {ty}")
            }
            CheckErrorKind::AssignToSlice => write!(f, "cannot assign to a slice"),
            CheckErrorKind::NotIterable(ty) => {
                write!(f, "cannot iterate over a value of type {ty}")
            }
            CheckErrorKind::UnknownType(name) => write!(f, "unknown type: {name}"),
            CheckErrorKind::UnknownPrefix(name) => write!(f, "unknown type or module: {name}"),
            CheckErrorKind::BuiltinType(name) => write!(f, "{name} is a built-in type"),
            CheckErrorKind::UnknownTrait(name) => write!(f, "unknown trait {name}"),
            CheckErrorKind::BuiltinTrait(name) => write!(f, "{name} is a built-in trait"),
            CheckErrorKind::RecursiveTrait(name) => write!(f, "recursive trait: {name}"),
            CheckErrorKind::TraitAsType(name) => write!(f, "{name} is a trait, not a type"),
            CheckErrorKind::AlreadyImplemented { of, name } => {
                write!(f, "{of} is already implemented for {name}")
            }
            CheckErrorKind::BuiltinMethod { method, ty } => {
                write!(f, "{ty} already has a method {method}")
            }
            CheckErrorKind::NotImplemented { method, of, name } => {
                write!(f, "{name} does not implement {method} of {of}")
            }
            CheckErrorKind::NotInTrait { method, of } => {
                write!(f, "no method {method} in trait {of}")
            }
            CheckErrorKind::TraitMethodType { method, of, types } => {
                let (expected, found) = &**types;
                write!(f, "{method} of {of} has type {expected}, found {found}")
            }
            CheckErrorKind::TraitMethodSelf { method, of } => {
                write!(f, "{method} of {of} takes self")
            }
            CheckErrorKind::AmbiguousMethod {
                method,
                first,
                second,
            } => write!(f, "{method} is in both {first} and {second}"),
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
            CheckErrorKind::PrivateField { field, name } => {
                write!(f, "field {field} of {name} is private")
            }
            CheckErrorKind::PrivateMethod { method, name } => {
                write!(f, "method {method} of {name} is private")
            }
            CheckErrorKind::PrivateLiteral { field, name } => {
                write!(f, "cannot make {name} here: field {field} is private")
            }
            CheckErrorKind::PrivatePattern(name) => {
                write!(f, "{name} has private fields, so its pattern needs '..'")
            }
            CheckErrorKind::NoFields(ty) => write!(f, "{ty} has no fields"),
            CheckErrorKind::UnknownMethod { method, name } => {
                write!(f, "no method {method} on {name}")
            }
            CheckErrorKind::FieldNotMethod { field, name } => write!(
                f,
                "no method {field} on {name}, but a field: call it as (value.{field})(...)"
            ),
            CheckErrorKind::UnknownFunction { function, name } => {
                write!(f, "no function {function} on {name}")
            }
            CheckErrorKind::UnknownVariant { variant, name } => {
                write!(f, "no variant or function {variant} on {name}")
            }
            CheckErrorKind::NotAStruct(name) => write!(f, "{name} is not a struct"),
            CheckErrorKind::ConstantPattern(Type::Float) => {
                write!(f, "a float cannot be a pattern")
            }
            CheckErrorKind::ConstantPattern(ty) => {
                write!(f, "a constant of type {ty} cannot be a pattern")
            }
            CheckErrorKind::NotAVariant(name) => write!(f, "{name} is not a variant"),
            CheckErrorKind::NamedFields(name) => {
                write!(f, "{name} has named fields: write {name} {{ ... }}")
            }
            CheckErrorKind::UnnamedFields(name) => write!(f, "{name} has no named fields"),
            CheckErrorKind::UpdateVariant(name) => {
                write!(f, "only a struct takes fields with .., not {name}")
            }
            CheckErrorKind::PatternFields {
                name,
                expected,
                found,
            } => {
                let s = if *expected == 1 { "" } else { "s" };
                let name = short_name(name);
                write!(
                    f,
                    "{name} has {expected} field{s}, but the pattern has {found}"
                )
            }
            CheckErrorKind::NotExhaustive(missing) => match missing.as_slice() {
                [] => write!(f, "match is not exhaustive: add a _ arm"),
                _ => write!(f, "match is not exhaustive: {}", not_covered(missing)),
            },
            CheckErrorKind::BreakValue => {
                write!(f, "'break' can give a value only in 'loop'")
            }
            CheckErrorKind::ElseStays => write!(
                f,
                "'else' of 'let' must leave with 'return', 'break', 'continue', 'panic' or 'exit'"
            ),
            CheckErrorKind::Refutable(missing) => match missing.as_slice() {
                [] => write!(f, "pattern does not match every value"),
                _ => write!(
                    f,
                    "pattern does not match every value: {}",
                    not_covered(missing)
                ),
            },
            CheckErrorKind::NotInEveryAlternative(name) => {
                write!(f, "{name} is not bound in every alternative")
            }
            CheckErrorKind::MutInSomeAlternatives(name) => {
                write!(f, "{name} is mut in only some alternatives")
            }
            CheckErrorKind::NoMethods(ty) => write!(f, "{ty} has no methods"),
            CheckErrorKind::NotTryable(ty) => write!(f, "cannot use '?' on {ty}"),
            CheckErrorKind::TryReturn { needs, ret } => {
                write!(
                    f,
                    "'?' needs the function to return {needs}, but it returns {ret}"
                )
            }
            CheckErrorKind::TryError { error, ret } => {
                write!(
                    f,
                    "'?' passes on Err({error}), but the function returns {ret}"
                )
            }
            CheckErrorKind::RefForTypeParam => {
                write!(
                    f,
                    "a type parameter cannot stand for a reference or a struct that holds one"
                )
            }
            CheckErrorKind::Unsatisfied { param, bound, ty } => {
                write!(f, "{param}: {bound} is not satisfied, ")?;
                match bound {
                    Bound::Eq => write!(f, "cannot compare values of type {ty}"),
                    Bound::Ord => write!(f, "cannot order values of type {ty}"),
                    Bound::Trait(_) => write!(f, "{ty} does not implement {bound}"),
                }
            }
            CheckErrorKind::RefAsValue => {
                write!(
                    f,
                    "a reference can only be passed as an argument, taken with & in a let or returned"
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
            CheckErrorKind::ChangeBehindReturnedRef => {
                write!(
                    f,
                    "cannot change a value behind a & reference that a call returns"
                )
            }
            CheckErrorKind::AssignToReturnedValue => {
                write!(
                    f,
                    "cannot assign to a value that a call returns, only through a &mut reference"
                )
            }
            CheckErrorKind::UseBorrowed(name) => {
                write!(f, "cannot use {name} because it is borrowed as mutable")
            }
            CheckErrorKind::AssignBorrowed(name) => {
                write!(f, "cannot assign to {name} because it is borrowed")
            }
            CheckErrorKind::OutlivedBorrow {
                borrowed: Some(borrowed),
                holder,
            } => write!(f, "{borrowed} does not live as long as {holder}"),
            CheckErrorKind::OutlivedBorrow {
                borrowed: None,
                holder,
            } => write!(
                f,
                "a value that is in no variable does not live as long as {holder}"
            ),
            CheckErrorKind::ReturnedBorrow(Some(name)) => {
                write!(
                    f,
                    "cannot return a reference to {name}, which ends with the function"
                )
            }
            CheckErrorKind::ReturnedBorrow(None) => {
                write!(
                    f,
                    "cannot return a reference to a value that is in no variable"
                )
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
        write!(f, "{}: {}", self.pos, written(&self.kind.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WarningKind {
    UnusedVariable(String),
    UnusedMut(String),
    UnreachablePattern,
    // A pattern of `if let`, `while let` or `let else`, named here, that
    // matches every value, so the `else` never runs or the loop never ends by
    // it.
    IrrefutablePattern(&'static str),
    UnusedResult,
    UnusedUse(String),
}

impl WarningKind {
    pub fn at(self, pos: Pos) -> Warning {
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
            WarningKind::IrrefutablePattern(what) => {
                write!(f, "the pattern of {what} matches every value")
            }
            WarningKind::UnusedResult => {
                write!(f, "unused Result: an error in it is lost")
            }
            WarningKind::UnusedUse(name) => write!(f, "unused 'use': {name}"),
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
    // The constants, which `functions` has the types of.
    constants: Vec<String>,
    types: Vec<TypeInfo>,
    private: Private,
}

impl Env {
    // The number after those in the names of the declarations in blocks.
    pub fn next_id(&self) -> usize {
        let names = self.functions.iter().map(|(name, _)| name);
        let names = names.chain(self.types.iter().map(|info| &info.name));
        names
            .filter_map(|name| name_id(name))
            .max()
            .map_or(1, |id| id + 1)
    }
}

#[derive(Debug, Clone)]
struct TypeInfo {
    name: String,
    params: Vec<(String, Vec<Bound>)>,
    kind: TypeKind,
    pos: Pos,
    // The types that a trait is implemented for, such as `Pair<int, T>` in
    // `impl Shape for Pair<int, T>`, with no two of the same `impl_name`, as
    // a call finds the method by it when the program runs.
    impls: Vec<Type>,
    // What a type must satisfy for that, as `Ord` in `trait Shape: Ord`.
    needs: Vec<Bound>,
}

#[derive(Debug, Clone)]
enum TypeKind {
    Struct(Vec<(String, Type)>),
    Enum(Vec<VariantInfo>),
    // The methods of a trait, which is kept among the types as it shares
    // their names, though no value has it as its type.
    Trait(Vec<TraitMethod>),
}

#[derive(Debug, Clone)]
struct TraitMethod {
    name: String,
    ty: Type,
    // Whether the trait has a body for the types that leave the method out.
    default: bool,
}

#[derive(Debug, Clone)]
struct VariantInfo {
    name: String,
    fields: Vec<Type>,
    // Empty if the fields have no names, as in `Circle(int)`.
    names: Vec<String>,
}

impl TypeInfo {
    // The type of a part of a value of this type with `args` for its type
    // parameters.
    fn part(&self, part: &Type, args: &[Type]) -> Type {
        let bindings: Vec<(String, Type)> = (self.params.iter())
            .map(|(name, _)| name.clone())
            .zip(args.iter().cloned())
            .collect();
        substitute(part, &bindings)
    }

    // This type with its own type parameters as the type arguments.
    fn generic(&self) -> Type {
        let args = self.params.iter().map(|(name, bounds)| Type::Param {
            name: name.clone(),
            bounds: bounds.clone(),
        });
        Type::Named(self.name.clone(), args.collect())
    }

    // The bounds that the type arguments must satisfy.
    fn bounds(&self) -> Vec<(String, Bound)> {
        (self.params.iter())
            .flat_map(|(name, bounds)| bounds.iter().map(|b| (name.clone(), b.clone())))
            .collect()
    }

    // The types of the values that a value of this type holds, with its own
    // type parameters in them.
    fn parts(&self) -> Vec<&Type> {
        match &self.kind {
            TypeKind::Struct(fields) => fields.iter().map(|(_, ty)| ty).collect(),
            TypeKind::Enum(variants) => variants.iter().flat_map(|v| &v.fields).collect(),
            TypeKind::Trait(_) => Vec::new(),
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
                    .map(|variant| VariantInfo {
                        fields: (variant.fields.iter())
                            .map(|ty| resolve(ty, types))
                            .collect(),
                        ..variant.clone()
                    })
                    .collect(),
            ),
            TypeKind::Trait(methods) => TypeKind::Trait(
                methods
                    .iter()
                    .map(|method| TraitMethod {
                        ty: resolve(&method.ty, types),
                        ..method.clone()
                    })
                    .collect(),
            ),
        }
    }

    // The type of each variant that a function makes, such as
    // `fn(int) -> Shape` for `Shape::Circle`, and of each one without fields,
    // which is a value, such as `Shape` for `Shape::Empty`. A variant with
    // named fields is made only with a literal.
    fn variants(&self) -> Vec<(String, Type)> {
        let TypeKind::Enum(variants) = &self.kind else {
            return Vec::new();
        };
        let ty = self.generic();
        variants
            .iter()
            .filter(|variant| variant.names.is_empty())
            .map(|variant| {
                let name = qualified_name(&self.name, &variant.name);
                if variant.fields.is_empty() {
                    (name, ty.clone())
                } else {
                    let params = variant.fields.clone();
                    let ret = Box::new(ty.clone());
                    let mutable = false;
                    (
                        name,
                        Type::Fn {
                            params,
                            ret,
                            mutable,
                        },
                    )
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
    // Whether its loans last whatever comes later, as those of a variable
    // from an earlier line of the REPL do.
    pinned: bool,
    // A closure from `let f = |x| ...` with parameters of unknown types,
    // checked where `f` is first used, which gives them, as `f(1)` does.
    pending: Option<Expr>,
    // Where the value of `let a = [];` is, while a part of the type of `a`
    // is unknown. Code that names it, as `a.push(1)` does, fills it in, and
    // until then no code can take a value of the unknown type out of `a`,
    // as it would be checked without its type.
    waits: Option<Pos>,
    // Where the locals of the block that declares the variable with `let`
    // start, so that a reference in a variable of the same block can lead
    // to it.
    block: Option<usize>,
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
            pinned: false,
            pending: None,
            waits: None,
            block: None,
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
    // The names of the methods that types take from traits, as
    // `Dot::describe`, with those of the functions in the traits, as
    // `Shape::describe`.
    pub inherited: Vec<(String, String)>,
    // The places of the constants in `Program::constants`, each after those
    // that its value needs.
    pub constants: Vec<usize>,
    // The variables that each closure captures, in the order of its first
    // locals.
    pub closures: HashMap<Pos, Vec<String>>,
    // The calls of a `fn mut` in a variable or a place in it, which keep the
    // copies that the call changes.
    pub changing_calls: HashSet<Pos>,
    // What each `for` loop goes over, at the value after `in`.
    pub loops: HashMap<Pos, Iteration>,
    // The place of `Some` or `Ok` among the variants, for each `?`.
    pub tries: HashMap<Pos, usize>,
    // The indexes by a range, as in `a[r]`, which take a slice.
    pub slices: HashSet<Pos>,
    // The indexes of a map by a key, as in `m[k]`, which lead to a place
    // by the key rather than by a position.
    pub keys: HashSet<Pos>,
    // The `+=` that add to a string.
    pub appends: HashSet<Pos>,
    // The `&` and the methods with `&self` that borrow a value that is not
    // in a variable, as in `&f()` and `f().get()`, which the borrow keeps
    // in a local without a name.
    pub temporaries: HashSet<Pos>,
    // The calls, and the methods by their positions, that return a
    // reference, which is passed on where a reference goes and read
    // through elsewhere.
    pub ref_calls: HashSet<Pos>,
    // The fields that hold references, by the positions where they are
    // read, and whether the reference is `&mut`.
    pub ref_fields: HashMap<Pos, bool>,
    // The parameters of closures that hold references, also those whose
    // types are not written.
    pub ref_params: HashSet<Pos>,
    // The calls that return a struct with references, which leads where
    // the references passed to the call do, as one that returns a
    // reference does.
    pub borrowing_calls: HashSet<Pos>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Iteration {
    Array,
    // The characters of a string.
    Str,
    Range,
    // The keys of a map with their values, as pairs.
    Map,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Method {
    // The function that the method compiles to, and whether it takes
    // `&mut self`.
    User {
        name: String,
        borrow: bool,
    },
    // A method of a trait on a value of a type parameter, whose type, known
    // only when the program runs, gives the function. `borrow` tells
    // whether it takes `&mut self` or `&self`, if it does not take `self`.
    Trait {
        of: String,
        name: String,
        borrow: Option<bool>,
    },
    Len,
    Push,
    Pop,
    Bytes,
    Chars,
    IsDigit,
    IsAlpha,
    IsSpace,
    ToInt,
    ToChar,
    ToStr,
    Contains,
    ParseInt,
    ToFloat,
    Truncate,
    Floor,
    Ceil,
    Round,
    Sqrt,
    Math(MathFn),
    Atan2,
    Pow,
    Abs,
    ParseFloat,
    Trim,
    ToUpper,
    ToLower,
    Split,
    Sort,
    Reverse,
    Join,
    Get,
    Insert,
    Remove,
    Keys,
    Values,
}

#[derive(Debug)]
pub struct Checked {
    pub env: Env,
    pub errors: Vec<CheckError>,
    pub warnings: Vec<Warning>,
    pub resolved: Resolved,
}

// The fields and methods without `pub`, as `Stack::items`, with the numbers of
// the files that see them.
#[derive(Debug, Clone, Default)]
struct Private {
    fields: HashMap<String, usize>,
    methods: HashMap<String, usize>,
}

impl Private {
    fn new(program: &Program, env: &Env) -> Self {
        let mut private = env.private.clone();
        for stmt in &program.stmts {
            match stmt {
                Stmt::Struct(decl) => {
                    for field in decl.fields.iter().filter(|field| !field.is_pub) {
                        let name = qualified_name(&decl.name, &field.name);
                        private.fields.insert(name, field.pos.file);
                    }
                }
                Stmt::Impl(decl) => {
                    for method in &decl.private {
                        let name = qualified_name(&decl.name, method);
                        private.methods.insert(name, decl.pos.file);
                    }
                }
                _ => {}
            }
        }
        private
    }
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
    let consts = program.constants();
    functions.extend(
        consts
            .iter()
            .map(|decl| (decl.name.clone(), resolve(&decl.ty, &types))),
    );
    let mut constants = env.constants.clone();
    constants.extend(consts.iter().map(|decl| decl.name.clone()));
    let mut methods = env.methods.clone();
    methods.extend(
        decls
            .iter()
            .filter(|(_, decl)| decl.is_method())
            .map(|(name, _)| name.clone()),
    );
    let inherited = inherited(program, &types);
    let own = functions.len();
    for (_, name, _, ty) in &inherited {
        functions.push((name.clone(), ty.clone()));
        methods.push(name.clone());
    }

    let private = Private::new(program, env);
    let mut checker = Checker::new(
        &functions,
        &methods,
        &constants,
        &types,
        &private,
        env.locals.clone(),
        Type::Unit,
    );
    // The methods of a second `impl` of a trait are not reported as well, nor
    // are those that it takes from the trait, which have its place.
    let repeated: Vec<Pos> = (program.stmts.iter())
        .filter_map(|stmt| match stmt {
            Stmt::Impl(decl) => Some(decl),
            _ => None,
        })
        .filter(|decl| {
            type_errors.iter().any(|e| {
                e.pos == decl.pos && matches!(e.kind, CheckErrorKind::AlreadyImplemented { .. })
            })
        })
        .flat_map(|decl| decl.methods.iter().map(|m| m.pos).chain([decl.pos]))
        .collect();
    checker.errors.extend(type_errors);
    for (i, (name, decl)) in decls.iter().enumerate() {
        let twice = decls[..i].iter().any(|(other, _)| other == name);
        // Unlike other functions, those in `impl` cannot be declared again on
        // a later line of the REPL, as a type cannot, nor take the name of a
        // variant.
        let earlier =
            name != &decl.name && functions[..declared].iter().any(|(other, _)| other == name);
        if (twice || earlier) && !repeated.contains(&decl.pos) {
            checker.error(CheckErrorKind::DuplicateFunction(name.clone()), decl.pos);
        }
        checker.function(decl);
    }
    for (i, (pos, name, of, _)) in inherited.iter().enumerate() {
        let taken = functions[..own + i].iter().any(|(other, _)| other == name);
        if taken && !repeated.contains(pos) {
            checker.error(CheckErrorKind::DuplicateFunction(name.clone()), *pos);
        }
        (checker.resolved.inherited).push((name.clone(), of.clone()));
    }
    for (_, decl) in program.defaults() {
        checker.function(decl);
    }
    let tests: Vec<&FnDecl> = program.tests().map(|test| &test.function).collect();
    for (i, decl) in tests.iter().enumerate() {
        let mut others = tests[..i].iter();
        if others.any(|other| other.name == decl.name && other.pos.file == decl.pos.file) {
            checker.error(CheckErrorKind::DuplicateTest(decl.name.clone()), decl.pos);
        }
        checker.function(decl);
    }
    for (i, decl) in consts.iter().enumerate() {
        let mut others = consts[..i].iter().map(|other| &other.name);
        if others.any(|other| *other == decl.name) || decls.iter().any(|(f, _)| *f == decl.name) {
            let kind = CheckErrorKind::DuplicateConstant(decl.name.clone());
            checker.error(kind, decl.pos);
        }
        checker.constant(decl);
    }
    let (order, cycles) = constant_order(&consts);
    checker.resolved.constants = order;
    for i in cycles {
        let kind = CheckErrorKind::ConstantCycle(consts[i].name.clone());
        checker.error(kind, consts[i].pos);
    }
    checker.stmts(&program.stmts, program.expr.as_ref(), 0, None);
    // The compiler needs each closure checked on the line that declares it.
    checker.settle_all(0);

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
        locals[i].pinned = !locals[i].loans.is_empty() && !shadowed;
    }
    Checked {
        env: Env {
            locals,
            functions,
            methods,
            constants,
            types,
            private,
        },
        errors,
        warnings,
        resolved,
    }
}

// An int or the name of a constant in a pattern.
fn end_text(value: &Expr) -> String {
    match &value.kind {
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Char(c) => format!("{c:?}"),
        ExprKind::Var(name) => name.clone(),
        _ => unreachable!("a pattern has only ints, characters and constants"),
    }
}

// The order to find the values of `consts` in, each after those that it
// needs, and the constants that need their own values.
fn constant_order(consts: &[&ConstDecl]) -> (Vec<usize>, Vec<usize>) {
    let needs: Vec<Vec<usize>> = (consts.iter())
        .map(|decl| {
            let needed = |&i: &usize| decl.value.mentions(&consts[i].name);
            (0..consts.len()).filter(needed).collect()
        })
        .collect();
    let mut order = Vec::new();
    let mut placed = vec![false; consts.len()];
    loop {
        let before = order.len();
        for i in 0..consts.len() {
            if !placed[i] && needs[i].iter().all(|&need| placed[need]) {
                placed[i] = true;
                order.push(i);
            }
        }
        if order.len() == before {
            break;
        }
    }
    let needs_itself = |&start: &usize| {
        let mut found = needs[start].clone();
        let mut index = 0;
        while index < found.len() {
            for &next in &needs[found[index]] {
                if !found.contains(&next) {
                    found.push(next);
                }
            }
            index += 1;
        }
        found.contains(&start)
    };
    let left = (0..consts.len()).filter(|&i| !placed[i]);
    let cycles = left.filter(needs_itself).collect();
    (order, cycles)
}

// Adds the types declared in `program` to those in `env`. A type can be
// used before its declaration, so names in types are resolved only after
// all of them are known.
fn declare_types(program: &Program, env: &Env) -> (Vec<TypeInfo>, Vec<CheckError>) {
    let mut types = env.types.clone();
    let mut errors = Vec::new();
    let no_params = Vec::new();
    for stmt in &program.stmts {
        let (name, pos, params, kind) = match stmt {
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
                (
                    &decl.name,
                    decl.pos,
                    &decl.type_params,
                    TypeKind::Struct(fields),
                )
            }
            Stmt::Enum(decl) => {
                for (i, variant) in decl.variants.iter().enumerate() {
                    if decl.variants[..i].iter().any(|v| v.name == variant.name) {
                        let kind = CheckErrorKind::DuplicateVariant(variant.name.clone());
                        errors.push(kind.at(variant.pos));
                    }
                    for (j, (field, field_pos)) in variant.names.iter().enumerate() {
                        if variant.names[..j].iter().any(|(other, _)| other == field) {
                            let kind = CheckErrorKind::DuplicateField(field.clone());
                            errors.push(kind.at(*field_pos));
                        }
                    }
                }
                let variants = decl
                    .variants
                    .iter()
                    .map(|variant| VariantInfo {
                        name: variant.name.clone(),
                        fields: variant.fields.clone(),
                        names: variant.names.iter().map(|(name, _)| name.clone()).collect(),
                    })
                    .collect();
                (
                    &decl.name,
                    decl.pos,
                    &decl.type_params,
                    TypeKind::Enum(variants),
                )
            }
            Stmt::Trait(decl) => {
                for (i, method) in decl.methods.iter().enumerate() {
                    if decl.methods[..i].iter().any(|m| m.name == method.name) {
                        let name = qualified_name(&decl.name, &method.name);
                        errors.push(CheckErrorKind::DuplicateFunction(name).at(method.pos));
                    }
                }
                let methods = (decl.methods.iter())
                    .map(|method| TraitMethod {
                        name: method.name.clone(),
                        ty: method.ty.clone(),
                        default: method.default.is_some(),
                    })
                    .collect();
                (&decl.name, decl.pos, &no_params, TypeKind::Trait(methods))
            }
            _ => continue,
        };
        let name = name.clone();
        let shown = written(&name);
        if BUILTIN_TYPES.contains(&shown.as_str()) {
            errors.push(CheckErrorKind::BuiltinType(name).at(pos));
        } else if matches!(kind, TypeKind::Trait(_)) && is_builtin_trait(&shown) {
            errors.push(CheckErrorKind::BuiltinTrait(name).at(pos));
        } else if types.iter().any(|s| s.name == name) {
            errors.push(CheckErrorKind::DuplicateType(name).at(pos));
        } else {
            types.push(TypeInfo {
                name,
                params: params.clone(),
                kind,
                pos,
                impls: Vec::new(),
                needs: match stmt {
                    Stmt::Trait(decl) => decl.needs.clone(),
                    _ => Vec::new(),
                },
            });
        }
    }
    for (name, pos) in &program.trait_names {
        if is_builtin_trait(name) {
            errors.push(CheckErrorKind::BuiltinTrait(name.clone()).at(*pos));
        } else if trait_methods(name, &types).is_none() {
            errors.push(CheckErrorKind::UnknownTrait(name.clone()).at(*pos));
        }
    }
    // The bounds checked below need every `impl`.
    for stmt in &program.stmts {
        if let Stmt::Impl(decl) = stmt
            && let Some(of) = &decl.of
            && let Some(info) = types.iter_mut().find(|info| info.name == *of)
        {
            if (info.impls.iter()).any(|ty| ty.impl_name() == Some(&decl.name)) {
                let name = match &decl.ty {
                    Type::Array(_) => "arrays".to_string(),
                    _ => decl.name.clone(),
                };
                let of = of.clone();
                errors.push(CheckErrorKind::AlreadyImplemented { of, name }.at(decl.pos));
            } else {
                info.impls.push(decl.ty.clone());
            }
        }
    }
    for (ty, pos) in &program.type_names {
        let Type::Named(name, args) = ty else {
            continue;
        };
        let count = &args.len();
        let kind = match types.iter().find(|s| &s.name == name) {
            // The parser makes `Map` with two type arguments a map type.
            None if name == MAP => CheckErrorKind::TypeArgumentCount {
                name: name.clone(),
                expected: 2,
                found: *count,
            },
            None => CheckErrorKind::UnknownType(name.clone()),
            Some(info) if matches!(info.kind, TypeKind::Trait(_)) => {
                CheckErrorKind::TraitAsType(name.clone())
            }
            Some(info) if info.params.len() != *count => CheckErrorKind::TypeArgumentCount {
                name: name.clone(),
                expected: info.params.len(),
                found: *count,
            },
            Some(_) => continue,
        };
        errors.push(kind.at(*pos));
    }
    let new = env.types.len();
    for i in new..types.len() {
        types[i].kind = types[i].resolved(&types);
    }
    // The type arguments of a written type must satisfy the bounds of its
    // parameters, and the keys of a map must be ordered. A literal is
    // checked where it is, as its type is not written.
    for (ty, pos) in &program.type_names {
        match ty {
            Type::Map(key, _) => {
                let key = resolve(key, &types);
                if !satisfies(&key, &Bound::Ord, &types, &mut Vec::new()) {
                    errors.push(CheckErrorKind::CannotOrder(key).at(*pos));
                }
            }
            Type::Named(name, args) => {
                let Some(info) = types.iter().find(|s| &s.name == name) else {
                    continue;
                };
                let args: Vec<Type> = args.iter().map(|arg| resolve(arg, &types)).collect();
                for (param, bound, ty) in unsatisfied(info, &args, &types) {
                    let param = param.to_string();
                    let kind = CheckErrorKind::Unsatisfied { param, bound, ty };
                    errors.push(kind.at(*pos));
                }
            }
            _ => {}
        }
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
        if implied(&info.needs, &types).contains(&Bound::Trait(info.name.clone())) {
            errors.push(CheckErrorKind::RecursiveTrait(info.name.clone()).at(info.pos));
        }
    }
    // A field can hold a reference, but not a struct that holds one, nor a
    // reference to such a struct.
    for stmt in &program.stmts {
        let parts: Vec<(&Type, Pos)> = match stmt {
            Stmt::Struct(decl) => decl.fields.iter().map(|f| (&f.ty, f.pos)).collect(),
            Stmt::Enum(decl) => (decl.variants.iter())
                .flat_map(|v| v.fields.iter().map(move |ty| (ty, v.pos)))
                .collect(),
            _ => continue,
        };
        for (ty, pos) in parts {
            let ty = resolve(ty, &types);
            let inner = match &ty {
                Type::Ref { target, .. } => target,
                ty => ty,
            };
            if let Some(found) = borrowing_part(inner, &types) {
                errors.push(CheckErrorKind::NestedBorrowing(found).at(pos));
            }
        }
    }
    for stmt in &program.stmts {
        if let Stmt::Impl(decl) = stmt {
            check_impl(decl, &types, &mut errors);
        }
    }
    (types, errors)
}

fn trait_methods<'a>(name: &str, types: &'a [TypeInfo]) -> Option<&'a [TraitMethod]> {
    let info = types.iter().find(|info| info.name == name)?;
    match &info.kind {
        TypeKind::Trait(methods) => Some(methods),
        _ => None,
    }
}

// `bounds` with those that their traits need, each trait once, though
// several others may need it.
fn implied(bounds: &[Bound], types: &[TypeInfo]) -> Vec<Bound> {
    let mut all: Vec<Bound> = Vec::new();
    let mut left: Vec<&Bound> = bounds.iter().rev().collect();
    while let Some(bound) = left.pop() {
        if all.contains(bound) {
            continue;
        }
        all.push(bound.clone());
        if let Bound::Trait(name) = bound
            && let Some(info) = types.iter().find(|info| info.name == *name)
        {
            left.extend(info.needs.iter().rev());
        }
    }
    all
}

// The methods that `impl` blocks leave to the traits, each with the place of
// its `impl`, its name there and in the trait, as `Dot::describe` and
// `Shape::describe`, and its type.
fn inherited(program: &Program, types: &[TypeInfo]) -> Vec<(Pos, String, String, Type)> {
    let mut found = Vec::new();
    for stmt in &program.stmts {
        let Stmt::Impl(decl) = stmt else {
            continue;
        };
        let Some(of) = &decl.of else {
            continue;
        };
        let itself = [("Self".to_string(), resolve(&decl.ty, types))];
        for method in trait_methods(of, types).unwrap_or_default() {
            if method.default && !decl.methods.iter().any(|m| m.name == method.name) {
                found.push((
                    decl.pos,
                    qualified_name(&decl.name, &method.name),
                    qualified_name(of, &method.name),
                    substitute(&method.ty, &itself),
                ));
            }
        }
    }
    found
}

// An `impl` of a trait has the methods of the trait, except those that the
// trait has a body for, and no others.
fn check_impl(decl: &ImplDecl, types: &[TypeInfo], errors: &mut Vec<CheckError>) {
    let Some(of) = &decl.of else {
        return;
    };
    let Some(methods) = trait_methods(of, types) else {
        return;
    };
    for method in methods {
        if decl.methods.iter().any(|m| m.name == method.name) {
            continue;
        }
        let kind = if !method.default {
            CheckErrorKind::NotImplemented {
                method: method.name.clone(),
                of: of.clone(),
                name: match &decl.ty {
                    Type::Array(_) => decl.ty.to_string(),
                    _ => decl.name.clone(),
                },
            }
        } else if is_builtin_method(&decl.ty, &method.name) {
            CheckErrorKind::BuiltinMethod {
                method: method.name.clone(),
                ty: decl.ty.clone(),
            }
        } else {
            continue;
        };
        errors.push(kind.at(decl.pos));
    }
    let ty = resolve(&decl.ty, types);
    let info = types.iter().find(|info| info.name == *of);
    for bound in info.map_or(&[][..], |info| &info.needs) {
        if !satisfies(&ty, bound, types, &mut Vec::new()) {
            let (param, bound, ty) = ("Self".to_string(), bound.clone(), ty.clone());
            errors.push(CheckErrorKind::Unsatisfied { param, bound, ty }.at(decl.pos));
        }
    }
    let itself = [("Self".to_string(), ty)];
    for found in &decl.methods {
        let (method, of) = (found.name.clone(), of.clone());
        let Some(expected) = methods.iter().find(|m| m.name == method) else {
            errors.push(CheckErrorKind::NotInTrait { method, of }.at(found.pos));
            continue;
        };
        if !found.is_method() {
            errors.push(CheckErrorKind::TraitMethodSelf { method, of }.at(found.pos));
            continue;
        }
        // Otherwise `s.len()` would call another method than `x.len()` in a
        // function with `T: Len`.
        if is_builtin_method(&decl.ty, &method) {
            let ty = decl.ty.clone();
            errors.push(CheckErrorKind::BuiltinMethod { method, ty }.at(found.pos));
            continue;
        }
        let expected = substitute(&expected.ty, &itself);
        let ty = resolve(&found.ty(), types);
        if expected != ty && !has_error(&expected) && !has_error(&ty) {
            let kind = CheckErrorKind::TraitMethodType {
                method,
                of,
                types: Box::new((expected, ty)),
            };
            errors.push(kind.at(found.pos));
        }
    }
}

// Whether every value of the kind of `ty` has the method without an `impl`.
// `join` counts for all arrays, though only those of strings have it.
fn is_builtin_method(ty: &Type, method: &str) -> bool {
    let methods: &[&str] = match ty {
        Type::Int => &["abs", "to_char", "to_float", "to_str"],
        Type::Float => &[
            "abs", "acos", "asin", "atan", "atan2", "ceil", "cos", "exp", "floor", "ln", "log10",
            "log2", "pow", "round", "sin", "sqrt", "tan", "to_int", "to_str",
        ],
        Type::Bool => &["to_str"],
        Type::Char => &[
            "is_alpha", "is_digit", "is_space", "to_int", "to_lower", "to_str", "to_upper",
        ],
        Type::Str => &[
            "bytes", "chars", "contains", "len", "push", "split", "to_float", "to_int", "to_lower",
            "to_upper", "trim",
        ],
        Type::Range => &["contains", "len"],
        Type::Array(_) => &[
            "contains", "get", "join", "len", "pop", "push", "reverse", "sort",
        ],
        Type::Map(..) => &[
            "contains", "get", "insert", "keys", "len", "remove", "values",
        ],
        _ => &[],
    };
    methods.contains(&method)
}

fn has_error(ty: &Type) -> bool {
    *ty == Type::Error || type_parts(ty).into_iter().any(has_error)
}

// Whether a value of type `ty` holds references, so that it goes only where
// a reference can: a reference, or a struct with a field that is one.
// `Some(true)` if one of them is `&mut`.
fn borrows(ty: &Type, types: &[TypeInfo]) -> Option<bool> {
    match ty {
        Type::Ref { mutable, .. } => Some(*mutable),
        Type::Named(name, _) => {
            let info = types.iter().find(|s| &s.name == name)?;
            let TypeKind::Struct(fields) = &info.kind else {
                return None;
            };
            (fields.iter())
                .filter_map(|(_, ty)| match ty {
                    Type::Ref { mutable, .. } => Some(*mutable),
                    _ => None,
                })
                .reduce(|a, b| a || b)
        }
        _ => None,
    }
}

// A struct with references that `ty` holds, other than in a function.
fn borrowing_part(ty: &Type, types: &[TypeInfo]) -> Option<Type> {
    match ty {
        Type::Named(..) if borrows(ty, types).is_some() => Some(ty.clone()),
        Type::Named(_, parts) | Type::Tuple(parts) => {
            parts.iter().find_map(|part| borrowing_part(part, types))
        }
        Type::Map(key, value) => {
            borrowing_part(key, types).or_else(|| borrowing_part(value, types))
        }
        Type::Array(element)
        | Type::Ref {
            target: element, ..
        } => borrowing_part(element, types),
        _ => None,
    }
}

// An unknown type name, one with the wrong number of type arguments or with
// arguments that do not satisfy its bounds, and a map with keys that cannot
// be ordered, are reported where they are written, so here they become
// `Error`, which fits any type.
fn resolve(ty: &Type, types: &[TypeInfo]) -> Type {
    match ty {
        Type::Named(name, args) => match types.iter().find(|s| &s.name == name) {
            Some(info)
                if info.params.len() == args.len() && !matches!(info.kind, TypeKind::Trait(_)) =>
            {
                let args: Vec<Type> = args.iter().map(|arg| resolve(arg, types)).collect();
                if unsatisfied(info, &args, types).is_empty() {
                    Type::Named(name.clone(), args)
                } else {
                    Type::Error
                }
            }
            _ => Type::Error,
        },
        Type::Array(element) => Type::Array(Box::new(resolve(element, types))),
        Type::Map(key, value) => {
            let key = resolve(key, types);
            if !satisfies(&key, &Bound::Ord, types, &mut Vec::new()) {
                return Type::Error;
            }
            Type::Map(Box::new(key), Box::new(resolve(value, types)))
        }
        Type::Tuple(parts) => Type::Tuple(parts.iter().map(|p| resolve(p, types)).collect()),
        Type::Ref { target, mutable } => Type::Ref {
            target: Box::new(resolve(target, types)),
            mutable: *mutable,
        },
        Type::Fn {
            params,
            ret,
            mutable,
        } => Type::Fn {
            params: params.iter().map(|p| resolve(p, types)).collect(),
            ret: Box::new(resolve(ret, types)),
            mutable: *mutable,
        },
        ty => ty.clone(),
    }
}

// Whether a value of type `ty` contains a `target` value other than through
// an array. Such a value could never be built. `seen` keeps a cycle that
// does not pass through `target` from repeating forever: a type met again
// is taken to hold its type arguments.
fn holds(ty: &Type, target: &str, types: &[TypeInfo], seen: &mut Vec<String>) -> bool {
    if let Type::Tuple(parts) = ty {
        return parts.iter().any(|part| holds(part, target, types, seen));
    }
    let Type::Named(name, args) = ty else {
        return false;
    };
    if name == target {
        return true;
    }
    if seen.contains(name) {
        return args.iter().any(|arg| holds(arg, target, types, seen));
    }
    seen.push(name.clone());
    types.iter().find(|s| &s.name == name).is_some_and(|info| {
        info.parts()
            .into_iter()
            .any(|part| holds(&info.part(part, args), target, types, seen))
    })
}

// The type parameters in `ty` that have bounds, with each of the bounds.
fn bounds(ty: &Type, found: &mut Vec<(String, Bound)>) {
    match ty {
        Type::Param { name, bounds } if !found.iter().any(|(n, _)| n == name) => {
            found.extend(bounds.iter().map(|b| (name.clone(), b.clone())));
        }
        Type::Array(element)
        | Type::Ref {
            target: element, ..
        } => bounds(element, found),
        Type::Map(key, value) => {
            bounds(key, found);
            bounds(value, found);
        }
        Type::Tuple(parts) | Type::Named(_, parts) => {
            for part in parts {
                bounds(part, found);
            }
        }
        Type::Fn { params, ret, .. } => {
            for part in params.iter().chain([&**ret]) {
                bounds(part, found);
            }
        }
        _ => {}
    }
}

// `ty` with the types in `bindings` in place of its type parameters, and
// `_` in place of those that `bindings` leave out.
fn substitute(ty: &Type, bindings: &[(String, Type)]) -> Type {
    match ty {
        Type::Param { name, .. } => (bindings.iter())
            .find(|(param, _)| param == name)
            .map_or(Type::Never, |(_, ty)| ty.clone()),
        Type::Array(element) => Type::Array(Box::new(substitute(element, bindings))),
        Type::Map(key, value) => Type::Map(
            Box::new(substitute(key, bindings)),
            Box::new(substitute(value, bindings)),
        ),
        Type::Tuple(parts) => Type::Tuple(parts.iter().map(|p| substitute(p, bindings)).collect()),
        Type::Named(name, args) => {
            let args = args.iter().map(|arg| substitute(arg, bindings)).collect();
            Type::Named(name.clone(), args)
        }
        Type::Fn {
            params,
            ret,
            mutable,
        } => Type::Fn {
            params: params.iter().map(|p| substitute(p, bindings)).collect(),
            ret: Box::new(substitute(ret, bindings)),
            mutable: *mutable,
        },
        Type::Ref { target, mutable } => Type::Ref {
            target: Box::new(substitute(target, bindings)),
            mutable: *mutable,
        },
        ty => ty.clone(),
    }
}

// Adds to `bindings` the types that the type parameters in `param` stand
// for, given that a value of type `found` is passed for it. A parameter
// met again takes the type that fits both, as `T` is `[int]` for `[]` and
// `[1]`. Parts that do not match are left to the check of the argument.
// An argument with an error already reported gives `Error` to each type
// parameter in `param`, so that none of them is reported as unknown.
// The types that `ty` is made of, such as `int` and `str` in `(int, str)`.
fn type_parts(ty: &Type) -> Vec<&Type> {
    match ty {
        Type::Array(part) | Type::Ref { target: part, .. } => vec![part],
        Type::Map(key, value) => vec![key, value],
        Type::Tuple(parts) | Type::Named(_, parts) => parts.iter().collect(),
        Type::Fn { params, ret, .. } => params.iter().chain([&**ret]).collect(),
        _ => Vec::new(),
    }
}

fn bind(param: &Type, found: &Type, bindings: &mut Vec<(String, Type)>) {
    match (param, found) {
        (Type::Param { name, .. }, _) => match bindings.iter_mut().find(|(n, _)| n == name) {
            Some((_, bound)) => {
                if let Some(both) = unify(bound, found) {
                    *bound = both;
                }
            }
            None => bindings.push((name.clone(), found.clone())),
        },
        (_, Type::Error) => {
            for part in type_parts(param) {
                bind(part, found, bindings);
            }
        }
        (Type::Array(param), Type::Array(found)) => bind(param, found, bindings),
        (Type::Map(key, value), Type::Map(found_key, found_value)) => {
            bind(key, found_key, bindings);
            bind(value, found_value, bindings);
        }
        (Type::Tuple(params), Type::Tuple(found)) => {
            for (param, found) in params.iter().zip(found) {
                bind(param, found, bindings);
            }
        }
        (Type::Named(name, params), Type::Named(other, found)) if name == other => {
            for (param, found) in params.iter().zip(found) {
                bind(param, found, bindings);
            }
        }
        (
            Type::Fn { params, ret, .. },
            Type::Fn {
                params: found,
                ret: found_ret,
                ..
            },
        ) => {
            for (param, found) in params.iter().zip(found) {
                bind(param, found, bindings);
            }
            bind(ret, found_ret, bindings);
        }
        (Type::Ref { target, .. }, Type::Ref { target: found, .. }) => {
            bind(target, found, bindings);
        }
        _ => {}
    }
}

// The type that both `a` and `b` fit, if there is one, where the parts that
// one of them leaves unknown come from the other one.
fn unify(a: &Type, b: &Type) -> Option<Type> {
    match (a, b) {
        (Type::Never | Type::Error, _) => Some(b.clone()),
        (_, Type::Never | Type::Error) => Some(a.clone()),
        (Type::Array(a), Type::Array(b)) => Some(Type::Array(Box::new(unify(a, b)?))),
        (Type::Map(a, x), Type::Map(b, y)) => {
            Some(Type::Map(Box::new(unify(a, b)?), Box::new(unify(x, y)?)))
        }
        (Type::Tuple(a), Type::Tuple(b)) if a.len() == b.len() => {
            let parts = a.iter().zip(b).map(|(a, b)| unify(a, b));
            Some(Type::Tuple(parts.collect::<Option<_>>()?))
        }
        (Type::Named(name, a), Type::Named(other, b)) if name == other => {
            let args = a.iter().zip(b).map(|(a, b)| unify(a, b));
            Some(Type::Named(name.clone(), args.collect::<Option<_>>()?))
        }
        // A function and a `fn mut` are both called as a `fn mut`.
        (
            Type::Fn {
                params,
                ret,
                mutable,
            },
            Type::Fn {
                params: other,
                ret: other_ret,
                mutable: other_mutable,
            },
        ) if params == other => Some(Type::Fn {
            params: params.clone(),
            ret: Box::new(unify(ret, other_ret)?),
            mutable: *mutable || *other_mutable,
        }),
        _ => (a == b).then(|| a.clone()),
    }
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
    // Whether the variable is a struct with references, and the loan is of
    // where they lead, as for `w.r`, `&mut w.r[0]` and `w` itself, which
    // copies them. Such a loan does not end with the variable.
    through_ref: bool,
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

// The variables holding references that the code around the expression
// being checked mentions, so that their loans are still in use: those
// mentioned in a statement of a block or anywhere in a loop or an arm.
// Only the variables before `start` count, as the code mentions none
// declared after it.
struct Frame {
    start: usize,
    // Mentioned in the statement or after it, which counts for the
    // innermost frame.
    here: Vec<usize>,
    // Mentioned after the statement, which counts once the expression is
    // in a block of it, as that block may be a branch that is not taken.
    after: Vec<usize>,
}

// What a method is called on: a place in a variable, with the position of
// the variable and the path to the place, as in `a[0].f()`, the place
// behind a reference that a call returns, which tells whether it is `&mut`,
// or a value in no variable. A place behind a reference in a field, as in
// `w.r.push(1)`, is named by the path through the field, but changes
// through `&mut` without the variable being `mut`.
#[derive(Clone, Copy)]
enum Receiver<'a> {
    Place(&'a str, Pos, &'a [(Pos, Access)]),
    Behind(&'a str, Pos, &'a [(Pos, Access)], bool),
    Returned(bool),
    // A constant or a part of it.
    Constant(&'a str),
    Value,
}

impl<'a> Receiver<'a> {
    fn place(self) -> Option<(&'a str, &'a [(Pos, Access)])> {
        match self {
            Receiver::Place(name, _, path) | Receiver::Behind(name, _, path, _) => {
                Some((name, path))
            }
            _ => None,
        }
    }

    fn pos(self) -> Option<Pos> {
        match self {
            Receiver::Place(_, pos, _) | Receiver::Behind(_, pos, _, _) => Some(pos),
            _ => None,
        }
    }
}

// `w.r`, the variable and the field that `path` starts with.
fn field_path(name: &str, path: &[(Pos, Access)]) -> String {
    match path.first() {
        Some((_, Access::Field(field))) => format!("{name}.{field}"),
        _ => name.to_string(),
    }
}

// The place `target` names, if it is a variable followed only by fields and
// indexes.
fn place_of(target: &Expr) -> Option<(&str, &[(Pos, Access)])> {
    // `*w.r` is the place that the reference in `w.r` leads to.
    let target = match &target.kind {
        ExprKind::Deref(operand) if matches!(operand.kind, ExprKind::Access { .. }) => operand,
        _ => target,
    };
    let (var, path) = match &target.kind {
        ExprKind::Access { target, path } => (&**target, &path[..]),
        _ => (target, &[][..]),
    };
    // `*r` is the place that `r` leads to, as in `&mut *r`.
    let var = match &var.kind {
        ExprKind::Deref(operand) => &**operand,
        _ => var,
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
            case("false".to_string(), Vec::new()),
            case("true".to_string(), Vec::new()),
        ]),
        // The name of the only case is left out when it is shown, as in
        // `(true, _)`.
        Type::Tuple(parts) => Some(vec![case(String::new(), parts.clone())]),
        Type::Named(name, args) => {
            let info = types.iter().find(|info| &info.name == name)?;
            match &info.kind {
                TypeKind::Struct(fields) => {
                    let (names, fields): (Vec<String>, Vec<Type>) = (fields.iter())
                        .map(|(field, ty)| (field.clone(), info.part(ty, args)))
                        .unzip();
                    let only = Case {
                        name: name.clone(),
                        fields,
                        names,
                    };
                    Some(vec![only])
                }
                TypeKind::Enum(variants) => {
                    let cases = variants.iter().map(|variant| Case {
                        name: qualified_name(name, &variant.name),
                        fields: (variant.fields.iter())
                            .map(|ty| info.part(ty, args))
                            .collect(),
                        names: variant.names.clone(),
                    });
                    Some(cases.collect())
                }
                TypeKind::Trait(_) => None,
            }
        }
        _ => None,
    }
}

// The values that patterns leave out, or none if only `_` could show them.
fn shown(missing: &[Witness]) -> Vec<String> {
    match missing {
        [Witness::Any] => Vec::new(),
        _ => missing.iter().map(ToString::to_string).collect(),
    }
}

// A case whose fields have no names.
fn case(name: String, fields: Vec<Type>) -> Case {
    Case {
        name,
        fields,
        names: Vec::new(),
    }
}

fn fits(found: &Type, expected: &Type) -> bool {
    match (found, expected) {
        (Type::Array(found), Type::Array(expected)) => fits(found, expected),
        (Type::Map(key, found), Type::Map(expected_key, expected)) => {
            fits(key, expected_key) && fits(found, expected)
        }
        (Type::Tuple(found), Type::Tuple(expected)) => {
            found.len() == expected.len()
                && found
                    .iter()
                    .zip(expected)
                    .all(|(found, expected)| fits(found, expected))
        }
        (Type::Named(name, found), Type::Named(other, expected)) if name == other => found
            .iter()
            .zip(expected)
            .all(|(found, expected)| fits(found, expected)),
        // A function can be passed where a `fn mut` is expected, not the
        // other way. The parameters must be the same, as the caller of the
        // function chooses what it passes to them.
        (
            Type::Fn {
                params: found,
                ret: found_ret,
                mutable: found_mutable,
            },
            Type::Fn {
                params,
                ret,
                mutable,
            },
        ) => {
            let same = |(found, param): (&Type, &Type)| {
                found == param || *found == Type::Error || *param == Type::Error
            };
            (*mutable || !found_mutable)
                && found.len() == params.len()
                && found.iter().zip(params).all(same)
                && fits(found_ret, ret)
        }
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

// `[]` has the type `[_]`, which fits any array type, as `_` fits any type,
// and `Option::None` has `Option<_>`. A variable needs the whole type, so it
// cannot take such a type from its value.
fn has_unknown(ty: &Type) -> bool {
    let unknown = |ty: &Type| *ty == Type::Never || has_unknown(ty);
    match ty {
        Type::Array(element) => unknown(element),
        Type::Map(key, value) => unknown(key) || unknown(value),
        Type::Named(_, args) | Type::Tuple(args) => args.iter().any(unknown),
        Type::Fn { params, ret, .. } => params.iter().any(unknown) || unknown(ret),
        Type::Ref { target, .. } => unknown(target),
        _ => false,
    }
}

// Whether a variable can wait for the unknown parts of `ty`. The parts of a
// function are used to check its body, which is already done.
fn can_wait(ty: &Type) -> bool {
    match ty {
        Type::Fn { .. } => !has_unknown(ty),
        Type::Ref { .. } => false,
        _ => type_parts(ty).into_iter().all(can_wait),
    }
}

// The first part of `ty` that its place does not allow: a key of a map
// without an order, or a type argument that breaks a bound.
fn misplaced(ty: &Type, types: &[TypeInfo]) -> Option<CheckErrorKind> {
    let here = match ty {
        Type::Map(key, _) if !satisfies(key, &Bound::Ord, types, &mut Vec::new()) => {
            Some(CheckErrorKind::CannotOrder((**key).clone()))
        }
        Type::Named(name, args) => (types.iter().find(|info| &info.name == name))
            .and_then(|info| unsatisfied(info, args, types).into_iter().next())
            .map(|(param, bound, ty)| CheckErrorKind::Unsatisfied {
                param: param.to_string(),
                bound,
                ty,
            }),
        _ => None,
    };
    here.or_else(|| (type_parts(ty).into_iter()).find_map(|part| misplaced(part, types)))
}

// Whether the values of `ty` can be compared with `==` for `Bound::Eq`, and
// also with `<` for `Bound::Ord`. Arrays, tuples and structs are ordered by
// their first parts that differ, and enums first by their variants. Maps
// are only compared with `==`.
// `seen` holds the types already being checked, as a type can contain
// itself through an array. Their parts are the same whatever the type
// arguments are, so only the arguments are checked again.
// The parameters of `info` whose bounds `args` do not satisfy, each with its
// bound and its argument.
fn unsatisfied<'a>(
    info: &'a TypeInfo,
    args: &[Type],
    types: &[TypeInfo],
) -> Vec<(&'a str, Bound, Type)> {
    (info.params.iter().zip(args))
        .flat_map(|((param, bounds), arg)| bounds.iter().map(move |b| (param, b, arg)))
        .filter(|(_, bound, arg)| !satisfies(arg, bound, types, &mut Vec::new()))
        .map(|(param, bound, arg)| (param.as_str(), bound.clone(), arg.clone()))
        .collect()
}

// Whether `ty` has the methods of the trait `of`.
fn implements(ty: &Type, of: &str, types: &[TypeInfo]) -> bool {
    // An unknown trait is reported where it is written.
    if trait_methods(of, types).is_none() {
        return true;
    }
    match ty {
        Type::Param { bounds, .. } => {
            (implied(bounds, types).iter()).any(|b| matches!(b, Bound::Trait(t) if t == of))
        }
        Type::Never | Type::Error => true,
        _ => {
            let Some(name) = ty.impl_name() else {
                return false;
            };
            let info = types.iter().find(|info| info.name == of);
            let found =
                info.and_then(|info| (info.impls.iter()).find(|ty| ty.impl_name() == Some(name)));
            let Some(declared) = found else {
                return false;
            };
            // `impl<T: Ord> Shape for Stack<T>` is only for some of the
            // types that `Stack` makes.
            let mut bindings = Vec::new();
            let mut needed = Vec::new();
            bind(declared, ty, &mut bindings);
            bounds(declared, &mut needed);
            fits(ty, &substitute(declared, &bindings))
                && needed.iter().all(|(param, bound)| {
                    (bindings.iter().find(|(name, _)| name == param))
                        .is_none_or(|(_, ty)| satisfies(ty, bound, types, &mut Vec::new()))
                })
        }
    }
}

fn satisfies(ty: &Type, bound: &Bound, types: &[TypeInfo], seen: &mut Vec<String>) -> bool {
    if let Bound::Trait(name) = bound {
        return implements(ty, name, types);
    }
    match ty {
        Type::Fn { .. } => false,
        // `Ord` values can also be compared with `==`.
        Type::Param { bounds, .. } => {
            let bounds = implied(bounds, types);
            bounds.contains(bound) || bounds.contains(&Bound::Ord)
        }
        Type::Ref { .. } | Type::Range => *bound == Bound::Eq,
        Type::Array(element) => satisfies(element, bound, types, seen),
        Type::Map(key, value) => {
            *bound == Bound::Eq
                && satisfies(key, bound, types, seen)
                && satisfies(value, bound, types, seen)
        }
        Type::Tuple(parts) => parts.iter().all(|part| satisfies(part, bound, types, seen)),
        Type::Named(name, args) => {
            if !args.iter().all(|arg| satisfies(arg, bound, types, seen)) {
                return false;
            }
            if seen.contains(name) {
                return true;
            }
            seen.push(name.clone());
            types.iter().find(|s| &s.name == name).is_none_or(|info| {
                info.parts()
                    .into_iter()
                    .all(|part| satisfies(&info.part(part, args), bound, types, seen))
            })
        }
        _ => true,
    }
}

// The values that `break` gives to a `loop`.
struct Breaks {
    hint: Option<Type>,
    // `None` until the first `break`.
    ty: Option<Type>,
}

struct Checker<'a> {
    functions: &'a [(String, Type)],
    methods: &'a [String],
    constants: &'a [String],
    types: &'a [TypeInfo],
    private: &'a Private,
    locals: Vec<Local>,
    ret: Type,
    // In the body of a function, the number of its first locals that are
    // its parameters.
    params: usize,
    // Whether `ret` comes from the values, as in a closure without its
    // return type declared.
    infer_ret: bool,
    // In a closure, the number of its first locals that are copies of the
    // variables around it, and whether it changes one of them.
    captures: usize,
    changes_captures: bool,
    // The type that the place where the next expression goes expects, which
    // a closure takes the types of its parameters from, and a generic
    // function its type arguments. A block, `if` and `match` pass it on to
    // their values, and arrays and tuples to their items.
    hint: Option<Type>,
    diverges: bool,
    // The loops around the code, `None` for one other than `loop`.
    loops: Vec<Option<Breaks>>,
    frames: Vec<Frame>,
    // The loans of a reference that a call returns, while the code that
    // goes on to use it is checked, as the index in `f(&mut a)[i] = v` and
    // the arguments in `f(&mut a).g(x)` are.
    held: Vec<Loan>,
    // The loans of the references passed to a call, and of the value that a
    // method is called on, while the arguments after them are checked.
    // Those can read the places but not change them, as the call has not
    // started to use the references yet: `f(&mut a, a.len())` is allowed,
    // `f(&mut a, { a.push(1); 0 })` is not.
    reserved: Vec<Loan>,
    errors: Vec<CheckError>,
    warnings: Vec<Warning>,
    resolved: Resolved,
}

impl<'a> Checker<'a> {
    fn new(
        functions: &'a [(String, Type)],
        methods: &'a [String],
        constants: &'a [String],
        types: &'a [TypeInfo],
        private: &'a Private,
        locals: Vec<Local>,
        ret: Type,
    ) -> Self {
        Self {
            functions,
            methods,
            constants,
            types,
            private,
            locals,
            ret,
            params: 0,
            infer_ret: false,
            captures: 0,
            changes_captures: false,
            hint: None,
            diverges: false,
            loops: Vec::new(),
            frames: Vec::new(),
            held: Vec::new(),
            reserved: Vec::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
            resolved: Resolved::default(),
        }
    }

    fn error(&mut self, kind: CheckErrorKind, pos: Pos) -> Type {
        self.errors.push(kind.at(pos));
        Type::Error
    }

    // Whether the code at `pos` cannot use `field` of the struct `name`.
    fn hides_field(&self, name: &str, field: &str, pos: Pos) -> bool {
        let file = self.private.fields.get(&qualified_name(name, field));
        file.is_some_and(|&file| file != pos.file)
    }

    fn use_field(&mut self, name: &str, field: &str, pos: Pos) {
        if self.hides_field(name, field, pos) {
            let (field, name) = (field.to_string(), name.to_string());
            self.error(CheckErrorKind::PrivateField { field, name }, pos);
        }
    }

    // `function` is a name such as `Stack::push`, or that of a function
    // outside of `impl`.
    fn use_function(&mut self, function: &str, pos: Pos) {
        if let Some((name, method)) = function.split_once("::")
            && (self.private.methods.get(function)).is_some_and(|&file| file != pos.file)
        {
            let (method, name) = (method.to_string(), name.to_string());
            self.error(CheckErrorKind::PrivateMethod { method, name }, pos);
        }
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
        if let Some(both) = unify(&first, &second) {
            return both;
        }
        self.expect(&first, &second, pos);
        first
    }

    fn function(&mut self, decl: &FnDecl) {
        let params = decl
            .params
            .iter()
            .map(|p| Local::new(&p.name, resolve(&p.ty, self.types), p.mutable, p.pos))
            .collect::<Vec<_>>();
        let ret = resolve(&decl.ret, self.types);
        let types = (params.iter().map(|p| (&p.ty, p.pos))).chain([(&ret, decl.pos)]);
        for (ty, pos) in types {
            if let Type::Ref { target, .. } = ty
                && borrows(target, self.types).is_some()
            {
                self.error(CheckErrorKind::RefToBorrowing((**target).clone()), pos);
            }
        }
        let mut body = Checker::new(
            self.functions,
            self.methods,
            self.constants,
            self.types,
            self.private,
            params,
            ret.clone(),
        );
        body.params = decl.params.len();
        let outer = body.locals.len();
        let ty = body.block_value(&decl.body, outer, Some(ret.clone()));
        body.expect(&ret, &ty, block_value_pos(&decl.body, decl.pos));
        if let Some(value) = &decl.body.expr
            && borrows(&ty, self.types).is_some()
        {
            body.returned(value);
        }
        body.end_scope(0);
        self.absorb(body);
    }

    fn constant(&mut self, decl: &ConstDecl) {
        let errors = self.errors.len();
        self.constant_value(&decl.value);
        if self.errors.len() > errors {
            return;
        }
        let ty = resolve(&decl.ty, self.types);
        let mut value = Checker::new(
            self.functions,
            self.methods,
            self.constants,
            self.types,
            self.private,
            Vec::new(),
            Type::Unit,
        );
        value.hint = Some(ty.clone());
        let found = value.expr(&decl.value);
        value.expect(&ty, &found, value_pos(&decl.value));
        self.absorb(value);
    }

    // Reports what runs code of the program or needs a variable, as the
    // values of constants are found before the program starts.
    fn constant_value(&mut self, value: &Expr) {
        let what = match &value.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Char(_) => return,
            ExprKind::Var(name) => {
                let is_fn = self.functions.iter().any(|(f, _)| f == name);
                if !is_fn || self.is_constant(name) || self.is_variant(name) {
                    return;
                }
                "use functions"
            }
            ExprKind::Call { callee, args } => match &callee.kind {
                ExprKind::Var(name) if self.is_variant(name) => {
                    args.iter().for_each(|arg| self.constant_value(arg));
                    return;
                }
                _ => "call functions",
            },
            ExprKind::Unary { operand, .. } | ExprKind::Formatted { value: operand, .. } => {
                return self.constant_value(operand);
            }
            ExprKind::Binary { left, rest } => {
                self.constant_value(left);
                rest.iter().for_each(|(_, _, e)| self.constant_value(e));
                return;
            }
            ExprKind::Logical { left, rest } => {
                self.constant_value(left);
                rest.iter().for_each(|(_, _, e)| self.constant_value(e));
                return;
            }
            ExprKind::Array(items) | ExprKind::Tuple(items) | ExprKind::Interp(items) => {
                items.iter().for_each(|item| self.constant_value(item));
                return;
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    self.constant_value(key);
                    self.constant_value(value);
                }
                return;
            }
            ExprKind::Struct { fields, base, .. } => {
                fields.iter().for_each(|(_, _, e)| self.constant_value(e));
                base.iter().for_each(|base| self.constant_value(base));
                return;
            }
            ExprKind::Range { start, end, .. } => {
                self.constant_value(start);
                self.constant_value(end);
                return;
            }
            ExprKind::Access { target, path } => {
                self.constant_value(target);
                for (pos, step) in path {
                    if matches!(step, Access::Method { .. }) {
                        self.error(CheckErrorKind::ConstantValue("call functions"), *pos);
                        return;
                    }
                    step.exprs().for_each(|e| self.constant_value(e));
                }
                return;
            }
            ExprKind::Closure { .. } => "use closures",
            ExprKind::Ref { .. } | ExprKind::Deref(_) => "use references",
            ExprKind::Block(_) => "use blocks",
            ExprKind::If { .. } | ExprKind::IfLet { .. } => "use 'if'",
            ExprKind::Match { .. } => "use 'match'",
            ExprKind::While { .. }
            | ExprKind::WhileLet { .. }
            | ExprKind::Loop(_)
            | ExprKind::For { .. } => "use loops",
            ExprKind::Assign { .. }
            | ExprKind::AssignParts { .. }
            | ExprKind::AssignThrough { .. } => "change variables",
            ExprKind::Try(_) | ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue => {
                "leave its place"
            }
        };
        self.error(CheckErrorKind::ConstantValue(what), value.pos);
    }

    fn is_variant(&self, name: &str) -> bool {
        (self.types.iter()).any(|info| info.variants().iter().any(|(variant, _)| variant == name))
    }

    fn is_constant(&self, name: &str) -> bool {
        self.constants.iter().any(|constant| constant == name)
            && !self.locals.iter().any(|local| local.name == name)
    }

    // What checking a body of its own found.
    fn absorb(&mut self, body: Checker) {
        self.errors.extend(body.errors);
        self.warnings.extend(body.warnings);
        self.resolved.fields.extend(body.resolved.fields);
        self.resolved.methods.extend(body.resolved.methods);
        self.resolved.closures.extend(body.resolved.closures);
        (self.resolved.changing_calls).extend(body.resolved.changing_calls);
        self.resolved.loops.extend(body.resolved.loops);
        self.resolved.tries.extend(body.resolved.tries);
        self.resolved.slices.extend(body.resolved.slices);
        self.resolved.keys.extend(body.resolved.keys);
        self.resolved.appends.extend(body.resolved.appends);
        (self.resolved.temporaries).extend(body.resolved.temporaries);
        self.resolved.ref_calls.extend(body.resolved.ref_calls);
        (self.resolved.ref_fields).extend(body.resolved.ref_fields);
        (self.resolved.ref_params).extend(body.resolved.ref_params);
        (self.resolved.borrowing_calls).extend(body.resolved.borrowing_calls);
    }

    // `expr` where a value of type `expected` goes.
    fn expr_for(&mut self, expr: &Expr, expected: &Type) -> Type {
        self.hint = Some(expected.clone());
        self.expr_or_ref(expr)
    }

    // The body of a closure sees the variables around it, each through a
    // copy made with the closure. Those it uses are captured, as long as
    // they do not hold a reference that the closure could outlive. A
    // closure that changes a copy is a `fn mut`, and keeps the change for
    // its next call. A parameter without its type takes it from
    // `hints`, if that type is known in full there. The closure sees the
    // first `outer` locals, those declared before it.
    #[allow(clippy::too_many_arguments)]
    fn closure(
        &mut self,
        params: &[Param],
        ret: Option<&Type>,
        body: &Expr,
        pos: Pos,
        outer: usize,
        hints: &[Type],
        hinted_ret: Option<Type>,
    ) -> Type {
        let mut locals: Vec<Local> = (self.locals[..outer].iter())
            .map(|local| Local {
                used: false,
                assigned: false,
                ..local.clone()
            })
            .collect();
        let mut types = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let hint = hints
                .get(i)
                .filter(|ty| **ty != Type::Never && !has_unknown(ty));
            let ty = match hint {
                _ if p.ty != Type::Never => resolve(&p.ty, self.types),
                Some(hint) => hint.clone(),
                None => {
                    let kind = CheckErrorKind::CannotInferParam(p.name.clone());
                    self.error(kind, p.pos)
                }
            };
            if matches!(ty, Type::Ref { .. }) {
                self.resolved.ref_params.insert(p.pos);
            }
            locals.push(Local::new(&p.name, ty.clone(), p.mutable, p.pos));
            types.push(ty);
        }
        let declared = ret.map(|ty| resolve(ty, self.types));
        let first = declared.clone().unwrap_or(Type::Never);
        let mut inner = Checker::new(
            self.functions,
            self.methods,
            self.constants,
            self.types,
            self.private,
            locals,
            first,
        );
        inner.infer_ret = declared.is_none();
        inner.captures = outer;
        inner.hint = declared.clone().or(hinted_ret);
        let found = inner.expr(body);
        let ret = match declared {
            Some(ret) => {
                inner.expect(&ret, &found, value_pos(body));
                ret
            }
            None => {
                let returned = inner.ret.clone();
                inner.join(returned, found, value_pos(body))
            }
        };
        inner.end_scope(outer);
        let mut captures = Vec::new();
        let mutable = inner.changes_captures;
        for (local, copy) in self.locals.iter_mut().zip(&inner.locals) {
            if local.pending.is_some() && copy.pending.is_none() {
                local.ty = copy.ty.clone();
                local.pending = None;
            }
            if local.waits.is_some() {
                local.ty = copy.ty.clone();
                local.waits = copy.waits;
            }
            // A copy can only change if the variable is `mut`, so it needs
            // to be.
            local.assigned |= copy.assigned;
            local.used |= copy.used;
            if copy.used || copy.assigned {
                captures.push((local.name.clone(), local.ty.clone()));
            }
        }
        self.absorb(inner);
        for (name, ty) in &captures {
            if borrows(ty, self.types).is_some() {
                self.error(CheckErrorKind::CaptureRef(name.clone()), pos);
            }
        }
        let names = captures.into_iter().map(|(name, _)| name).collect();
        self.resolved.closures.insert(pos, names);
        Type::Fn {
            params: types,
            ret: Box::new(ret),
            mutable,
        }
    }

    // Checks a block: `stmts` and `expr`, its value, which goes where `hint`
    // is expected. `outer` is the number of locals declared outside of it.
    // The top level of the REPL is one block over all of its lines.
    fn stmts(
        &mut self,
        stmts: &[Stmt],
        expr: Option<&Expr>,
        outer: usize,
        hint: Option<Type>,
    ) -> Option<Type> {
        // The last statement that mentions each name, where `stmts.len()`
        // stands for `expr`.
        let mut last: Vec<(String, Option<usize>)> = Vec::new();
        let mut frame = |checker: &Self, i: usize| {
            let mut frame = Frame {
                start: checker.locals.len(),
                here: Vec::new(),
                after: Vec::new(),
            };
            for h in checker.holders() {
                let name = &checker.locals[h].name;
                let k = match last.iter().find(|(n, _)| n == name) {
                    Some((_, k)) => *k,
                    None => {
                        let k = match expr {
                            Some(e) if e.mentions(name) => Some(stmts.len()),
                            _ => stmts.iter().rposition(|s| s.mentions(name)),
                        };
                        last.push((name.clone(), k));
                        k
                    }
                };
                if k.is_some_and(|k| k >= i) {
                    frame.here.push(h);
                }
                if k.is_some_and(|k| k > i) {
                    frame.after.push(h);
                }
            }
            frame
        };
        for (i, stmt) in stmts.iter().enumerate() {
            let f = frame(self, i);
            self.frames.push(f);
            match stmt {
                Stmt::Let {
                    name,
                    mutable,
                    ty,
                    value,
                    pos,
                } => {
                    if ty.is_none()
                        && let ExprKind::Closure { params, .. } = &value.kind
                        && params.iter().any(|p| p.ty == Type::Never)
                    {
                        let mut local = Local::new(name, Type::Error, *mutable, *pos);
                        local.pending = Some(value.clone());
                        self.locals.push(local);
                        self.frames.pop();
                        continue;
                    }
                    self.hint = ty.as_ref().map(|ty| resolve(ty, self.types));
                    let found = self.value(value);
                    let waits = ty.is_none()
                        && has_unknown(&found)
                        && can_wait(&found)
                        && borrows(&found, self.types).is_none();
                    let ty = if waits {
                        found
                    } else {
                        self.let_type(ty.as_ref(), found, value)
                    };
                    let mut local = Local::new(name, ty, *mutable, *pos);
                    local.waits = waits.then(|| value_pos(value));
                    local.block = Some(outer);
                    if borrows(&local.ty, self.types).is_some()
                        && let Some(loans) = self.loans_of(value)
                    {
                        local.loans = loans;
                    }
                    self.locals.push(local);
                }
                Stmt::LetPattern {
                    pattern,
                    ty,
                    value,
                    else_branch,
                } => {
                    // With `else` it reads through a reference, as `if let`
                    // does.
                    let found = match else_branch {
                        Some(_) => self.scrutinee(value),
                        None => self.expr(value),
                    };
                    let ty = self.let_type(ty.as_ref(), found, value);
                    let start = self.locals.len();
                    if let Some(else_branch) = else_branch {
                        self.refutable(pattern, &ty, "let else");
                        // The variables have no values in `else`.
                        let bound = self.locals.split_off(start);
                        self.leaving(else_branch);
                        self.locals.extend(bound);
                    } else {
                        self.irrefutable(pattern, &ty);
                    }
                    for local in &mut self.locals[start..] {
                        local.block = Some(outer);
                    }
                }
                // A reference given to a variable of this block by one of
                // its statements no longer leads to the place it led to.
                Stmt::Expr(Expr {
                    kind:
                        ExprKind::Assign {
                            name,
                            deref: false,
                            path,
                            op: None,
                            value,
                        },
                    pos,
                }) if path.is_empty()
                    && let Some(i) = self.ref_local(name)
                    && i >= outer =>
                {
                    self.reassign(i, value, *pos, true);
                }
                Stmt::Expr(expr) => {
                    let found = self.expr(expr);
                    if matches!(found, Type::Named(name, _) if name == RESULT) {
                        let warning = WarningKind::UnusedResult.at(value_pos(expr));
                        self.warnings.push(warning);
                    }
                }
                Stmt::Const(_)
                | Stmt::Fn(_)
                | Stmt::Struct(_)
                | Stmt::Enum(_)
                | Stmt::Impl(_)
                | Stmt::Trait(_)
                | Stmt::Test(_) => {}
            }
            self.frames.pop();
        }
        let expr = expr?;
        let f = frame(self, stmts.len());
        self.frames.push(f);
        // A block gives a reference where one is expected, though only the
        // body of a function passes it on.
        let wants_ref = hint
            .as_ref()
            .is_some_and(|ty| borrows(ty, self.types).is_some());
        self.hint = hint;
        let ty = if wants_ref {
            self.value(expr)
        } else {
            self.expr(expr)
        };
        self.frames.pop();
        Some(ty)
    }

    // The locals that hold references and that a name can lead to, as no
    // later one takes it.
    fn holders(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.locals.len())
            .filter(|&h| borrows(&self.locals[h].ty, self.types).is_some() && self.visible(h))
    }

    fn visible(&self, h: usize) -> bool {
        let name = &self.locals[h].name;
        !self.locals[h + 1..].iter().any(|l| &l.name == name)
    }

    // A frame for a loop or an arm, where each local that `code` mentions
    // is in use all along.
    fn frame_where(&self, code: impl Fn(&str) -> bool) -> Frame {
        let here: Vec<usize> = self
            .holders()
            .filter(|&h| code(&self.locals[h].name))
            .collect();
        Frame {
            start: self.locals.len(),
            after: here.clone(),
            here,
        }
    }

    // Whether the loans of the local `h` are still in use.
    fn in_use(&self, h: usize) -> bool {
        let last = self.frames.len().wrapping_sub(1);
        (self.locals[h].pinned && self.visible(h))
            || self.frames.iter().enumerate().any(|(k, frame)| {
                let live = if k == last { &frame.here } else { &frame.after };
                h < frame.start && live.contains(&h)
            })
    }

    // The type that `let` gives its variables: the declared one, or else the
    // type of the value, which has to be known in full.
    fn let_type(&mut self, declared: Option<&Type>, found: Type, value: &Expr) -> Type {
        match declared {
            Some(ty) => {
                let ty = resolve(ty, self.types);
                self.expect(&ty, &found, value_pos(value));
                ty
            }
            None if has_unknown(&found) => {
                self.error(CheckErrorKind::CannotInfer(found), value_pos(value))
            }
            None => found,
        }
    }

    // The loans of `let r = &a.x`: `a.x`, and the places `a` leads to, as
    // `r` leads there through `a`. `None` for a value in no variable.
    fn loans_of(&self, value: &Expr) -> Option<Vec<Loan>> {
        Some(self.through(self.places(value)?))
    }

    // The places, and those that the references in them lead to.
    fn through(&self, places: Vec<Loan>) -> Vec<Loan> {
        let through = |loan: Loan| {
            let mut loans = self.locals[loan.var].loans.clone();
            loans.push(loan);
            loans
        };
        places.into_iter().flat_map(through).collect()
    }

    // The places that a reference leads to right away: the one that `&a.x`,
    // `r` or `&mut *r` borrows, and for a call that returns a reference,
    // those that the references it takes lead to, including the receiver
    // of a method with `&self`. A struct with references leads where they
    // do, and `w.r` borrows the field `r` of `w`. `None` for a value in no
    // variable.
    fn places(&self, value: &Expr) -> Option<Vec<Loan>> {
        let pos = value.pos;
        match &value.kind {
            _ if self.resolved.temporaries.contains(&pos) => None,
            ExprKind::Ref { target, mutable } => {
                let (var, path) = place_of(target)?;
                Some(Vec::from_iter(self.loan(var, path, *mutable, pos)))
            }
            ExprKind::Var(name) => {
                let i = self.ref_local(name)?;
                let mutable = borrows(&self.locals[i].ty, self.types)?;
                let loan = match self.locals[i].ty {
                    Type::Ref { .. } => self.loan(name, &[], mutable, pos),
                    _ => self.loan_through(name, &[], mutable, pos),
                };
                Some(Vec::from_iter(loan))
            }
            ExprKind::Call { args, .. } if self.gives_loans(pos) => Some(self.arg_places(args)),
            ExprKind::Struct { fields, base, .. } => {
                let values = fields.iter().map(|(_, _, value)| value);
                let places = values.chain(base.as_deref()).filter_map(|v| self.places(v));
                Some(places.flatten().collect())
            }
            ExprKind::Access { target, path } => match path.as_slice() {
                [(field_pos, Access::Field(_))] => {
                    let mutable = *self.resolved.ref_fields.get(field_pos)?;
                    match &target.kind {
                        ExprKind::Var(var) => {
                            Some(Vec::from_iter(self.loan(var, path, mutable, *field_pos)))
                        }
                        _ => self.places(target),
                    }
                }
                _ => self.method_places(target, path),
            },
            _ => None,
        }
    }

    // Whether the call at `pos` returns a reference or a struct with them.
    fn gives_loans(&self, pos: Pos) -> bool {
        self.resolved.ref_calls.contains(&pos) || self.resolved.borrowing_calls.contains(&pos)
    }

    // `places` for a call of the method that `path` ends with, whose
    // receiver is `target` followed by the rest of `path`: a place in a
    // variable, or a reference that a call returns.
    fn method_places(&self, target: &Expr, path: &[(Pos, Access)]) -> Option<Vec<Loan>> {
        let ((method_pos, Access::Method { args, .. }), before) = path.split_last()? else {
            return None;
        };
        if !self.gives_loans(*method_pos) {
            return None;
        }
        let mut places = self.arg_places(args);
        let Some(mutable) = self.borrowed_receiver(*method_pos) else {
            return Some(places);
        };
        let place = before
            .iter()
            .all(|(_, step)| matches!(step, Access::Index(_) | Access::Field(_)));
        match &target.kind {
            ExprKind::Var(var) if place => {
                places.extend(self.loan(var, before, mutable, *method_pos))
            }
            _ => places.extend(self.returned_places(target, before)?),
        }
        Some(places)
    }

    // The places behind the reference that `target` followed by `path`
    // gives, if it is a call, or a field of a struct that a call returns.
    // Nothing for another value.
    fn returned_places(&self, target: &Expr, path: &[(Pos, Access)]) -> Option<Vec<Loan>> {
        match path.split_last() {
            None => self.places(target),
            Some(((_, Access::Method { .. }), _)) => self.method_places(target, path),
            Some(((pos, Access::Field(_)), before))
                if self.resolved.ref_fields.contains_key(pos) =>
            {
                self.returned_places(target, before)
            }
            Some(_) => Some(Vec::new()),
        }
    }

    // The places that the references among `args` lead to.
    fn arg_places(&self, args: &[Expr]) -> Vec<Loan> {
        args.iter()
            .filter_map(|arg| self.places(arg))
            .flatten()
            .collect()
    }

    // Whether the method at `pos` borrows the value it is called on, with
    // `&mut self` or `&self`.
    fn borrowed_receiver(&self, pos: Pos) -> Option<bool> {
        let name = match self.resolved.methods.get(&pos)? {
            Method::User { name, borrow: true } => name,
            Method::Trait { borrow, .. } => return *borrow,
            _ => return None,
        };
        let (_, callee) = self.functions.iter().rev().find(|(f, _)| f == name)?;
        match callee {
            Type::Fn { params, .. } => match params.first()? {
                Type::Ref { mutable, .. } => Some(*mutable),
                _ => None,
            },
            _ => None,
        }
    }

    // A reference that a function returns can only lead where its
    // reference parameters lead, as its other variables end with the call.
    // A variable of the function that holds a reference leads there too,
    // unless it borrows a value that is in no variable, which it then keeps.
    fn returned(&mut self, value: &Expr) {
        let Some(loans) = self.loans_of(value) else {
            self.error(CheckErrorKind::ReturnedBorrow(None), value_pos(value));
            return;
        };
        let ends = loans.iter().find_map(|loan| {
            let local = &self.locals[loan.var];
            match local.ty {
                _ if loan.var < self.params && matches!(local.ty, Type::Ref { .. }) => None,
                Type::Ref { .. } if local.loans.is_empty() => Some((None, loan.pos)),
                Type::Ref { .. } => None,
                _ if loan.through_ref => None,
                _ => Some((Some(loan.name.clone()), loan.pos)),
            }
        });
        if let Some((name, pos)) = ends {
            self.error(CheckErrorKind::ReturnedBorrow(name), pos);
        }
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
            through_ref: (path.first())
                .is_some_and(|(p, _)| self.resolved.ref_fields.contains_key(p)),
        })
    }

    // A loan of the places that the references in the struct in `name`
    // lead to, which a copy of the struct holds.
    fn loan_through(
        &self,
        name: &str,
        path: &[(Pos, Access)],
        mutable: bool,
        pos: Pos,
    ) -> Option<Loan> {
        let mut loan = self.loan(name, path, mutable, pos)?;
        loan.through_ref = true;
        Some(loan)
    }

    // A place cannot be used in a way that a reference held to it forbids:
    // nothing but that reference uses a place behind a `&mut`, and nothing
    // changes a place behind a `&`.
    fn use_place(&mut self, name: &str, path: &[(Pos, Access)], how: Use, pos: Pos) {
        let changes = matches!(how, Use::Write | Use::Borrow { mutable: true });
        let Some(place) = self.loan(name, path, changes, pos) else {
            return;
        };
        let held = (0..self.locals.len())
            .filter(|&h| self.in_use(h))
            .flat_map(|h| &self.locals[h].loans)
            .chain(&self.held)
            .chain(self.reserved.iter().filter(|_| changes))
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

    // `let`, `=` and `return` can take a reference made by `&`, one in a
    // variable or one that a call returns, as in `let r = &a;`, though not
    // one that is the value of a block or another expression.
    // The same goes for a struct with references, and for a reference in a
    // field, as in `let r = w.r;`.
    fn value(&mut self, value: &Expr) -> Type {
        match &value.kind {
            ExprKind::Ref { .. }
            | ExprKind::Call { .. }
            | ExprKind::Access { .. }
            | ExprKind::Struct { .. } => self.expr_or_ref(value),
            ExprKind::Var(name) if self.ref_local(name).is_some() => self.expr_or_ref(value),
            _ => self.expr(value),
        }
    }

    // The local `name` if it holds a reference or a struct with them.
    fn ref_local(&self, name: &str) -> Option<usize> {
        let i = self.locals.iter().rposition(|local| local.name == name)?;
        borrows(&self.locals[i].ty, self.types).map(|_| i)
    }

    // `r = &mut b` or `r = s`, which points the variable `r`, the local `i`,
    // at another place. Its loans become those of the new reference if
    // `replace`, which a statement of the block that declares `r` does, and
    // otherwise, as `r` may still lead to the old place, add to them. A
    // reference may lead to variables declared before it or in its block.
    fn reassign(&mut self, i: usize, value: &Expr, pos: Pos, replace: bool) {
        let found = self.value(value);
        let name = self.locals[i].name.clone();
        self.changes_captures |= i < self.captures;
        let ty = self.locals[i].ty.clone();
        self.locals[i].assigned = true;
        if borrows(&found, self.types).is_none() {
            self.expect(&ty, &found, value_pos(value));
            return;
        }
        if !self.locals[i].mutable {
            self.error(CheckErrorKind::AssignToImmutable(name.clone()), pos);
        }
        self.expect(&ty, &found, value_pos(value));
        self.use_place(&name, &[], Use::Write, pos);
        let loans = match self.loans_of(value) {
            Some(loans) => loans,
            None if matches!(value.kind, ExprKind::Ref { .. }) => {
                let kind = CheckErrorKind::OutlivedBorrow {
                    borrowed: None,
                    holder: name,
                };
                self.error(kind, value_pos(value));
                return;
            }
            None => Vec::new(),
        };
        let block = self.locals[i].block;
        let outlived = loans
            .iter()
            .find(|loan| loan.var > i && (block.is_none() || self.locals[loan.var].block != block));
        if let Some(loan) = outlived {
            let kind = CheckErrorKind::OutlivedBorrow {
                borrowed: Some(loan.name.clone()),
                holder: name,
            };
            self.error(kind, loan.pos);
            return;
        }
        let local = &mut self.locals[i];
        if replace {
            local.loans = loans;
        } else {
            local.loans.extend(loans);
        }
    }

    fn block(&mut self, block: &Block) -> Type {
        self.block_for(block, None)
    }

    // A block whose value goes where `hint` is expected.
    fn block_for(&mut self, block: &Block, hint: Option<Type>) -> Type {
        let outer = self.locals.len();
        let ty = self.block_value(block, outer, hint);
        self.end_scope(outer);
        ty
    }

    // The type of a block, whose scope the caller ends.
    fn block_value(&mut self, block: &Block, outer: usize, hint: Option<Type>) -> Type {
        match self.stmts(&block.stmts, block.expr.as_deref(), outer, hint) {
            Some(ty) => ty,
            None if self.diverges => Type::Never,
            None => Type::Unit,
        }
    }

    fn end_scope(&mut self, outer: usize) {
        self.settle_all(outer);
        let ended = self.locals.split_off(outer);
        self.warnings.extend(ended.iter().flat_map(Local::warnings));
    }

    fn local(&mut self, name: &str) -> Option<&mut Local> {
        let i = self.locals.iter().rposition(|local| local.name == name)?;
        self.settle(i, &[], None);
        Some(&mut self.locals[i])
    }

    // The local `name` if it holds a closure that is not checked yet.
    fn pending(&self, name: &str) -> Option<usize> {
        let i = self.locals.iter().rposition(|local| local.name == name)?;
        self.locals[i].pending.is_some().then_some(i)
    }

    // Checks the closure in the local `i`, if it is not checked yet, with
    // the types of its parameters from `hints`.
    fn settle(&mut self, i: usize, hints: &[Type], hinted_ret: Option<Type>) {
        let Some(closure) = self.locals[i].pending.take() else {
            return;
        };
        let ExprKind::Closure { params, ret, body } = &closure.kind else {
            unreachable!("only a closure waits for the types of its parameters");
        };
        let ty = self.closure(
            params,
            ret.as_ref(),
            body,
            closure.pos,
            i,
            hints,
            hinted_ret,
        );
        self.locals[i].ty = ty;
    }

    // A closure that nothing used is checked as it is, so a parameter
    // without its type is an error. So is a variable whose type no code gave
    // in full.
    fn settle_all(&mut self, outer: usize) {
        for i in outer..self.locals.len() {
            self.settle(i, &[], None);
        }
        for i in outer..self.locals.len() {
            if let Some(pos) = self.locals[i].waits.take() {
                let ty = std::mem::replace(&mut self.locals[i].ty, Type::Error);
                self.error(CheckErrorKind::CannotInfer(ty), pos);
            }
        }
    }

    // The local `name` if a part of its type is unknown.
    fn waiting(&self, name: &str) -> Option<usize> {
        let i = self.locals.iter().rposition(|local| local.name == name)?;
        self.locals[i].waits.is_some().then_some(i)
    }

    // Gives the local `i` the parts of its type that are unknown, from the
    // type `found` of a value at `pos` that goes to the place `path` in it.
    fn fill(&mut self, i: usize, path: &[(Pos, Access)], found: &Type, pos: Pos) {
        let ty = self.locals[i].ty.clone();
        let filled = match self.filled(&ty, path, found) {
            Ok(filled) => filled,
            Err(expected) => {
                self.expect(&expected, found, pos);
                self.give_up(i);
                return;
            }
        };
        let filled = match misplaced(&filled, self.types) {
            Some(kind) => self.error(kind, pos),
            None => filled,
        };
        let local = &mut self.locals[i];
        if !has_unknown(&filled) {
            local.waits = None;
        }
        local.ty = filled;
    }

    // An error about the local `i` is reported, so its type is not needed.
    fn give_up(&mut self, i: usize) {
        self.locals[i].waits = None;
        self.locals[i].ty = Type::Error;
    }

    // `ty` with the unknown parts of the place `path` in it from `found`, or
    // the type of the place, if `found` does not fit it.
    fn filled(&self, ty: &Type, path: &[(Pos, Access)], found: &Type) -> Result<Type, Type> {
        let Some(((_, step), rest)) = path.split_first() else {
            return unify(ty, found).ok_or_else(|| ty.clone());
        };
        Ok(match (ty, step) {
            (Type::Array(element), Access::Index(_)) => {
                Type::Array(Box::new(self.filled(element, rest, found)?))
            }
            (Type::Map(key, value), Access::Index(_)) => {
                Type::Map(key.clone(), Box::new(self.filled(value, rest, found)?))
            }
            (Type::Tuple(parts), Access::Field(field)) => {
                let mut parts = parts.clone();
                if let Some(part) = field.parse().ok().and_then(|i: usize| parts.get_mut(i)) {
                    *part = self.filled(part, rest, found)?;
                }
                Type::Tuple(parts)
            }
            (Type::Named(name, args), Access::Field(field)) => {
                let info = self.types.iter().find(|info| &info.name == name);
                let Some((info, TypeKind::Struct(fields))) = info.map(|info| (info, &info.kind))
                else {
                    return Ok(ty.clone());
                };
                let Some((_, declared)) = fields.iter().find(|(n, _)| n == field) else {
                    return Ok(ty.clone());
                };
                let part = self.filled(&info.part(declared, args), rest, found)?;
                let mut bindings = Vec::new();
                bind(&info.generic(), ty, &mut bindings);
                bind(declared, &part, &mut bindings);
                let whole = substitute(declared, &bindings);
                unify(&whole, &part).ok_or(whole)?;
                substitute(&info.generic(), &bindings)
            }
            // The step is an error, already reported.
            _ => ty.clone(),
        })
    }

    // The local `i` is used at `pos` in a way that needs the unknown part
    // of `ty`, the type of a place in it.
    fn too_early(&mut self, i: usize, ty: Type, pos: Pos) -> Type {
        let local = &mut self.locals[i];
        let Some(value) = local.waits.take() else {
            // Another part of the expression filled it in or reported it.
            return match local.ty {
                Type::Error => Type::Error,
                _ => self.error(CheckErrorKind::CannotInfer(ty), pos),
            };
        };
        let kind = CheckErrorKind::UsedTooEarly {
            ty: std::mem::replace(&mut local.ty, Type::Error),
            name: local.name.clone(),
            used: pos,
        };
        self.error(kind, value)
    }

    // The type `ty` of a place in the local `i`, which waited for a part of
    // its type before the place was checked.
    fn known(&mut self, i: Option<usize>, ty: Type, pos: Pos) -> Type {
        match i {
            Some(i) if ty == Type::Never || has_unknown(&ty) => self.too_early(i, ty, pos),
            _ => ty,
        }
    }

    // `value` goes where `expected` is, which gives its type to a variable
    // that waits for it. Other values are checked on their own.
    fn hint_waiting(&mut self, value: &Expr, expected: &Type) {
        if let ExprKind::Var(name) = &value.kind
            && self.waiting(name).is_some()
        {
            self.hint = Some(expected.clone());
        }
    }

    // The type of a variable, or of a declared function together with `true`.
    fn lookup(&mut self, name: &str) -> Option<(Type, bool)> {
        if let Some(local) = self.local(name) {
            local.used = true;
            return Some((local.ty.clone(), false));
        }
        let (_, ty) = self.functions.iter().rfind(|(n, _)| n == name)?;
        Some((ty.clone(), true))
    }

    // A reference can only be passed as an argument, taken by `let`, or read
    // through, as in `*r`, `r.x`, `print(r)` and `for x in r`, so only those
    // places check it with `expr_or_ref`.
    fn expr(&mut self, expr: &Expr) -> Type {
        let ty = self.expr_or_ref(expr);
        self.as_value(ty, expr)
    }

    // A value that `print` or a string writes or that `for` goes over, which
    // can be behind a reference.
    fn value_behind(&mut self, expr: &Expr) -> Type {
        let ty = auto_deref(self.expr_or_ref(expr));
        self.as_value(ty, expr)
    }

    fn as_value(&mut self, ty: Type, expr: &Expr) -> Type {
        match ty {
            Type::Ref { .. } => self.error(CheckErrorKind::RefAsValue, value_pos(expr)),
            ty if borrows(&ty, self.types).is_some() => {
                self.error(CheckErrorKind::BorrowingAsValue(ty), value_pos(expr))
            }
            ty => ty,
        }
    }

    fn expr_or_ref(&mut self, expr: &Expr) -> Type {
        let pos = expr.pos;
        let hint = self.hint.take();
        match &expr.kind {
            ExprKind::Int(_) => Type::Int,
            ExprKind::Float(_) => Type::Float,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Str(_) => Type::Str,
            ExprKind::Char(_) => Type::Char,
            ExprKind::Var(name) => {
                let waiting = self.waiting(name);
                if let (Some(i), Some(hint)) = (waiting, &hint) {
                    if unify(&self.locals[i].ty, hint).is_none() {
                        // The place that expects `hint` reports it.
                        let ty = self.variable(name, &[], pos, None);
                        self.give_up(i);
                        return ty;
                    }
                    self.fill(i, &[], hint, pos);
                }
                let ty = self.variable(name, &[], pos, hint);
                self.known(waiting, ty, pos)
            }
            ExprKind::Call { callee, args } => {
                let ExprKind::Var(name) = &callee.kind else {
                    let ty = self.expr(callee);
                    self.changing_call(callee, &ty, pos);
                    let name = ty.to_string();
                    let ty = self.call(&name, ty, args, pos, None, &[]);
                    return self.finish_call(ty, Vec::new(), args, pos);
                };
                // A closure that waits for the types of its parameters takes
                // those of the arguments.
                let args_found = self.pending(name).map(|i| {
                    let outer = self.reserved.len();
                    let found: Vec<Type> = (args.iter())
                        .map(|arg| {
                            let ty = self.expr_or_ref(arg);
                            self.reserve(arg);
                            ty
                        })
                        .collect();
                    self.reserved.truncate(outer);
                    self.settle(i, &found, None);
                    found
                });
                let (ty, declared) = match self.lookup(name) {
                    Some((ty, declared)) => {
                        self.use_function(name, pos);
                        self.use_place(name, &[], Use::Read, pos);
                        // A function in a `&` or `&mut` is called through it.
                        let ty = match ty {
                            Type::Ref { target, .. } if matches!(*target, Type::Fn { .. }) => {
                                *target
                            }
                            ty => ty,
                        };
                        self.changing_call(callee, &ty, pos);
                        (ty, declared)
                    }
                    None if name == PRINT || name == EPRINT => return self.print(name, args, pos),
                    None if name == READ_LINE => return self.read_line(args, pos),
                    None if name == ARGS => return self.program_args(args, pos),
                    None if name == PANIC => return self.panic(args, pos),
                    None if name == EXIT => return self.exit(args, pos),
                    None if name == ASSERT => return self.assert(args, pos),
                    None if name == READ_FILE => {
                        self.str_args(READ_FILE, 1, args, pos);
                        return Type::Named(RESULT.to_string(), vec![Type::Str, Type::Str]);
                    }
                    None if [WRITE_FILE, APPEND_FILE, RENAME].contains(&name.as_str()) => {
                        self.str_args(name, 2, args, pos);
                        return Type::Named(RESULT.to_string(), vec![Type::Unit, Type::Str]);
                    }
                    None if [MAKE_DIR, REMOVE_FILE, REMOVE_DIR].contains(&name.as_str()) => {
                        self.str_args(name, 1, args, pos);
                        return Type::Named(RESULT.to_string(), vec![Type::Unit, Type::Str]);
                    }
                    None if name == RANDOM_SEED => {
                        self.str_args(RANDOM_SEED, 0, args, pos);
                        return Type::Int;
                    }
                    None if name == NOW => {
                        self.str_args(NOW, 0, args, pos);
                        return Type::Int;
                    }
                    None if name == CLOCK => {
                        self.str_args(CLOCK, 0, args, pos);
                        return Type::Float;
                    }
                    None if name == SLEEP => {
                        if let [seconds] = &args[..] {
                            let found = self.expr(seconds);
                            self.expect(&Type::Float, &found, value_pos(seconds));
                        } else {
                            self.builtin_args(SLEEP, 1, args, pos);
                        }
                        return Type::Unit;
                    }
                    None if name == LIST_DIR => {
                        self.str_args(LIST_DIR, 1, args, pos);
                        let names = Type::Array(Box::new(Type::Str));
                        return Type::Named(RESULT.to_string(), vec![names, Type::Str]);
                    }
                    None if name == IS_DIR || name == EXISTS => {
                        self.str_args(name, 1, args, pos);
                        return Type::Bool;
                    }
                    None => {
                        let kind = CheckErrorKind::UndefinedFunction(name.clone());
                        (self.undefined(name, kind, pos), false)
                    }
                };
                let ty = match args_found {
                    Some(found) => self.call_found(name, ty, args, &found, pos),
                    None => {
                        let mut bindings = Vec::new();
                        let bindings = declared.then_some(&mut bindings);
                        let mut found = Vec::new();
                        bounds(&ty, &mut found);
                        self.call(name, ty, args, pos, bindings, &found)
                    }
                };
                self.finish_call(ty, Vec::new(), args, pos)
            }
            ExprKind::Unary { op, operand } => {
                let found = self.expr(operand);
                let ty = match op {
                    UnaryOp::Neg if found == Type::Float => Type::Float,
                    UnaryOp::Neg | UnaryOp::Flip => Type::Int,
                    UnaryOp::Not => Type::Bool,
                };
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
            ExprKind::Range { start, end, .. } => {
                for bound in [start, end] {
                    let found = self.expr(bound);
                    self.expect(&Type::Int, &found, value_pos(bound));
                }
                Type::Range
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
            ExprKind::Interp(parts) => {
                for part in parts {
                    self.value_behind(part);
                }
                Type::Str
            }
            ExprKind::Formatted { value, format } => {
                let found = self.value_behind(value);
                if let Some(base) = format.base
                    && !matches!(found, Type::Int | Type::Error | Type::Never)
                {
                    self.error(CheckErrorKind::NotAnInt { base, found }, pos);
                    return Type::Str;
                }
                let for_floats = match format.decimals {
                    _ if format.exponent => Some("e".to_string()),
                    decimals => decimals.map(|n| format!(".{n}")),
                };
                match (for_floats, &found) {
                    (_, Type::Float | Type::Error | Type::Never) => {}
                    (Some(format), _) => {
                        self.error(CheckErrorKind::NotAFloat { format, found }, pos);
                    }
                    (None, Type::Int) => {}
                    (None, _) if format.fill == Some(Fill::Zeros) => {
                        self.error(CheckErrorKind::ZerosBefore(found), pos);
                    }
                    _ => {}
                }
                Type::Str
            }
            ExprKind::Array(items) => {
                let Some((first, rest)) = items.split_first() else {
                    return Type::Array(Box::new(Type::Never));
                };
                let element = match hint {
                    Some(Type::Array(element)) => Some(*element),
                    _ => None,
                };
                self.hint = element.clone();
                let mut ty = self.expr(first);
                for item in rest {
                    self.hint = element.clone();
                    let found = self.expr(item);
                    ty = self.join(ty, found, value_pos(item));
                }
                Type::Array(Box::new(ty))
            }
            ExprKind::Map(entries) => self.map_literal(entries, hint),
            ExprKind::Tuple(items) => {
                let parts = match hint {
                    Some(Type::Tuple(parts)) if parts.len() == items.len() => parts,
                    _ => Vec::new(),
                };
                let types = items.iter().enumerate().map(|(i, item)| {
                    self.hint = parts.get(i).cloned();
                    self.expr(item)
                });
                Type::Tuple(types.collect())
            }
            ExprKind::Struct { name, fields, base } => {
                self.struct_literal(name, fields, base.as_deref(), pos)
            }
            ExprKind::Ref { target, mutable } => {
                let waiting = place_of(target).and_then(|(name, _)| self.waiting(name));
                if let (Some(i), Some(Type::Ref { target: hint, .. })) = (waiting, &hint)
                    && matches!(target.kind, ExprKind::Var(_))
                    && unify(&self.locals[i].ty, hint).is_some()
                {
                    self.fill(i, &[], hint, target.pos);
                }
                match self.borrow(target, *mutable, pos) {
                    Type::Ref { target: ty, .. } if waiting.is_some() => {
                        match self.known(waiting, *ty, target.pos) {
                            Type::Error => Type::Error,
                            ty => Type::Ref {
                                target: Box::new(ty),
                                mutable: *mutable,
                            },
                        }
                    }
                    ty => ty,
                }
            }
            ExprKind::Deref(operand) => match self.expr_or_ref(operand) {
                Type::Ref { target, .. } => *target,
                ty @ (Type::Error | Type::Never) => ty,
                ty => self.error(CheckErrorKind::NotARef(ty), value_pos(operand)),
            },
            ExprKind::Access { target, path } => {
                let (ty, waiting) = match &target.kind {
                    ExprKind::Var(name) => {
                        let waiting = self.waiting(name);
                        (self.variable(name, path, target.pos, None), waiting)
                    }
                    _ => (self.expr_or_ref(target), None),
                };
                // A reference that a call returns can be the receiver of a
                // method that changes it.
                let ty = if is_call(target) { ty } else { auto_deref(ty) };
                let ty = self.access(ty, value_pos(target), path, Some(target), waiting);
                self.known(waiting, ty, target.pos)
            }
            ExprKind::Block(block) => self.block_for(block, hint),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let found = self.expr(cond);
                self.expect(&Type::Bool, &found, value_pos(cond));
                let diverges = self.diverges;
                let then_ty = self.block_for(then_branch, hint.clone());
                let else_branch = else_branch.as_deref();
                self.else_branch(then_branch, then_ty, else_branch, diverges, pos, hint)
            }
            ExprKind::IfLet {
                conditions,
                then_branch,
                else_branch,
            } => {
                let outer = self.locals.len();
                let diverges = self.conditions(conditions, "if let");
                let then_ty = self.block_for(then_branch, hint.clone());
                self.end_scope(outer);
                let else_branch = else_branch.as_deref();
                self.else_branch(then_branch, then_ty, else_branch, diverges, pos, hint)
            }
            ExprKind::While { cond, body } => {
                let frame = self.frame_where(|name| cond.mentions(name) || body.mentions(name));
                self.frames.push(frame);
                let found = self.expr(cond);
                self.expect(&Type::Bool, &found, value_pos(cond));
                self.loop_body(body, None, pos);
                self.frames.pop();
                Type::Unit
            }
            ExprKind::WhileLet { conditions, body } => {
                let frame = self.frame_where(|name| expr.mentions(name));
                self.frames.push(frame);
                let outer = self.locals.len();
                let diverges = self.conditions(conditions, "while let");
                self.loop_body(body, None, pos);
                self.diverges = diverges;
                self.end_scope(outer);
                self.frames.pop();
                Type::Unit
            }
            ExprKind::Loop(body) => {
                let frame = self.frame_where(|name| body.mentions(name));
                self.frames.push(frame);
                let breaks = Breaks { hint, ty: None };
                let breaks = self.loop_body(body, Some(breaks), pos);
                self.frames.pop();
                breaks.and_then(|breaks| breaks.ty).unwrap_or_else(|| {
                    self.diverges = true;
                    Type::Never
                })
            }
            ExprKind::For {
                var,
                var_pos,
                iter,
                body,
            } => {
                let ty = self.iterable(iter);
                let frame = self.frame_where(|name| body.mentions(name));
                self.frames.push(frame);
                let outer = self.locals.len();
                self.locals.push(Local::new(var, ty, false, *var_pos));
                self.loop_body(body, None, pos);
                self.end_scope(outer);
                self.frames.pop();
                Type::Unit
            }
            ExprKind::Closure { params, ret, body } => {
                let (hints, hinted_ret) = match hint {
                    Some(Type::Fn { params, ret, .. }) => (params, Some(*ret)),
                    _ => (Vec::new(), None),
                };
                let outer = self.locals.len();
                self.closure(params, ret.as_ref(), body, pos, outer, &hints, hinted_ret)
            }
            ExprKind::Return(value) => {
                let (found, pos) = match value {
                    Some(value) if !self.infer_ret && matches!(self.ret, Type::Ref { .. }) => {
                        self.hint = Some(self.ret.clone());
                        let found = self.value(value);
                        if matches!(found, Type::Ref { .. }) {
                            self.returned(value);
                        }
                        (found, value_pos(value))
                    }
                    Some(value) => {
                        self.hint = (!self.infer_ret).then(|| self.ret.clone());
                        (self.expr(value), value_pos(value))
                    }
                    None => (Type::Unit, pos),
                };
                let ret = self.ret.clone();
                if self.infer_ret {
                    self.ret = self.join(ret, found, pos);
                } else {
                    self.expect(&ret, &found, pos);
                }
                self.diverges = true;
                Type::Never
            }
            ExprKind::Match { scrutinee, arms } => self.match_expr(scrutinee, arms, pos, hint),
            ExprKind::Try(operand) => self.try_expr(operand, pos),
            ExprKind::Assign {
                name,
                deref: false,
                path,
                op: None,
                value,
            } if path.is_empty()
                && let Some(i) = self.ref_local(name) =>
            {
                self.reassign(i, value, pos, false);
                Type::Unit
            }
            ExprKind::Assign {
                name,
                deref,
                path,
                op: None,
                value,
            } => {
                if path.is_empty()
                    && let Some(local) = self.locals.iter().rfind(|local| &local.name == name)
                {
                    let ty = local.ty.clone();
                    self.hint_waiting(value, &ty);
                }
                let found = self.value(value);
                let waiting = self.waiting(name);
                let ty = self.target(name, *deref, path, pos);
                match waiting {
                    Some(i) if ty == Type::Never || has_unknown(&ty) => {
                        let found = self.as_value(found, value);
                        self.fill(i, path, &found, value_pos(value));
                    }
                    _ => self.expect(&ty, &found, value_pos(value)),
                }
                Type::Unit
            }
            ExprKind::Assign {
                name,
                deref,
                path,
                op: Some(op),
                value,
            } => {
                let waiting = self.waiting(name);
                let ty = self.target(name, *deref, path, pos);
                let ty = self.known(waiting, ty, pos);
                self.compound(op, ty, pos, value);
                Type::Unit
            }
            ExprKind::AssignParts { target, value } => {
                let found = self.expr(value);
                self.assign_parts(target, found, value);
                Type::Unit
            }
            // As for a variable, `=` checks the value first and `+=` the
            // place, in the order they run.
            ExprKind::AssignThrough {
                call,
                path,
                op,
                value,
            } => {
                let found = op.is_none().then(|| self.expr(value));
                let ty = match self.expr_or_ref(call) {
                    Type::Ref {
                        target,
                        mutable: true,
                    } => *target,
                    Type::Ref { .. } => self.error(CheckErrorKind::ChangeBehindReturnedRef, pos),
                    ty @ (Type::Error | Type::Never) => ty,
                    // `f(a).r[0] = v` writes through the reference in the
                    // field `r` of the struct that `f` returns.
                    ty if path.len() > 1
                        && let Some((_, Access::Field(field))) = path.first()
                        && let Some(mutable) = self.ref_field_of(&ty, field) =>
                    {
                        if !mutable {
                            self.error(CheckErrorKind::ChangeBehindReturnedRef, pos);
                        }
                        ty
                    }
                    ty if path.is_empty() => {
                        self.error(CheckErrorKind::NotARef(ty), value_pos(call))
                    }
                    _ => self.error(CheckErrorKind::AssignToReturnedValue, value_pos(call)),
                };
                let outer = self.held.len();
                let loans = self.loans_of(call).unwrap_or_default();
                self.held.extend(loans);
                let ty = self.access(ty, value_pos(call), path, None, None);
                if let Some(bracket) = self.slice_in(path) {
                    self.error(CheckErrorKind::AssignToSlice, bracket);
                }
                if let Some(op) = op {
                    self.compound(op, ty, pos, value);
                } else if let Some(found) = found {
                    self.expect(&ty, &found, value_pos(value));
                }
                self.held.truncate(outer);
                Type::Unit
            }
            ExprKind::Break(value) => {
                self.break_expr(value.as_deref(), pos);
                self.diverges = true;
                Type::Never
            }
            ExprKind::Continue => {
                self.diverges = true;
                Type::Never
            }
        }
    }

    // Checks the body of a loop, given its place in `loops`, and gives that
    // back. The code after the loop can run even if the body never finishes.
    fn loop_body(&mut self, body: &Block, breaks: Option<Breaks>, pos: Pos) -> Option<Breaks> {
        let diverges = self.diverges;
        self.loops.push(breaks);
        let ty = self.block(body);
        self.expect(&Type::Unit, &ty, block_value_pos(body, pos));
        self.diverges = diverges;
        self.loops.pop().expect("pushed above")
    }

    fn break_expr(&mut self, value: Option<&Expr>, pos: Pos) {
        self.hint = match self.loops.last() {
            Some(Some(breaks)) => breaks.hint.clone(),
            _ => None,
        };
        let (found, found_pos) = match value {
            Some(value) => (self.expr(value), value_pos(value)),
            None => (Type::Unit, pos),
        };
        self.hint = None;
        let Some(Some(breaks)) = self.loops.last_mut() else {
            if value.is_some() {
                self.error(CheckErrorKind::BreakValue, pos);
            }
            return;
        };
        let before = breaks.ty.take().unwrap_or(Type::Never);
        let ty = self.join(before, found, found_pos);
        if let Some(Some(breaks)) = self.loops.last_mut() {
            breaks.ty = Some(ty);
        }
    }

    // Checks the conditions of `what` and declares the variables of their
    // patterns. Gives whether the first condition never finishes, as the
    // others may not be reached.
    fn conditions(&mut self, conditions: &[Condition], what: &'static str) -> bool {
        let mut diverges = None;
        for condition in conditions {
            match condition {
                Condition::Expr(cond) => {
                    let found = self.expr(cond);
                    self.expect(&Type::Bool, &found, value_pos(cond));
                }
                Condition::Let(pattern, value) => {
                    let ty = self.scrutinee(value);
                    if conditions.len() == 1 {
                        self.refutable(pattern, &ty, what);
                    } else {
                        // It may only name a value for the other conditions.
                        self.pattern(pattern, &ty);
                    }
                }
            }
            diverges.get_or_insert(self.diverges);
        }
        diverges.expect("there is at least one condition")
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
        hint: Option<Type>,
    ) -> Type {
        match else_branch {
            Some(else_branch) => {
                let then_diverges = self.diverges;
                self.diverges = diverges;
                self.hint = hint;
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

    // Patterns hold no references, so a reference is matched by the value it
    // leads to: `match self` in a method with `&self` reads `*self`.
    fn scrutinee(&mut self, expr: &Expr) -> Type {
        auto_deref(self.expr_or_ref(expr))
    }

    fn match_expr(&mut self, scrutinee: &Expr, arms: &[Arm], pos: Pos, hint: Option<Type>) -> Type {
        let ty = self.scrutinee(scrutinee);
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
            let frame = self.frame_where(|name| {
                arm.guard.as_ref().is_some_and(|g| g.mentions(name)) || arm.body.mentions(name)
            });
            self.frames.push(frame);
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
            self.hint = hint.clone();
            let body = self.expr(&arm.body);
            arms_diverge &= self.diverges;
            self.end_scope(outer);
            self.frames.pop();
            result = self.join(result, body, value_pos(&arm.body));
        }
        self.diverges = diverges || arms_diverge;
        let missing = if known {
            search.missing(&pats, &ty)
        } else {
            Vec::new()
        };
        if !missing.is_empty() {
            self.error(CheckErrorKind::NotExhaustive(shown(&missing)), pos);
        }
        result
    }

    // The `else` of `let`, which must not get to the statements after it.
    fn leaving(&mut self, else_branch: &Expr) {
        let errors = self.errors.len();
        let diverges = mem::replace(&mut self.diverges, false);
        self.expr(else_branch);
        if !self.diverges && self.errors.len() == errors {
            self.error(CheckErrorKind::ElseStays, else_branch.pos);
        }
        self.diverges = diverges;
    }

    // The pattern of `let` or `for`, which has to match every value.
    fn irrefutable(&mut self, pattern: &Pattern, ty: &Type) {
        let errors = self.errors.len();
        let pat = self.pattern(pattern, ty);
        if self.errors.len() != errors || matches!(ty, Type::Error | Type::Never) {
            return;
        }
        let types = self.types;
        let mut search = Search::new(|ty: &Type| cases(types, ty));
        let missing = search.missing(&[pat], ty);
        if !missing.is_empty() {
            let kind = CheckErrorKind::Refutable(shown(&missing));
            self.error(kind, pattern.pos);
        }
    }

    // The pattern of `what`, which is expected to leave some values out.
    fn refutable(&mut self, pattern: &Pattern, ty: &Type, what: &'static str) {
        let errors = self.errors.len();
        let pat = self.pattern(pattern, ty);
        if self.errors.len() != errors || matches!(ty, Type::Error | Type::Never) {
            return;
        }
        let types = self.types;
        let mut search = Search::new(|ty: &Type| cases(types, ty));
        if search.missing(&[pat], ty).is_empty() {
            let warning = WarningKind::IrrefutablePattern(what);
            self.warnings.push(warning.at(pattern.pos));
        }
    }

    // Checks `pattern` against the type of the value that it matches,
    // declares the variables that it binds and tells what it matches.
    fn pattern(&mut self, pattern: &Pattern, ty: &Type) -> Pat {
        let pos = pattern.pos;
        let found = match &pattern.kind {
            PatternKind::Wildcard => return Pat::Any,
            PatternKind::Bind { subpattern, .. } => {
                self.bind(pattern, ty.clone());
                return match subpattern {
                    Some(subpattern) => self.pattern(subpattern, ty),
                    None => Pat::Any,
                };
            }
            PatternKind::Variant { name, fields } => {
                return self.variant_pattern(name, fields, ty, pos);
            }
            PatternKind::Or(alternatives) => return self.alternatives(alternatives, ty),
            PatternKind::Tuple(items) => return self.tuple_pattern(items, ty, pos),
            PatternKind::Struct { name, fields, rest } => {
                return self.struct_pattern(name, fields, *rest, ty, pos);
            }
            PatternKind::Const(value) => {
                let found = self.expr(value);
                match found {
                    Type::Int | Type::Bool | Type::Str | Type::Char => {}
                    Type::Error => return Pat::NOTHING,
                    _ => {
                        self.error(CheckErrorKind::ConstantPattern(found), pos);
                        return Pat::NOTHING;
                    }
                }
                found
            }
            PatternKind::ConstRange { start, end, .. } => {
                let ends: Vec<(Type, Pos)> = (start.iter().chain(end))
                    .map(|value| (self.expr(value), value.pos))
                    .collect();
                let found = match ends[0].0 {
                    Type::Char => Type::Char,
                    _ => Type::Int,
                };
                for (end, pos) in &ends {
                    self.expect(&found, end, *pos);
                }
                if ends.iter().any(|(end, _)| end != &found) {
                    return Pat::NOTHING;
                }
                found
            }
            PatternKind::Int(_) | PatternKind::Range(..) => Type::Int,
            PatternKind::Bool(_) => Type::Bool,
            PatternKind::Str(_) => Type::Str,
            PatternKind::Char(_) | PatternKind::CharRange(..) => Type::Char,
        };
        self.expect(ty, &found, pos);
        match &pattern.kind {
            _ if ty != &found => Pat::NOTHING,
            PatternKind::Bool(b) => Pat::Case(usize::from(*b), Vec::new()),
            PatternKind::Int(n) => Pat::Range(*n, *n),
            PatternKind::Range(least, greatest) => Pat::Range(*least, *greatest),
            PatternKind::Str(s) => Pat::Literal(quote(s)),
            PatternKind::Char(c) => Pat::chars(*c, *c),
            PatternKind::CharRange(first, last) => Pat::chars(*first, *last),
            PatternKind::Const(value) => Pat::Constant(end_text(value)),
            PatternKind::ConstRange {
                start,
                end,
                inclusive,
            } => {
                let text = |end: &Option<Box<Expr>>| end.as_deref().map_or(String::new(), end_text);
                let (start, end) = (text(start), text(end));
                let dots = if *inclusive { "..=" } else { ".." };
                Pat::Constant(format!("{start}{dots}{end}"))
            }
            _ => unreachable!("only literals have a type of their own"),
        }
    }

    fn variant_pattern(&mut self, name: &str, fields: &[Pattern], ty: &Type, pos: Pos) -> Pat {
        let (enum_name, variant) = name
            .split_once("::")
            .expect("a variant pattern has a qualified name");
        let types = self.types;
        let info = types.iter().find(|s| s.name == enum_name);
        let variants = match info.map(|s| &s.kind) {
            Some(TypeKind::Enum(variants)) => Ok(variants),
            Some(TypeKind::Struct(_) | TypeKind::Trait(_)) => {
                Err(CheckErrorKind::NotAVariant(name.to_string()))
            }
            None if BUILTIN_TYPES.contains(&enum_name) || enum_name == ARRAY => {
                Err(CheckErrorKind::NotAVariant(name.to_string()))
            }
            None => Err(CheckErrorKind::UnknownPrefix(enum_name.to_string())),
        };
        let found = variants.and_then(|variants| {
            let index = variants.iter().position(|v| v.name == variant);
            let index = index.ok_or_else(|| CheckErrorKind::NotAVariant(name.to_string()))?;
            if !variants[index].names.is_empty() {
                return Err(CheckErrorKind::NamedFields(name.to_string()));
            }
            Ok((index, &variants[index].fields))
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
        let info = info.expect("the enum of a variant is declared");
        // The fields of a value of another type are not known, and its
        // error is reported once.
        let (is_enum, args) = match ty {
            Type::Named(name, args) if name == enum_name => (true, args.clone()),
            _ => (false, vec![Type::Error; info.params.len()]),
        };
        let declared: Vec<Type> = declared.iter().map(|ty| info.part(ty, &args)).collect();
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
        if is_enum {
            Pat::Case(index, pats)
        } else {
            let expected = Type::Named(enum_name.to_string(), vec![Type::Never; args.len()]);
            self.expect(ty, &expected, pos);
            Pat::NOTHING
        }
    }

    // A struct pattern such as `P { x, .. }` or `Shape::Rect { w, .. }`.
    fn struct_pattern(
        &mut self,
        name: &str,
        fields: &[(String, Pos, Pattern)],
        rest: bool,
        ty: &Type,
        pos: Pos,
    ) -> Pat {
        let (info, case, declared) = match self.named_fields(name) {
            Ok(found) => found,
            Err(kind) => {
                self.error(kind, pos);
                for (_, _, field) in fields {
                    self.pattern(field, &Type::Error);
                }
                return Pat::NOTHING;
            }
        };
        // The fields of a value of another type are not known, and its
        // error is reported once.
        let (is_struct, args) = match ty {
            Type::Named(ty, args) if *ty == info.name => (true, args.clone()),
            _ => (false, vec![Type::Error; info.params.len()]),
        };
        let mut pats = vec![Pat::Any; declared.len()];
        for (i, (field, field_pos, pattern)) in fields.iter().enumerate() {
            let place = declared.iter().position(|(n, _)| n == field);
            let field_ty = place.map_or(Type::Error, |place| info.part(&declared[place].1, &args));
            let pat = self.pattern(pattern, &field_ty);
            if fields[..i].iter().any(|(other, _, _)| other == field) {
                self.error(CheckErrorKind::DuplicateField(field.clone()), *field_pos);
            } else if let Some(place) = place {
                self.use_field(name, field, *field_pos);
                self.resolved.fields.insert(*field_pos, place);
                pats[place] = pat;
            } else {
                let kind = CheckErrorKind::UnknownField {
                    field: field.clone(),
                    name: name.to_string(),
                };
                self.error(kind, *field_pos);
            }
        }
        let left_out = |field: &str| !rest && !fields.iter().any(|(given, _, _)| given == field);
        if (declared.iter()).any(|(field, _)| left_out(field) && self.hides_field(name, field, pos))
        {
            self.error(CheckErrorKind::PrivatePattern(name.to_string()), pos);
        }
        for (field, _) in &declared {
            if left_out(field) && !self.hides_field(name, field, pos) {
                let kind = CheckErrorKind::MissingField {
                    field: field.clone(),
                    name: name.to_string(),
                };
                self.error(kind, pos);
            }
        }
        if is_struct {
            Pat::Case(case, pats)
        } else {
            let expected = Type::Named(info.name.clone(), vec![Type::Never; args.len()]);
            self.expect(ty, &expected, pos);
            Pat::NOTHING
        }
    }

    // A tuple has one case, with the items as its fields.
    fn tuple_pattern(&mut self, items: &[Pattern], ty: &Type, pos: Pos) -> Pat {
        match ty {
            Type::Tuple(parts) if parts.len() == items.len() => {
                let pats = (items.iter().zip(parts))
                    .map(|(item, part)| self.pattern(item, part))
                    .collect();
                Pat::Case(0, pats)
            }
            _ => {
                for item in items {
                    self.pattern(item, &Type::Error);
                }
                self.expect(ty, &Type::Tuple(vec![Type::Never; items.len()]), pos);
                Pat::NOTHING
            }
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
            let declared: Vec<(String, Type, bool)> = (self.locals[start..].iter())
                .map(|local| (local.name.clone(), local.ty.clone(), local.mutable))
                .collect();
            for (name, ty, mutable) in &declared {
                match bound.iter().find(|local| &local.name == name) {
                    Some(local) if local.mutable != *mutable => {
                        let kind = CheckErrorKind::MutInSomeAlternatives(name.clone());
                        self.error(kind, local.pos);
                    }
                    Some(local) => self.expect(ty, &local.ty, local.pos),
                    None => {
                        let kind = CheckErrorKind::NotInEveryAlternative(name.clone());
                        self.error(kind, alternative.pos);
                    }
                }
            }
            for local in &bound {
                if !declared.iter().any(|(name, _, _)| name == &local.name) {
                    let kind = CheckErrorKind::NotInEveryAlternative(local.name.clone());
                    self.error(kind, first.pos);
                }
            }
        }
        Pat::Or(pats)
    }

    fn bind(&mut self, pattern: &Pattern, ty: Type) {
        if let PatternKind::Bind { name, mutable, .. } = &pattern.kind {
            self.locals
                .push(Local::new(name, ty, *mutable, pattern.pos));
        }
    }

    // The fields that the literal leaves out come from `base`, which must be
    // a value of the same struct.
    fn struct_literal(
        &mut self,
        name: &str,
        fields: &[(String, Pos, Expr)],
        base: Option<&Expr>,
        pos: Pos,
    ) -> Type {
        let (info, _, declared) = match self.named_fields(name) {
            Ok(found) => found,
            Err(kind) => {
                self.error(kind, pos);
                for (_, _, value) in fields {
                    self.expr(value);
                }
                if let Some(base) = base {
                    self.expr(base);
                }
                return Type::Error;
            }
        };
        if let Some(base) = base
            && name.contains("::")
        {
            self.error(CheckErrorKind::UpdateVariant(name.to_string()), base.pos);
        }
        // A field that holds a reference takes one as `let` does.
        let found: Vec<Type> = fields
            .iter()
            .map(|(field, field_pos, value)| {
                let Some((_, Type::Ref { mutable, .. })) =
                    declared.iter().find(|(n, _)| n == field)
                else {
                    if let Some((_, ty)) = declared.iter().find(|(n, _)| n == field) {
                        self.hint_waiting(value, &substitute(ty, &[]));
                    }
                    return self.expr(value);
                };
                self.resolved.ref_fields.insert(*field_pos, *mutable);
                let ty = self.value(value);
                if self.resolved.temporaries.contains(&value.pos) {
                    let kind = CheckErrorKind::OutlivedBorrow {
                        borrowed: None,
                        holder: name.to_string(),
                    };
                    self.error(kind, value_pos(value));
                }
                ty
            })
            .collect();
        let mut bindings = Vec::new();
        for ((field, _, _), found) in fields.iter().zip(&found) {
            if let Some((_, ty)) = declared.iter().find(|(n, _)| n == field) {
                bind(ty, found, &mut bindings);
            }
        }
        let generic = info.generic();
        let base = base.map(|base| {
            let found = self.value(base);
            bind(&generic, &found, &mut bindings);
            (found, value_pos(base))
        });
        for (i, (field, field_pos, value)) in fields.iter().enumerate() {
            if fields[..i].iter().any(|(other, _, _)| other == field) {
                self.error(CheckErrorKind::DuplicateField(field.clone()), *field_pos);
            } else if let Some((_, ty)) = declared.iter().find(|(n, _)| n == field) {
                self.use_field(name, field, *field_pos);
                self.expect(&substitute(ty, &bindings), &found[i], value_pos(value));
            } else {
                let kind = CheckErrorKind::UnknownField {
                    field: field.clone(),
                    name: name.to_string(),
                };
                self.error(kind, *field_pos);
            }
        }
        if let Some((found, base_pos)) = &base {
            self.expect(&substitute(&generic, &bindings), found, *base_pos);
        }
        let left_out =
            |field: &str| base.is_none() && !fields.iter().any(|(given, _, _)| given == field);
        if let Some((field, _)) = (declared.iter())
            .find(|(field, _)| left_out(field) && self.hides_field(name, field, pos))
        {
            let (field, name) = (field.clone(), name.to_string());
            self.error(CheckErrorKind::PrivateLiteral { field, name }, pos);
        }
        for (field, _) in &declared {
            if left_out(field) && !self.hides_field(name, field, pos) {
                let kind = CheckErrorKind::MissingField {
                    field: field.clone(),
                    name: name.to_string(),
                };
                self.error(kind, pos);
            }
        }
        let known: Vec<_> = (bindings.iter())
            .filter(|(_, ty)| *ty != Type::Never && !has_unknown(ty))
            .cloned()
            .collect();
        self.check_bounds(&info.bounds(), &known, pos);
        substitute(&info.generic(), &bindings)
    }

    // The type that a literal or a pattern such as `P { .. }` or
    // `Shape::Rect { .. }` names, the case of it that `Pat` gives, and its
    // fields in the order of the declaration.
    #[allow(clippy::type_complexity)]
    fn named_fields(
        &self,
        name: &str,
    ) -> Result<(&'a TypeInfo, usize, Vec<(String, Type)>), CheckErrorKind> {
        let (ty, variant) = match name.split_once("::") {
            Some((ty, variant)) => (ty, Some(variant)),
            None => (name, None),
        };
        let types = self.types;
        let info = (types.iter().find(|s| s.name == ty)).ok_or_else(|| match variant {
            Some(_) => CheckErrorKind::UnknownPrefix(ty.to_string()),
            None => CheckErrorKind::UnknownType(ty.to_string()),
        })?;
        match (&info.kind, variant) {
            (TypeKind::Struct(fields), None) => Ok((info, 0, fields.clone())),
            (TypeKind::Enum(_) | TypeKind::Trait(_), None) => {
                Err(CheckErrorKind::NotAStruct(name.to_string()))
            }
            (TypeKind::Struct(_) | TypeKind::Trait(_), Some(_)) => {
                Err(CheckErrorKind::NotAVariant(name.to_string()))
            }
            (TypeKind::Enum(variants), Some(variant)) => {
                let index = (variants.iter().position(|v| v.name == variant)).ok_or_else(|| {
                    CheckErrorKind::UnknownVariant {
                        variant: variant.to_string(),
                        name: ty.to_string(),
                    }
                })?;
                let variant = &variants[index];
                if variant.names.is_empty() {
                    return Err(CheckErrorKind::UnnamedFields(name.to_string()));
                }
                let fields = variant.names.iter().cloned().zip(variant.fields.clone());
                Ok((info, index, fields.collect()))
            }
        }
    }

    // `bindings` are the types known for the type parameters of a declared
    // function, which the arguments add to. A function in a variable has
    // none, as the type parameters in its type belong to the function that
    // declares the variable. `bounds` are those of its type parameters,
    // including the ones of a receiver that `callee` leaves out.
    fn call(
        &mut self,
        name: &str,
        callee: Type,
        args: &[Expr],
        pos: Pos,
        bindings: Option<&mut Vec<(String, Type)>>,
        bounds: &[(String, Bound)],
    ) -> Type {
        let outer = self.reserved.len();
        let ty = self.call_args(name, callee, args, pos, bindings, bounds);
        self.reserved.truncate(outer);
        ty
    }

    fn call_args(
        &mut self,
        name: &str,
        callee: Type,
        args: &[Expr],
        pos: Pos,
        bindings: Option<&mut Vec<(String, Type)>>,
        bounds: &[(String, Bound)],
    ) -> Type {
        let Type::Fn { params, ret, .. } = callee else {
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
            // A closure still takes the types of its parameters from where it
            // goes, as long as they do not depend on type arguments.
            for (i, arg) in args.iter().enumerate() {
                match (params.get(i), &bindings) {
                    (Some(param), Some(bindings)) => {
                        self.expr_for(arg, &substitute(param, bindings))
                    }
                    (Some(param), None) => self.expr_for(arg, param),
                    (None, _) => self.expr_or_ref(arg),
                };
                self.reserve(arg);
            }
            return match bindings {
                Some(bindings) => substitute(&ret, bindings),
                None => *ret,
            };
        }
        // Each argument is checked with the type arguments that the ones
        // before it gave, so that `map(a, |x| x * 2)` knows the type of `x`.
        let mut found = Vec::new();
        let Some(bindings) = bindings else {
            for (arg, param) in args.iter().zip(&params) {
                let ty = self.expr_for(arg, param);
                self.expect(param, &ty, value_pos(arg));
                self.reserve(arg);
            }
            return *ret;
        };
        for (arg, param) in args.iter().zip(&params) {
            let mut ty = self.expr_for(arg, &substitute(param, bindings));
            // A type parameter stands for the type of a value, so a reference
            // passed for it could outlive what it borrows.
            if matches!(param, Type::Param { .. }) && borrows(&ty, self.types).is_some() {
                ty = self.error(CheckErrorKind::RefForTypeParam, value_pos(arg));
            }
            bind(param, &ty, bindings);
            found.push(ty);
            self.reserve(arg);
        }
        for ((arg, param), found) in args.iter().zip(&params).zip(&found) {
            self.expect(&substitute(param, bindings), found, value_pos(arg));
        }
        self.check_bounds(bounds, bindings, pos);
        substitute(&ret, bindings)
    }

    // A call of a function in a variable with arguments of the types
    // `found`, which are already checked.
    fn call_found(
        &mut self,
        name: &str,
        callee: Type,
        args: &[Expr],
        found: &[Type],
        pos: Pos,
    ) -> Type {
        let Type::Fn { params, ret, .. } = callee else {
            return Type::Error;
        };
        if args.len() != params.len() {
            let kind = CheckErrorKind::ArgumentCount {
                name: name.to_string(),
                expected: params.len(),
                found: args.len(),
            };
            self.error(kind, pos);
            return *ret;
        }
        for ((arg, param), found) in args.iter().zip(&params).zip(found) {
            self.expect(param, found, value_pos(arg));
        }
        *ret
    }

    // The type arguments in `bindings` must satisfy the bounds of their
    // parameters.
    fn check_bounds(&mut self, bounds: &[(String, Bound)], bindings: &[(String, Type)], pos: Pos) {
        for (param, bound) in bounds {
            let Some((_, ty)) = bindings.iter().find(|(n, _)| n == param) else {
                continue;
            };
            if !satisfies(ty, bound, self.types, &mut Vec::new()) {
                let kind = CheckErrorKind::Unsatisfied {
                    param: param.clone(),
                    bound: bound.clone(),
                    ty: ty.clone(),
                };
                self.error(kind, pos);
            }
        }
    }

    // A call of a `fn mut` changes it, so the variable that holds it must
    // be mutable, as for `a.push(x)`. A `fn mut` that is not in a variable,
    // as in `make()()`, changes a copy that the call then drops.
    fn changing_call(&mut self, callee: &Expr, ty: &Type, pos: Pos) {
        let Type::Fn { mutable: true, .. } = ty else {
            return;
        };
        let Some((name, path)) = place_of(callee).filter(|(name, _)| self.local(name).is_some())
        else {
            return;
        };
        let deref = path.is_empty()
            && matches!(
                self.local(name),
                Some(Local {
                    ty: Type::Ref { .. },
                    ..
                })
            );
        self.use_place(name, path, Use::Write, pos);
        self.place(name, deref, path, pos, CheckErrorKind::CallImmutable);
        self.resolved.changing_calls.insert(pos);
    }

    fn args(&mut self, args: &[Expr]) {
        let outer = self.reserved.len();
        for arg in args {
            self.expr_or_ref(arg);
            self.reserve(arg);
        }
        self.reserved.truncate(outer);
    }

    fn reserve(&mut self, arg: &Expr) {
        let loans = self.loans_of(arg).unwrap_or_default();
        self.reserved.extend(loans);
    }

    // One call cannot take a `&mut` to a place along with any other reference
    // to it, `receiver` being the place of the value a method is called on.
    // A reference that the call returns leads where the references it takes
    // do, so none of them can borrow a value that the call drops.
    fn finish_call(&mut self, ty: Type, receiver: Vec<Loan>, args: &[Expr], pos: Pos) -> Type {
        let mut loans = receiver;
        loans.extend(self.arg_places(args));
        self.exclusive(loans);
        match ty {
            Type::Ref { .. } => self.resolved.ref_calls.insert(pos),
            _ if borrows(&ty, self.types).is_some() => self.resolved.borrowing_calls.insert(pos),
            _ => return ty,
        };
        let temporaries = &self.resolved.temporaries;
        let temporary = args
            .iter()
            .find(|arg| temporaries.contains(&arg.pos))
            .map_or(pos, |arg| arg.pos);
        if temporaries.contains(&temporary) {
            let kind = CheckErrorKind::OutlivedBorrow {
                borrowed: None,
                holder: "the reference that the call returns".to_string(),
            };
            self.error(kind, temporary);
        }
        ty
    }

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
                // `&mut a` after `&mut a` is already rejected as `reserved`.
                let error = kind.at(loan.pos);
                if !self.errors.contains(&error) {
                    self.errors.push(error);
                }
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
            if !satisfies(&ty, &Bound::Eq, self.types, &mut Vec::new()) {
                self.error(CheckErrorKind::CannotCompare(ty), pos);
            }
            return Type::Bool;
        }
        if matches!(
            op,
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
        ) {
            let ty = self.join(left_ty, right_ty, value_pos(right));
            if !satisfies(&ty, &Bound::Ord, self.types, &mut Vec::new()) {
                self.error(CheckErrorKind::CannotOrder(ty), pos);
            }
            return Type::Bool;
        }
        let either = |ty| left_ty == ty || right_ty == ty;
        let operand = if op.is_bitwise() {
            Type::Int
        } else if *op == BinaryOp::Add && either(Type::Str) {
            Type::Str
        } else if either(Type::Float) {
            Type::Float
        } else {
            Type::Int
        };
        self.expect(&operand, &left_ty, left_pos);
        self.expect(&operand, &right_ty, value_pos(right));
        operand
    }

    // Unlike in `binary`, only the place decides whether the operands are
    // strings, so `x += "a"` with an int `x` blames the value.
    fn compound(&mut self, (op, op_pos): &(BinaryOp, Pos), ty: Type, pos: Pos, value: &Expr) {
        let operand = match (op, ty) {
            (BinaryOp::Add, Type::Str) => {
                self.resolved.appends.insert(*op_pos);
                Type::Str
            }
            (_, Type::Error) => Type::Error,
            (op, Type::Float) if !op.is_bitwise() => Type::Float,
            (_, ty) => {
                self.expect(&Type::Int, &ty, pos);
                Type::Int
            }
        };
        let found = self.expr(value);
        self.expect(&operand, &found, value_pos(value));
    }

    // `pos` locates the value of type `ty`, so an error can point at the
    // part of `a[i][j]` that is not an array. `target` is the expression
    // that starts the path, if it is the receiver of a method: a variable,
    // which `push` and `&mut self` methods can change, or a call. A variant
    // without fields, as in `E::A.get()`, is not a variable, though its name
    // reads as one. `waiting` is the local that the path starts at, if it
    // waits for a part of its type, which a key of a map can give.
    fn access(
        &mut self,
        mut ty: Type,
        mut pos: Pos,
        path: &[(Pos, Access)],
        target: Option<&Expr>,
        waiting: Option<usize>,
    ) -> Type {
        let receiver = target.and_then(|target| match &target.kind {
            ExprKind::Var(name) if self.local(name).is_some() => Some((name.as_str(), target.pos)),
            _ => None,
        });
        // Whether the steps so far lead to a place in the variable, which a
        // slice does not.
        let mut place = true;
        // Whether the steps so far went through a field that holds a
        // reference, and if it is `&mut`.
        let mut behind = None;
        let outer = self.held.len();
        for (i, (step_pos, step)) in path.iter().enumerate() {
            // A call or a field may give a reference, which the next step
            // reads through.
            let returned = match &ty {
                Type::Ref { mutable, .. } => Some(*mutable),
                _ => None,
            };
            ty = auto_deref(ty);
            if place && returned.is_some() {
                behind = returned;
            }
            let receiver = match (receiver.filter(|_| place), behind, returned) {
                (Some((name, var_pos)), Some(mutable), _) => {
                    Receiver::Behind(name, var_pos, &path[..i], mutable)
                }
                (Some((name, var_pos)), None, _) => Receiver::Place(name, var_pos, &path[..i]),
                (None, _, Some(mutable)) => Receiver::Returned(mutable),
                (None, _, None) => match target {
                    Some(Expr {
                        kind: ExprKind::Var(name),
                        ..
                    }) if place && self.is_constant(name) => Receiver::Constant(name),
                    _ => Receiver::Value,
                },
            };
            if let (Receiver::Returned(_), Some(target)) = (receiver, target) {
                let places = self.returned_places(target, &path[..i]);
                let loans = self.through(places.unwrap_or_default());
                self.held.extend(loans);
            }
            let index = match step {
                Access::Index(index) => Some((self.expr(index), value_pos(index))),
                _ => None,
            };
            // A map takes a range as a key, not as a slice.
            let by_range = matches!(index, Some((Type::Range, _))) && !matches!(ty, Type::Map(..));
            let mut index_type = Type::Int;
            if let Some(local) = waiting
                && place
                && (by_range || matches!(step, Access::Slice { .. }))
                && has_unknown(&ty)
            {
                ty = self.too_early(local, ty, pos);
            }
            ty = match (ty, step) {
                (ty @ (Type::Str | Type::Array(_)), Access::Index(_)) if by_range => {
                    self.resolved.slices.insert(*step_pos);
                    ty
                }
                (Type::Array(element), Access::Index(_)) => *element,
                (Type::Map(key, value), Access::Index(_)) => {
                    self.resolved.keys.insert(*step_pos);
                    index_type = *key;
                    *value
                }
                (ty @ (Type::Str | Type::Array(_)), Access::Slice { .. }) => ty,
                (Type::Named(name, type_args), Access::Field(field)) => {
                    self.field(&name, &type_args, field, *step_pos)
                }
                (Type::Tuple(parts), Access::Field(field)) => {
                    self.tuple_field(parts, field, *step_pos)
                }
                (ty @ Type::Named(..), Access::Method { name: method, args }) => {
                    self.method(ty, method, args, receiver, *step_pos)
                }
                (Type::Param { name, bounds }, Access::Method { name: method, args }) => {
                    self.trait_method(name, bounds, method, args, receiver, *step_pos)
                }
                (
                    ty @ (Type::Str
                    | Type::Array(_)
                    | Type::Map(..)
                    | Type::Char
                    | Type::Int
                    | Type::Float
                    | Type::Bool
                    | Type::Range),
                    Access::Method { name: method, args },
                ) => self.builtin_method(ty, method, args, receiver, *step_pos),
                (ty @ (Type::Error | Type::Never), _) => {
                    // It may be a map, whose keys have any type.
                    index_type = Type::Error;
                    ty
                }
                (other, Access::Index(_)) if by_range => {
                    self.error(CheckErrorKind::NotSliceable(other), pos)
                }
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
            match (index, step) {
                (Some((found, index_pos)), _) if !by_range => match waiting {
                    Some(local)
                        if place && (index_type == Type::Never || has_unknown(&index_type)) =>
                    {
                        let map = Type::Map(Box::new(found), Box::new(Type::Never));
                        self.fill(local, &path[..i], &map, index_pos);
                    }
                    _ => self.expect(&index_type, &found, index_pos),
                },
                (_, Access::Slice { .. }) => {
                    for bound in step.exprs() {
                        let found = self.expr(bound);
                        self.expect(&Type::Int, &found, value_pos(bound));
                    }
                }
                _ => {}
            }
            place = place && !by_range && matches!(step, Access::Index(_) | Access::Field(_));
            pos = *step_pos;
        }
        self.held.truncate(outer);
        ty
    }

    fn field(&mut self, name: &str, args: &[Type], field: &str, pos: Pos) -> Type {
        let types = self.types;
        let info = types.iter().find(|s| s.name == name);
        let info = info.expect("a named type is declared");
        let TypeKind::Struct(fields) = &info.kind else {
            let ty = Type::Named(name.to_string(), args.to_vec());
            return self.error(CheckErrorKind::NoFields(ty), pos);
        };
        let Some(place) = fields.iter().position(|(n, _)| n == field) else {
            let kind = CheckErrorKind::UnknownField {
                field: field.to_string(),
                name: name.to_string(),
            };
            return self.error(kind, pos);
        };
        self.use_field(name, field, pos);
        self.resolved.fields.insert(pos, place);
        if let Type::Ref { mutable, .. } = fields[place].1 {
            self.resolved.ref_fields.insert(pos, mutable);
        }
        info.part(&fields[place].1, args)
    }

    // `t.0`, the first item of the tuple `t`.
    fn tuple_field(&mut self, parts: Vec<Type>, field: &str, pos: Pos) -> Type {
        match field.parse::<usize>().ok().filter(|&i| i < parts.len()) {
            Some(place) => {
                self.resolved.fields.insert(pos, place);
                parts[place].clone()
            }
            None => {
                let kind = CheckErrorKind::UnknownField {
                    field: field.to_string(),
                    name: Type::Tuple(parts).to_string(),
                };
                self.error(kind, pos)
            }
        }
    }

    // `a.push(v)` and `c.inc()`, where `inc` takes `&mut self`, borrow `a` and
    // `c` as `&mut a` and `&mut c` would, and `c.get()`, where `get` takes
    // `&self`, as `&c` would. `a.len()` and a method with `self` read it.
    // A reference that a call returns is passed on as it is.
    fn use_receiver(&mut self, receiver: Receiver, how: Use, pos: Pos) {
        let changes = matches!(how, Use::Write | Use::Borrow { mutable: true });
        let (name, var_pos, path) = match receiver {
            Receiver::Place(name, var_pos, path) => (name, var_pos, path),
            Receiver::Behind(name, _, path, false) if changes => {
                let kind = CheckErrorKind::ChangeBehindRef(field_path(name, path));
                self.error(kind, pos);
                return;
            }
            Receiver::Behind(name, var_pos, path, _) => {
                if let Some(local) = self.local(name) {
                    local.used = true;
                }
                self.use_place(name, path, how, var_pos);
                return;
            }
            Receiver::Returned(false) if matches!(how, Use::Borrow { mutable: true }) => {
                self.error(CheckErrorKind::ChangeBehindReturnedRef, pos);
                return;
            }
            Receiver::Returned(_) => return,
            Receiver::Constant(name) if changes => {
                self.error(CheckErrorKind::ChangeConstant(name.to_string()), pos);
                return;
            }
            Receiver::Constant(_) | Receiver::Value => {
                match how {
                    Use::Borrow { mutable: true } => {
                        self.error(CheckErrorKind::BorrowValue, pos);
                    }
                    Use::Borrow { mutable: false } => {
                        self.resolved.temporaries.insert(pos);
                    }
                    _ => {}
                }
                return;
            }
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
    // A generic function as a value takes its type arguments from `hint`,
    // as `Option::Some` is `fn(int) -> Option<int>` where a `fn(int) -> _`
    // goes, and leaves unknown those that `hint` does not give, as in
    // `fn(_) -> _`.
    fn variable(
        &mut self,
        name: &str,
        path: &[(Pos, Access)],
        pos: Pos,
        hint: Option<Type>,
    ) -> Type {
        if let Some(i) = self.pending(name)
            && let Some(Type::Fn { params, ret, .. }) = &hint
        {
            self.settle(i, params, Some((**ret).clone()));
        }
        let Some((ty, declared)) = self.lookup(name) else {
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
        if !declared {
            return ty;
        }
        self.use_function(name, pos);
        let mut bindings = Vec::new();
        if let Some(hint) = hint {
            bind(&ty, &hint, &mut bindings);
            bindings.retain(|(_, ty)| *ty != Type::Never && !has_unknown(ty));
            let mut found = Vec::new();
            bounds(&ty, &mut found);
            self.check_bounds(&found, &bindings, pos);
        }
        substitute(&ty, &bindings)
    }

    // A name that is not declared. `kind` is the error for a name without
    // `::`, which may be a variable or a function.
    fn undefined(&mut self, name: &str, kind: CheckErrorKind, pos: Pos) -> Type {
        let Some((ty, item)) = name.split_once("::") else {
            return self.error(kind, pos);
        };
        let (item, name) = (item.to_string(), ty.to_string());
        let kind = match self.types.iter().find(|s| s.name == ty).map(|s| &s.kind) {
            None if BUILTIN_TYPES.contains(&ty) || ty == ARRAY => CheckErrorKind::UnknownFunction {
                function: item,
                name: if ty == ARRAY {
                    "arrays".to_string()
                } else {
                    name
                },
            },
            None => CheckErrorKind::UnknownPrefix(name),
            Some(TypeKind::Struct(_) | TypeKind::Trait(_)) => CheckErrorKind::UnknownFunction {
                function: item,
                name,
            },
            // Only a variant with named fields is not a value.
            Some(TypeKind::Enum(variants)) if variants.iter().any(|v| v.name == item) => {
                CheckErrorKind::NamedFields(qualified_name(&name, &item))
            }
            Some(TypeKind::Enum(_)) => CheckErrorKind::UnknownVariant {
                variant: item,
                name,
            },
        };
        self.error(kind, pos)
    }

    fn method(
        &mut self,
        ty: Type,
        method: &str,
        args: &[Expr],
        receiver: Receiver,
        pos: Pos,
    ) -> Type {
        let name = ty.impl_name().expect("the type can have methods");
        let full = qualified_name(name, method);
        let is_method = self.methods.contains(&full);
        let found = self.functions.iter().rev().find(|(f, _)| *f == full);
        let Some((_, callee)) = found.filter(|_| is_method) else {
            self.args(args);
            if let Some((name, _)) = receiver.place()
                && let Some(i) = self.waiting(name)
            {
                self.give_up(i);
            }
            let info = self.types.iter().find(|info| info.name == name);
            let is_field = info.is_some_and(|info| match &info.kind {
                TypeKind::Struct(fields) => (fields.iter())
                    .any(|(field, ty)| field == method && matches!(ty, Type::Fn { .. })),
                TypeKind::Enum(_) | TypeKind::Trait(_) => false,
            });
            let name = match &ty {
                Type::Named(name, _) => name.clone(),
                _ => ty.to_string(),
            };
            let method = method.to_string();
            let kind = if is_field {
                CheckErrorKind::FieldNotMethod {
                    field: method,
                    name,
                }
            } else {
                CheckErrorKind::UnknownMethod { method, name }
            };
            return self.error(kind, pos);
        };
        let callee = callee.clone();
        self.use_function(&full, pos);
        let user = |borrow: Option<bool>| Method::User {
            name: full,
            borrow: borrow.is_some(),
        };
        self.method_call(ty, method, callee, user, args, receiver, pos)
    }

    // A method on a value of the type parameter `name`, which one of its
    // `bounds`, or of those that they need, has to give.
    fn trait_method(
        &mut self,
        name: String,
        bounds: Vec<Bound>,
        method: &str,
        args: &[Expr],
        receiver: Receiver,
        pos: Pos,
    ) -> Type {
        let mut found: Vec<(&String, &Type)> = Vec::new();
        let mut unknown = false;
        let all = implied(&bounds, self.types);
        for bound in &all {
            let Bound::Trait(of) = bound else {
                continue;
            };
            let Some(methods) = trait_methods(of, self.types) else {
                unknown = true;
                continue;
            };
            if let Some(declared) = methods.iter().find(|m| m.name == method)
                && !found.iter().any(|(other, _)| *other == of)
            {
                found.push((of, &declared.ty));
            }
        }
        let (of, callee) = match found[..] {
            [(of, callee)] => (of.clone(), callee.clone()),
            [] => {
                self.args(args);
                // The unknown trait may be the one with the method.
                if unknown {
                    return Type::Error;
                }
                let method = method.to_string();
                return self.error(CheckErrorKind::UnknownMethod { method, name }, pos);
            }
            [(first, _), (second, _), ..] => {
                self.args(args);
                let kind = CheckErrorKind::AmbiguousMethod {
                    method: method.to_string(),
                    first: first.clone(),
                    second: second.clone(),
                };
                return self.error(kind, pos);
            }
        };
        let resolved = |borrow| Method::Trait {
            of,
            name: method.to_string(),
            borrow,
        };
        let ty = Type::Param { name, bounds };
        self.method_call(ty, method, callee, resolved, args, receiver, pos)
    }

    // A call of a method of type `callee` on a value of type `ty`.
    // `resolved` makes what the compiler needs from whether the method takes
    // `&mut self` or `&self`.
    #[allow(clippy::too_many_arguments)]
    fn method_call(
        &mut self,
        ty: Type,
        method: &str,
        callee: Type,
        resolved: impl FnOnce(Option<bool>) -> Method,
        args: &[Expr],
        receiver: Receiver,
        pos: Pos,
    ) -> Type {
        let mut found = Vec::new();
        bounds(&callee, &mut found);
        let Type::Fn { params, ret, .. } = callee else {
            panic!("a method is a function");
        };
        let mut loans = Vec::new();
        let borrow = match params[0] {
            Type::Ref { mutable, .. } => {
                self.use_receiver(receiver, Use::Borrow { mutable }, pos);
                if let Some((name, path)) = receiver.place() {
                    loans.extend(self.loan(name, path, mutable, pos));
                }
                Some(mutable)
            }
            _ => {
                self.use_receiver(receiver, Use::Read, pos);
                None
            }
        };
        self.resolved.methods.insert(pos, resolved(borrow));
        // The method may be declared for some of the types that the type
        // arguments make, as in `impl Pair<int>`.
        let receiver_ty = auto_deref(params[0].clone());
        let mut bindings = Vec::new();
        bind(&receiver_ty, &ty, &mut bindings);
        self.expect(&substitute(&receiver_ty, &bindings), &ty, pos);
        let callee = Type::Fn {
            params: params[1..].to_vec(),
            ret,
            mutable: false,
        };
        let outer = self.reserved.len();
        self.reserved.extend(loans.iter().cloned());
        let waiting = receiver.place().and_then(|(name, _)| self.waiting(name));
        let errors = self.errors.len();
        let mut result = self.call(method, callee, args, pos, Some(&mut bindings), &found);
        self.reserved.truncate(outer);
        if let (Some(i), Some((_, path))) = (waiting, receiver.place())
            && has_unknown(&ty)
        {
            let filled = substitute(&receiver_ty, &bindings);
            if self.errors.len() > errors {
                self.give_up(i);
            } else {
                self.fill(i, path, &filled, pos);
            }
            // The type that comes later is not checked against the bounds.
            if result == Type::Never
                || has_unknown(&result)
                || (!found.is_empty() && has_unknown(&filled))
            {
                result = self.too_early(i, filled, receiver.pos().unwrap_or(pos));
            }
        }
        self.finish_call(result, loans, args, pos)
    }

    // `["a": 1, "b": 2]`, whose entries take their types from `hint` as the
    // items of an array do. `[:]` has the type `Map<_, _>`.
    fn map_literal(&mut self, entries: &[(Expr, Expr)], hint: Option<Type>) -> Type {
        // A written type that is wrong is reported where it is written.
        let reported = hint == Some(Type::Error);
        let (key_hint, value_hint) = match hint {
            Some(Type::Map(key, value)) => (Some(*key), Some(*value)),
            _ => (None, None),
        };
        let mut key = Type::Never;
        let mut value = Type::Never;
        for (k, v) in entries {
            self.hint = key_hint.clone();
            let found = self.expr(k);
            key = self.join(key, found, value_pos(k));
            self.hint = value_hint.clone();
            let found = self.expr(v);
            value = self.join(value, found, value_pos(v));
        }
        // A map keeps its keys in order. The type of the map becomes
        // `Error`, as a written one would, so the mistake is reported once.
        if let Some((first, _)) = entries.first()
            && !satisfies(&key, &Bound::Ord, self.types, &mut Vec::new())
        {
            if !reported {
                self.error(CheckErrorKind::CannotOrder(key), value_pos(first));
            }
            return Type::Error;
        }
        Type::Map(Box::new(key), Box::new(value))
    }

    // The methods of `str`, arrays, maps, `char` and `int`. `receiver` is
    // the variable that `push` changes, if the value is in one.
    fn builtin_method(
        &mut self,
        ty: Type,
        method: &str,
        args: &[Expr],
        receiver: Receiver,
        pos: Pos,
    ) -> Type {
        if !is_builtin_method(&ty, method) {
            return self.method(ty, method, args, receiver, pos);
        }
        let waiting = (receiver.place().filter(|_| has_unknown(&ty)))
            .and_then(|(name, path)| Some((self.waiting(name)?, path)));
        if let Some((i, _)) = waiting
            && !matches!(method, "len" | "push" | "insert" | "contains")
        {
            self.args(args);
            return self.too_early(i, ty, receiver.pos().unwrap_or(pos));
        }
        let (resolved, params, ret) = match (&ty, method) {
            (Type::Str | Type::Array(_) | Type::Map(..) | Type::Range, "len") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Len, vec![], Type::Int)
            }
            (Type::Str, "bytes") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Bytes, vec![], Type::Array(Box::new(Type::Int)))
            }
            (Type::Str, "chars") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Chars, vec![], Type::Array(Box::new(Type::Char)))
            }
            (Type::Str, "push") => {
                self.use_receiver(receiver, Use::Borrow { mutable: true }, pos);
                (Method::Push, vec![Type::Char], Type::Unit)
            }
            (Type::Array(element), "push") => {
                self.use_receiver(receiver, Use::Borrow { mutable: true }, pos);
                (Method::Push, vec![(**element).clone()], Type::Unit)
            }
            (Type::Array(element), "pop") => {
                self.use_receiver(receiver, Use::Borrow { mutable: true }, pos);
                let ret = Type::Named(OPTION.to_string(), vec![(**element).clone()]);
                (Method::Pop, vec![], ret)
            }
            (Type::Array(element), "get") => {
                self.use_receiver(receiver, Use::Read, pos);
                let found = Type::Named(OPTION.to_string(), vec![(**element).clone()]);
                (Method::Get, vec![Type::Int], found)
            }
            (Type::Array(element), "sort" | "reverse") => {
                self.use_receiver(receiver, Use::Borrow { mutable: true }, pos);
                if method == "reverse" {
                    (Method::Reverse, vec![], Type::Unit)
                } else {
                    if !satisfies(element, &Bound::Ord, self.types, &mut Vec::new()) {
                        self.error(CheckErrorKind::CannotOrder((**element).clone()), pos);
                    }
                    (Method::Sort, vec![], Type::Unit)
                }
            }
            (Type::Array(element), "contains") => {
                self.use_receiver(receiver, Use::Read, pos);
                if !satisfies(element, &Bound::Eq, self.types, &mut Vec::new()) {
                    self.error(CheckErrorKind::CannotCompare((**element).clone()), pos);
                }
                (Method::Contains, vec![(**element).clone()], Type::Bool)
            }
            (Type::Map(key, value), "contains" | "get" | "remove") => {
                let how = if method == "remove" {
                    Use::Borrow { mutable: true }
                } else {
                    Use::Read
                };
                self.use_receiver(receiver, how, pos);
                let found = Type::Named(OPTION.to_string(), vec![(**value).clone()]);
                match method {
                    "contains" => (Method::Contains, vec![(**key).clone()], Type::Bool),
                    "get" => (Method::Get, vec![(**key).clone()], found),
                    _ => (Method::Remove, vec![(**key).clone()], found),
                }
            }
            (Type::Map(key, value), "insert") => {
                self.use_receiver(receiver, Use::Borrow { mutable: true }, pos);
                let old = Type::Named(OPTION.to_string(), vec![(**value).clone()]);
                let params = vec![(**key).clone(), (**value).clone()];
                (Method::Insert, params, old)
            }
            (Type::Map(key, _), "keys") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Keys, vec![], Type::Array(key.clone()))
            }
            (Type::Map(_, value), "values") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Values, vec![], Type::Array(value.clone()))
            }
            (Type::Array(element), "join") if **element == Type::Str => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Join, vec![Type::Str], Type::Str)
            }
            (Type::Char, "is_digit" | "is_alpha" | "is_space" | "to_int") => {
                self.use_receiver(receiver, Use::Read, pos);
                match method {
                    "is_digit" => (Method::IsDigit, vec![], Type::Bool),
                    "is_alpha" => (Method::IsAlpha, vec![], Type::Bool),
                    "is_space" => (Method::IsSpace, vec![], Type::Bool),
                    _ => (Method::ToInt, vec![], Type::Int),
                }
            }
            (Type::Char | Type::Str, "to_upper" | "to_lower") => {
                self.use_receiver(receiver, Use::Read, pos);
                let kind = if method == "to_upper" {
                    Method::ToUpper
                } else {
                    Method::ToLower
                };
                (kind, vec![], ty.clone())
            }
            (Type::Range, "contains") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Contains, vec![Type::Int], Type::Bool)
            }
            (Type::Str, "contains" | "to_int" | "to_float" | "trim" | "split") => {
                self.use_receiver(receiver, Use::Read, pos);
                match method {
                    "contains" => (Method::Contains, vec![Type::Str], Type::Bool),
                    "to_int" => {
                        let ret = Type::Named(OPTION.to_string(), vec![Type::Int]);
                        if args.len() > 1 {
                            self.args(args);
                            let kind = CheckErrorKind::TooManyArguments {
                                name: method.to_string(),
                                most: 1,
                                found: args.len(),
                            };
                            self.error(kind, pos);
                            return ret;
                        }
                        // The base of the digits, if it is not 10.
                        let params = args.iter().map(|_| Type::Int).collect();
                        (Method::ParseInt, params, ret)
                    }
                    "to_float" => {
                        let ret = Type::Named(OPTION.to_string(), vec![Type::Float]);
                        (Method::ParseFloat, vec![], ret)
                    }
                    "trim" => (Method::Trim, vec![], Type::Str),
                    _ => {
                        let ret = Type::Array(Box::new(Type::Str));
                        (Method::Split, vec![Type::Str], ret)
                    }
                }
            }
            (Type::Int | Type::Float | Type::Char | Type::Bool, "to_str") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::ToStr, vec![], Type::Str)
            }
            (Type::Int, "to_float") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::ToFloat, vec![], Type::Float)
            }
            (Type::Float, "to_int") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Truncate, vec![], Type::Int)
            }
            (Type::Float, "floor" | "ceil" | "round" | "sqrt") => {
                self.use_receiver(receiver, Use::Read, pos);
                let method = match method {
                    "floor" => Method::Floor,
                    "ceil" => Method::Ceil,
                    "round" => Method::Round,
                    _ => Method::Sqrt,
                };
                (method, vec![], Type::Float)
            }
            (
                Type::Float,
                "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "exp" | "ln" | "log2" | "log10",
            ) => {
                self.use_receiver(receiver, Use::Read, pos);
                let function = match method {
                    "sin" => MathFn::Sin,
                    "cos" => MathFn::Cos,
                    "tan" => MathFn::Tan,
                    "asin" => MathFn::Asin,
                    "acos" => MathFn::Acos,
                    "atan" => MathFn::Atan,
                    "exp" => MathFn::Exp,
                    "ln" => MathFn::Ln,
                    "log2" => MathFn::Log2,
                    _ => MathFn::Log10,
                };
                (Method::Math(function), vec![], Type::Float)
            }
            (Type::Float, "atan2") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Atan2, vec![Type::Float], Type::Float)
            }
            (Type::Float, "pow") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Pow, vec![Type::Float], Type::Float)
            }
            (Type::Int | Type::Float, "abs") => {
                self.use_receiver(receiver, Use::Read, pos);
                (Method::Abs, vec![], ty.clone())
            }
            (Type::Int, "to_char") => {
                self.use_receiver(receiver, Use::Read, pos);
                let ret = Type::Named(OPTION.to_string(), vec![Type::Char]);
                (Method::ToChar, vec![], ret)
            }
            // `join` of an array of other values than strings.
            _ => {
                self.args(args);
                let kind = CheckErrorKind::UnknownMethod {
                    method: method.to_string(),
                    name: ty.to_string(),
                };
                return self.error(kind, pos);
            }
        };
        let params_len = params.len();
        let changes = matches!(resolved, Method::Push | Method::Insert | Method::Remove);
        self.resolved.methods.insert(pos, resolved);
        let callee = Type::Fn {
            params,
            ret: Box::new(ret),
            mutable: false,
        };
        let outer = self.reserved.len();
        if changes && let Some((name, path)) = receiver.place() {
            let loan = self.loan(name, path, true, pos);
            self.reserved.extend(loan);
        }
        let result = match waiting {
            Some((i, path)) if args.len() == params_len && params_len > 0 => {
                self.fill_from(i, path, &ty, method, args, pos)
            }
            _ => self.call(method, callee, args, pos, None, &[]),
        };
        self.reserved.truncate(outer);
        result
    }

    // `a.push(x)`, `a.contains(x)`, `m.contains(k)` or `m.insert(k, v)` on the
    // place `path` of type `ty` in the local `i`, which waits for the types
    // that the arguments give.
    fn fill_from(
        &mut self,
        i: usize,
        path: &[(Pos, Access)],
        ty: &Type,
        method: &str,
        args: &[Expr],
        pos: Pos,
    ) -> Type {
        let mut parts = type_parts(ty).into_iter().cloned().collect::<Vec<_>>();
        for (arg, part) in args.iter().zip(&mut parts) {
            let found = self.expr_for(arg, part);
            let found = self.as_value(found, arg);
            match unify(part, &found) {
                Some(both) => *part = both,
                None => self.expect(part, &found, value_pos(arg)),
            }
            self.reserve(arg);
        }
        let filled = match (ty, &parts[..]) {
            (Type::Map(..), [key, value]) => {
                Type::Map(Box::new(key.clone()), Box::new(value.clone()))
            }
            (_, [element, ..]) => Type::Array(Box::new(element.clone())),
            _ => unreachable!("only arrays and maps have unknown parts here"),
        };
        self.fill(i, path, &filled, value_pos(&args[0]));
        match (method, &parts[..]) {
            ("contains", [element, ..]) => {
                if has_unknown(element) {
                    return self.too_early(i, filled, pos);
                }
                if !satisfies(element, &Bound::Eq, self.types, &mut Vec::new()) {
                    self.error(CheckErrorKind::CannotCompare(element.clone()), pos);
                }
                Type::Bool
            }
            // The value that had the key before.
            ("insert", [_, value]) => Type::Named(OPTION.to_string(), vec![value.clone()]),
            _ => Type::Unit,
        }
    }

    // The type of a variable, possibly followed by indexes and fields, that is
    // about to change.
    fn place(
        &mut self,
        name: &str,
        deref: bool,
        path: &[(Pos, Access)],
        pos: Pos,
        immutable: fn(String) -> CheckErrorKind,
    ) -> Type {
        if let Some(mutable) = self.ref_field(name, path) {
            return self.place_behind_field(name, deref, path, pos, mutable);
        }
        // Only a reference can be written through, so a variable of another
        // type is not reported as immutable as well.
        // `*a.x` would write through `a.x`, which is not a reference.
        if deref
            && !path.is_empty()
            && let Some((ty, _)) = self.lookup(name)
        {
            return match self.access(auto_deref(ty), pos, path, None, None) {
                ty @ (Type::Error | Type::Never) => ty,
                ty => self.error(CheckErrorKind::NotARef(ty), pos),
            };
        }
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
        let waiting = self.waiting(name);
        self.access(ty, pos, path, None, waiting)
    }

    // `w.r.x` or `*w.r`, a place behind the reference in the field `r`,
    // which changes without `w` being `mut`, as long as the reference is
    // `&mut`.
    fn place_behind_field(
        &mut self,
        name: &str,
        deref: bool,
        path: &[(Pos, Access)],
        pos: Pos,
        mutable: bool,
    ) -> Type {
        let (ty, _) = self.lookup(name).expect("a local has a field");
        if !mutable {
            self.error(CheckErrorKind::ChangeBehindRef(field_path(name, path)), pos);
        }
        let ty = self.access(ty, pos, path, None, None);
        if deref && path.len() > 1 && !matches!(ty, Type::Error | Type::Never) {
            return self.error(CheckErrorKind::NotARef(ty), pos);
        }
        auto_deref(ty)
    }

    // Whether `path` starts with a field of the struct in the local `name`
    // that holds a reference, and if that reference is `&mut`.
    fn ref_field(&self, name: &str, path: &[(Pos, Access)]) -> Option<bool> {
        let Some((_, Access::Field(field))) = path.first() else {
            return None;
        };
        let local = self.locals.iter().rfind(|local| local.name == name)?;
        self.ref_field_of(&local.ty, field)
    }

    // Whether `field` of a struct of type `ty` holds a reference, and if it
    // is `&mut`.
    fn ref_field_of(&self, ty: &Type, field: &str) -> Option<bool> {
        let Type::Named(ty, _) = ty else {
            return None;
        };
        let info = self.types.iter().find(|info| &info.name == ty)?;
        let TypeKind::Struct(fields) = &info.kind else {
            return None;
        };
        match fields.iter().find(|(n, _)| n == field)? {
            (_, Type::Ref { mutable, .. }) => Some(*mutable),
            _ => None,
        }
    }

    // Where `path`, already checked, takes a slice, if it does.
    fn slice_in(&self, path: &[(Pos, Access)]) -> Option<Pos> {
        let slice = path.iter().find(|(pos, step)| {
            matches!(step, Access::Slice { .. }) || self.resolved.slices.contains(pos)
        });
        slice.map(|(pos, _)| *pos)
    }

    // Checks the places in `target` against the type `found` of `value`.
    fn assign_parts(&mut self, target: &Target, found: Type, value: &Expr) {
        match (target, found) {
            (Target::Skip, _) => {}
            (Target::Place(assignment), found) => {
                self.locals.push(Local::new(PART, found, false, value.pos));
                self.expr(assignment);
                self.locals.pop();
            }
            (Target::Tuple(items), Type::Tuple(parts)) if items.len() == parts.len() => {
                for (i, (item, part)) in items.iter().zip(parts).enumerate() {
                    self.assign_parts(item, part, part_of(value, i, items.len()));
                }
            }
            (Target::Tuple(items), found @ (Type::Error | Type::Never)) => {
                for item in items {
                    self.assign_parts(item, found.clone(), value);
                }
            }
            (Target::Tuple(_), found) => {
                let expected = self.target_type(target);
                self.expect(&expected, &found, value_pos(value));
            }
        }
    }

    // The type of the values that fit `target`, with `_` for a part that is
    // left out, has an error or goes to a place whose type is not known alone.
    fn target_type(&mut self, target: &Target) -> Type {
        match target {
            Target::Skip => Type::Never,
            Target::Tuple(items) => {
                Type::Tuple(items.iter().map(|item| self.target_type(item)).collect())
            }
            Target::Place(assignment) => match &assignment.kind {
                ExprKind::Assign {
                    name, deref, path, ..
                } if *deref || !path.is_empty() || self.ref_local(name).is_none() => {
                    match self.target(name, *deref, path, assignment.pos) {
                        Type::Error => Type::Never,
                        ty => ty,
                    }
                }
                _ => {
                    self.assign_parts(target, Type::Error, assignment);
                    Type::Never
                }
            },
        }
    }

    // `name = v`, `*name = v` or `name.x = v`. A variable that holds a
    // reference is given another one by `reassign`.
    fn target(&mut self, name: &str, deref: bool, path: &[(Pos, Access)], pos: Pos) -> Type {
        // A struct keeps the references it is made with, so the places it
        // borrows are known from its literal.
        if !deref && path.len() == 1 && self.ref_field(name, path).is_some() {
            self.lookup(name);
            let kind = CheckErrorKind::RepointField(field_path(name, path));
            return self.error(kind, pos);
        }
        self.use_place(name, path, Use::Write, pos);
        let ty = self.place(name, deref, path, pos, CheckErrorKind::AssignToImmutable);
        // A slice is a new value, so a change to it would be lost.
        if let Some(bracket) = self.slice_in(path) {
            self.error(CheckErrorKind::AssignToSlice, bracket);
        }
        ty
    }

    // The type of a variable that is about to change. A `&mut` reference can
    // always change its place, and doing so uses it, as the caller sees the
    // change.
    fn assign(&mut self, name: &str, pos: Pos, immutable: fn(String) -> CheckErrorKind) -> Type {
        let index = self.locals.iter().rposition(|local| local.name == name);
        self.changes_captures |= index.is_some_and(|index| index < self.captures);
        if self.is_constant(name) {
            self.error(CheckErrorKind::ChangeConstant(name.to_string()), pos);
            let found = self.functions.iter().rfind(|(f, _)| f == name);
            return found.map_or(Type::Error, |(_, ty)| ty.clone());
        }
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
    // borrowed with `&mut`, as a change to any other value would be lost.
    // `&` can also borrow another value, as in `&f()`. A function is not a
    // variable, though its name reads as one.
    fn borrow(&mut self, target: &Expr, mutable: bool, pos: Pos) -> Type {
        let place = place_of(target).filter(|(name, _)| self.local(name).is_some());
        // `*` before the variable, as in `&mut *r` and `&mut (*r).x`, or
        // before the whole place, as in `&mut *w.r`.
        let (start, deref_end) = match &target.kind {
            ExprKind::Access { target, .. } => (&**target, false),
            ExprKind::Deref(operand) => match &operand.kind {
                ExprKind::Access { target, .. } => (&**target, true),
                _ => (target, false),
            },
            _ => (target, false),
        };
        let deref_var = matches!(start.kind, ExprKind::Deref(_));
        let ty = match place {
            Some((name, path)) => {
                self.use_place(name, path, Use::Borrow { mutable }, pos);
                if deref_var
                    && let Some((ty, _)) = self.lookup(name)
                    && !matches!(ty, Type::Ref { .. } | Type::Error)
                {
                    return self.error(CheckErrorKind::NotARef(ty), start.pos);
                }
                // With a path, `place` reads through a reference in the
                // variable anyway, so `deref` only tells it to write
                // through the place itself.
                let deref = deref_end || (deref_var && path.is_empty());
                let ty = if mutable {
                    let kind = CheckErrorKind::BorrowImmutable;
                    let ty = self.place(name, deref, path, target.pos, kind);
                    if let Some(local) = self.local(name) {
                        local.used = true;
                    }
                    ty
                } else {
                    let (ty, _) = self.lookup(name).expect("only a local is borrowed");
                    let ty = if path.is_empty() && !deref {
                        ty
                    } else {
                        auto_deref(ty)
                    };
                    let waiting = self.waiting(name);
                    let ty = self.access(ty, target.pos, path, None, waiting);
                    match ty {
                        // `&w.r` and `&*w.r` borrow what the reference in
                        // `w.r` leads to.
                        Type::Ref { .. } if !path.is_empty() => auto_deref(ty),
                        Type::Error | Type::Never => ty,
                        ty if deref_end => {
                            return self.error(CheckErrorKind::NotARef(ty), target.pos);
                        }
                        ty => ty,
                    }
                };
                // `a[r]` with a range `r` is a slice, so it is not a place.
                if self.slice_in(path).is_some() {
                    if mutable {
                        return self.error(CheckErrorKind::BorrowValue, value_pos(target));
                    }
                    self.resolved.temporaries.insert(pos);
                }
                ty
            }
            None => {
                let ty = self.expr(target);
                if ty == Type::Error {
                    return Type::Error;
                }
                if mutable {
                    let kind = match place_of(target) {
                        Some((name, _)) if self.is_constant(name) => {
                            CheckErrorKind::ChangeConstant(name.to_string())
                        }
                        _ => CheckErrorKind::BorrowValue,
                    };
                    return self.error(kind, value_pos(target));
                }
                self.resolved.temporaries.insert(pos);
                ty
            }
        };
        match ty {
            Type::Error => Type::Error,
            ty if !matches!(ty, Type::Ref { .. }) && borrows(&ty, self.types).is_some() => {
                self.error(CheckErrorKind::RefToBorrowing(ty), pos)
            }
            ty => Type::Ref {
                target: Box::new(ty),
                mutable,
            },
        }
    }

    // The type of the loop variable.
    fn iterable(&mut self, iter: &Expr) -> Type {
        let ty = self.value_behind(iter);
        let pos = value_pos(iter);
        if has_unknown(&ty) {
            return self.error(CheckErrorKind::CannotInfer(ty), pos);
        }
        let (iteration, item) = match ty {
            Type::Array(element) => (Iteration::Array, *element),
            Type::Str => (Iteration::Str, Type::Char),
            Type::Range => (Iteration::Range, Type::Int),
            Type::Map(key, value) => (Iteration::Map, Type::Tuple(vec![*key, *value])),
            ty @ (Type::Error | Type::Never) => return ty,
            other => return self.error(CheckErrorKind::NotIterable(other), pos),
        };
        self.resolved.loops.insert(iter.pos, iteration);
        item
    }

    // `e?` returns `None` or `Err(e)` from the function as it is, so the
    // function must return the same kind of enum, with the same error.
    fn try_expr(&mut self, operand: &Expr, pos: Pos) -> Type {
        let found = match self.expr_or_ref(operand) {
            ty @ Type::Ref { .. } => return self.error(CheckErrorKind::NotTryable(ty), pos),
            ty => self.as_value(ty, operand),
        };
        let (name, ok, error) = match &found {
            Type::Named(name, _) if name == OPTION => (OPTION, "Some", None),
            Type::Named(name, args) if name == RESULT => (RESULT, "Ok", Some(args[1].clone())),
            Type::Error | Type::Never => return found,
            _ => return self.error(CheckErrorKind::NotTryable(found), pos),
        };
        let Some(TypeKind::Enum(variants)) = (self.types.iter())
            .find(|info| info.name == name)
            .map(|info| &info.kind)
        else {
            panic!("the prelude declares {name}");
        };
        let index = variants.iter().position(|v| v.name == ok);
        (self.resolved.tries).insert(pos, index.expect("the prelude declares the variant"));
        let ret = self.ret.clone();
        if self.infer_ret {
            let passed = std::iter::once(Type::Never).chain(error).collect();
            self.ret = self.join(ret, Type::Named(name.to_string(), passed), pos);
        } else {
            match (&ret, error) {
                (Type::Error, _) => {}
                (Type::Named(n, args), Some(error)) if n == name => {
                    if unify(&args[1], &error).is_none() {
                        self.error(CheckErrorKind::TryError { error, ret }, pos);
                    }
                }
                (Type::Named(n, _), None) if n == name => {}
                _ => {
                    self.error(CheckErrorKind::TryReturn { needs: name, ret }, pos);
                }
            }
        }
        let Type::Named(_, mut args) = found else {
            unreachable!("matched above");
        };
        args.swap_remove(0)
    }

    fn print(&mut self, name: &str, args: &[Expr], pos: Pos) -> Type {
        if let [arg] = args {
            self.value_behind(arg);
        } else {
            self.builtin_args(name, 1, args, pos);
        }
        Type::Unit
    }

    fn read_line(&mut self, args: &[Expr], pos: Pos) -> Type {
        if !args.is_empty() {
            self.builtin_args(READ_LINE, 0, args, pos);
        }
        Type::Named(OPTION.to_string(), vec![Type::Str])
    }

    fn program_args(&mut self, args: &[Expr], pos: Pos) -> Type {
        if !args.is_empty() {
            self.builtin_args(ARGS, 0, args, pos);
        }
        Type::Array(Box::new(Type::Str))
    }

    fn assert(&mut self, args: &[Expr], pos: Pos) -> Type {
        if let [condition] = args {
            let found = self.expr(condition);
            self.expect(&Type::Bool, &found, value_pos(condition));
        } else {
            self.builtin_args(ASSERT, 1, args, pos);
        }
        Type::Unit
    }

    // Nothing runs after it, as after `return`, so it fits any type.
    fn panic(&mut self, args: &[Expr], pos: Pos) -> Type {
        self.str_args(PANIC, 1, args, pos);
        self.diverges = true;
        Type::Never
    }

    // Like `panic`, it fits any type.
    fn exit(&mut self, args: &[Expr], pos: Pos) -> Type {
        if let [code] = args {
            let found = self.expr(code);
            self.expect(&Type::Int, &found, value_pos(code));
        } else {
            self.builtin_args(EXIT, 1, args, pos);
        }
        self.diverges = true;
        Type::Never
    }

    // The arguments of a call of a built-in function that takes `expected`
    // strings.
    fn str_args(&mut self, name: &str, expected: usize, args: &[Expr], pos: Pos) {
        if args.len() != expected {
            self.builtin_args(name, expected, args, pos);
            return;
        }
        for arg in args {
            let found = self.expr(arg);
            self.expect(&Type::Str, &found, value_pos(arg));
        }
    }

    // The arguments of a call of a built-in function that takes `expected`
    // of them, but not as many as there are.
    fn builtin_args(&mut self, name: &str, expected: usize, args: &[Expr], pos: Pos) {
        let kind = CheckErrorKind::ArgumentCount {
            name: name.to_string(),
            expected,
            found: args.len(),
        };
        self.error(kind, pos);
        self.args(args);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;
    use crate::prelude;

    fn parse(input: &str) -> Program {
        Parser::new(tokenize(input).unwrap()).parse().unwrap()
    }

    fn check_program(input: &str) -> Checked {
        let mut checked = check(&parse(input), &prelude::env());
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
    fn try_operator() {
        let ok = "fn p(s: str) -> Result<int, str> { Result::Ok(s.len()) }
            fn f(s: str) -> Option<int> { Option::Some(s.to_int()? + 1) }
            fn g(s: str) -> Result<[int], str> { Result::Ok([p(s)?]) }
            fn h(r: &Option<int>) -> Option<str> { let n: int = (*r)?; Option::Some(\"{n}\") }
            let c = |s: str| Option::Some(s.to_int()?);
            let d: Option<int> = c(\"1\");
            f(\"1\"); let _ = g(\"1\"); h(&d);";
        assert_eq!(warnings(ok), Vec::<String>::new());
        let p = "fn p() -> Result<int, int> { Result::Ok(1) }\n";
        assert_eq!(
            errors(&format!(
                "{p}fn a() -> int {{ 1? }}
fn b(s: str) -> int {{ s.to_int()? }}
fn c() -> Option<int> {{ Option::Some(p()?) }}
fn d() -> Result<int, str> {{ Result::Ok(p()?) }}
fn e(s: str) -> Result<int, int> {{ Result::Ok(s.to_int()?) }}
fn f(r: &Option<int>) -> Option<int> {{ r? }}
fn g() -> Option<bool> {{ let x: str = \"1\".to_int()?; Option::None }}"
            )),
            [
                "2:18: cannot use '?' on int",
                "3:33: '?' needs the function to return Option, but it returns int",
                "4:41: '?' needs the function to return Result, but it returns Option<int>",
                "5:44: '?' passes on Err(int), but the function returns Result<int, str>",
                "6:57: '?' needs the function to return Option, but it returns Result<int, int>",
                "7:41: cannot use '?' on &Option<int>",
                "8:51: expected str, found int",
            ]
        );
    }

    #[test]
    fn formats() {
        let vars = "let n = 1; let x = 1.5; let s = \"a\";\n";
        for code in [
            "\"{n:5}{n:05}{x:.2}{x:08.2}{x:e}{x:09.2e}{s:5}{[x]:>9}{Some(s):<9}\"",
            "fn f(x: &float) -> str { \"{*x:.1}\" } f(&x) + s + \"{n}\"",
            "const S: str = \"{1.5:.2}\"; S + s + \"{n}{x}\"",
        ] {
            assert_eq!(warnings(&format!("{vars}{code}")), [""; 0], "{code}");
        }
        for (code, error) in [
            ("\"{n:.2}\"", "2:4: '.2' needs a float, found int"),
            ("\"{[x]:5.1}\"", "2:6: '.1' needs a float, found [float]"),
            (
                "\"{s:05}\"",
                "2:4: '0' before a width needs a number, found str",
            ),
            (
                "fn f<T>(t: T) -> str { \"{t:05}\" }",
                "2:27: '0' before a width needs a number, found T",
            ),
            ("\"{n:e}\"", "2:4: 'e' needs a float, found int"),
            ("\"{s:08.2e}\"", "2:4: 'e' needs a float, found str"),
            ("\"{y:e}\"", "2:3: undefined variable: y"),
            ("\"{x:x}\"", "2:4: 'x' needs an int, found float"),
            ("\"{s:08b}\"", "2:4: 'b' needs an int, found str"),
            ("\"{y:.2}\"", "2:3: undefined variable: y"),
            ("\"{y:x}\"", "2:3: undefined variable: y"),
        ] {
            assert_eq!(errors(&format!("{vars}{code}")), [error], "{code}");
        }
    }

    #[test]
    fn interpolation() {
        assert_eq!(
            warnings(r#"fn f() {} let s: str = "{1}{[1]}{f}{(1, 'c')}{["a": true]}"; s"#),
            Vec::<String>::new()
        );
        assert_eq!(
            errors("let x = 1;\nlet s: int = \"{x + true} {y}\";"),
            [
                "2:14: expected int, found str",
                "2:20: expected int, found bool",
                "2:27: undefined variable: y",
            ]
        );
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
            "enum O<T> { S(T), N }
             fn or<T>(o: O<T>, d: T) -> T { match o { O::S(x) => x, O::N => d } }
             let a: [int] = [];
             or(O::S(1), 2) + or(O::N, 3);
             let n: O<[int]> = O::N;
             or(n, [1]).len() + or(O::S(a), []).len();
             let o = if true { O::N } else { O::S(\"a\") };
             o == O::N",
            "struct P<A, B> { a: A, b: B }
             impl<A, B> P<A, B> {
                 fn swap(self) -> P<B, A> { P { a: self.b, b: self.a } }
                 fn set<C>(self, c: C) -> P<C, B> { P { a: c, b: self.b } }
             }
             impl P<int, int> { fn sum(&self) -> int { self.a + self.b } }
             let p = P { a: 1, b: \"x\" }.swap();
             let s: str = p.a;
             let mut q = p.set(2).swap().set(3);
             q.b = 4;
             q.sum()",
            "struct S<T> { items: [T] }
             impl<T> S<T> {
                 fn new() -> S<T> { S { items: [] } }
                 fn push(&mut self, x: T) { self.items.push(x); }
             }
             fn map<T, U>(a: [T], f: fn(T) -> U) -> [U] {
                 let mut out: [U] = [];
                 for x in a { out.push(f(x)); }
                 out
             }
             fn neg(x: int) -> bool { x < 0 }
             let mut s: S<bool> = S::new();
             for b in map([1, -1], neg) { s.push(b); }
             s.items",
            "enum L<T> { C(T, [L<T>]), N } enum O<T> { S(T), N }
             struct W { o: O<[W]> }
             fn len<T>(l: L<T>) -> int { match l { L::C(_, r) => 1 + len(r[0]), L::N => 0 } }
             len(L::C(true, [L::N]))",
            "fn has<T: Eq>(a: [T], x: T) -> bool { for y in a { if y == x { return true; } } false }
             fn has_both<U: Eq>(a: [U], x: U, y: U) -> bool { has(a, x) && has(a, y) }
             struct P<T> { a: T, b: T }
             impl<T: Eq> P<T> { fn same(&self) -> bool { self.a == self.b } }
             has([Option::Some((1, [true]))], Option::None) || has_both([\"a\"], \"a\", \"b\")
                 || { let p = P { a: [1], b: [] }; p.same() }",
            "fn max<T: Ord>(a: T, b: T) -> T { if a >= b { a } else { b } }
             fn min<U: Ord>(a: U, b: U) -> U { if max(a, b) == a { b } else { a } }
             min(1, 2) < max(3, 4) && min(\"a\", \"b\") <= \"a\"",
            "fn max<T: Ord>(a: T, b: T) -> T { if a >= b { a } else { b } }
             let e: [int] = [];
             false < true && [(1, [true])] < [(2, [])] && e < [] && max(e, [1]) > []",
            "struct P<T> { a: T, b: [P<T>] } enum E { A(P<int>), B }
             let p = P { a: 1, b: [] };
             fn max<T: Ord>(a: T, b: T) -> T { if a >= b { a } else { b } }
             E::A(p) < E::B && max(Option::Some(p), Option::None) >= Option::None",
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
    fn else_of_let_has_to_leave() {
        let stays =
            "'else' of 'let' must leave with 'return', 'break', 'continue', 'panic' or 'exit'";
        for body in [
            "print(1);",
            "if c { return 1; }",
            "5",
            "while true { return 1; }",
        ] {
            assert_eq!(
                errors(&format!(
                    "fn f(c: bool) -> int {{ let Some(n) = Some(1) else {{ {body} }}; n }}"
                )),
                [format!("1:46: {stays}")],
                "{body}"
            );
        }
        assert_eq!(
            warnings(
                "fn f(c: bool) -> int {
                     let Some(n) = Some(1) else { if c { return 1; } else { panic(\"no\"); } };
                     n
                 }
                 f(true)"
            ),
            [] as [String; 0]
        );
    }

    #[test]
    fn values_of_loops() {
        for code in [
            "fn f() -> int { loop { if true { break 1; } } }",
            "fn f() -> int { loop { while true { break; } } }",
            "fn f() -> int { loop { return 1; } }",
            "fn f() -> int { let Some(n) = Some(1) else { loop {} }; n }",
            "let o: Option<str> = loop { break None; };",
            "let o = loop { if true { break None; } break Some(1); }; o == Some(2)",
            "let f: fn(int) -> int = loop { break |a| a + 1; };",
            "loop { loop { break 1; }; break \"a\"; }",
        ] {
            assert_eq!(errors(code), [""; 0], "{code}");
        }
        for (code, error) in [
            (
                "while true { break 5; }",
                "1:14: 'break' can give a value only in 'loop'",
            ),
            (
                "loop { for _ in 0..3 { break 5; } }",
                "1:24: 'break' can give a value only in 'loop'",
            ),
            (
                "loop { if true { break 1; } break \"a\"; }",
                "1:35: expected int, found str",
            ),
            (
                "loop { if true { break 1; } break; }",
                "1:29: expected int, found ()",
            ),
            ("loop { 5 }", "1:8: expected (), found int"),
            (
                "fn f() -> int { loop { break; } }",
                "1:17: expected int, found ()",
            ),
            (
                "let Some(_n) = Some(1) else { loop { break; } };",
                "1:24: 'else' of 'let' must leave with 'return', 'break', 'continue', 'panic' or 'exit'",
            ),
            (
                "loop { let a = [1]; break &a; }",
                "1:27: a reference can only be passed as an argument, taken with & in a let or returned",
            ),
            (
                "let mut a = [1]; let r = &mut a; loop { a.push(1); r.push(2); }",
                "1:41: cannot borrow a as mutable more than once at a time",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
        assert_eq!(
            warnings("loop { break Ok(1); } print(\"\");"),
            ["1:1: unused Result: an error in it is lost"]
        );
    }

    #[test]
    fn constants() {
        for code in [
            "fn f() -> int { B } const B: int = A * 2; const A: int = 1; f();",
            "struct P { x: [int] } const P1: P = P { x: [1] }; const Q: P = P { ..P1 };",
            "const A: [int] = [1, 2]; const B: int = A[0]; const C: [int] = A[..1];",
            "const O: Option<int> = None; const E: [int] = []; const M: Map<str, int> = [:];",
            "const R: Range = 0..3; const S: str = \"{R}\"; const T: (int, bool) = (-1, !true);",
            "const F: fn(int) -> Option<int> = Some; const O: Option<int> = Some(1);",
            "const A: [int] = [1]; let mut a = A; a.push(2); let r = &A; r.len();",
        ] {
            assert_eq!(errors(code), [""; 0], "{code}");
        }
        for (code, error) in [
            ("const A: int = true;", "1:16: expected int, found bool"),
            (
                "const A: int = 1; const A: int = 2;",
                "1:25: duplicate constant: A",
            ),
            ("fn A() {} const A: int = 2;", "1:17: duplicate constant: A"),
            ("const A: int = A;", "1:7: constant A needs its own value"),
            ("const A: int = 1; A = 2;", "1:19: cannot change constant A"),
            (
                "const A: int = 1; A += 2;",
                "1:19: cannot change constant A",
            ),
            (
                "const A: [int] = [1]; A[0] = 2;",
                "1:23: cannot change constant A",
            ),
            (
                "const A: Map<str, int> = [:]; A[\"b\"] = 2;",
                "1:31: cannot change constant A",
            ),
            (
                "const A: [[int]] = [[1]]; A[0].push(2);",
                "1:32: cannot change constant A",
            ),
            (
                "const A: [int] = [1]; fn f(a: &mut [int]) { a.pop(); } f(&mut A);",
                "1:63: cannot change constant A",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
        // `C` needs a cycle but is not in it.
        assert_eq!(
            errors("const A: int = B; const B: int = A; const C: int = A;"),
            [
                "1:7: constant A needs its own value",
                "1:25: constant B needs its own value"
            ]
        );
    }

    #[test]
    fn char_range_patterns() {
        for (code, expected) in [
            (
                "match 'b' { 'a'..=5 => 1, _ => 2 }",
                "1:19: expected char, found int",
            ),
            (
                "match 'b' { 5..='a' => 1, _ => 2 }",
                "1:17: expected int, found char",
            ),
            (
                "match 5 { 'a'..='z' => 1, _ => 2 }",
                "1:11: expected int, found char",
            ),
            (
                "const A: char = 'a'; match 'b' { A..=5 => 1, _ => 2 }",
                "1:38: expected char, found int",
            ),
            (
                "match 'b' { ..='b' => 1, 'd'.. => 2 }",
                "1:1: match is not exhaustive: add a _ arm",
            ),
            (
                "match ('b', true) { ('a'..='z', true) => 1, ('m', _) => 2, (_, true) => 3 }",
                "1:1: match is not exhaustive: ('a'..='l', false), ('n'..='z', false), (_, false) are not covered",
            ),
        ] {
            assert_eq!(errors(code), [expected], "{code}");
        }
        for (code, expected) in [
            (
                "match 'b' { 'a'..='y' => 1, 'b' => 2, _ => 3 }",
                Some("1:29: unreachable pattern"),
            ),
            ("match 'b' { 'a'..='y' => 1, 'y'..='z' => 2, _ => 3 }", None),
            (r"match 'b' { ..='\u{d7ff}' => 1, '\u{e000}'.. => 2 }", None),
            (
                r"match 'b' { ..='\u{d7ff}' => 1, '\u{e000}'.. => 2, _ => 3 }",
                Some("1:52: unreachable pattern"),
            ),
        ] {
            let found = warnings(code);
            assert_eq!(found, Vec::from_iter(expected), "{code}");
        }
    }

    #[test]
    fn constants_in_patterns() {
        let consts = "const W: int = 8; const S: str = \"s\"; const B: bool = true;
const F: float = 1.5; const D: [str] = [];
";
        for code in [
            "match 1 { W => 1, 0..W => 2, W.. => 3, 0..=W => 4, _ => 5 };",
            "match (\"a\", true) { (S, B) => 1, (_, true) => 2, (_, false) => 3 };",
            "match Some(1) { Some(W | 9) => 1, Some(_) => 2, None => 3 };",
        ] {
            let code = format!("{consts}{code}");
            assert_eq!(errors(&code), [""; 0], "{code}");
            assert_eq!(warnings(&code), [""; 0], "{code}");
        }
        for (code, error) in [
            (
                "match \"a\" { W => 1, _ => 2 };",
                "3:13: expected str, found int",
            ),
            (
                "match 1.5 { F => 1, _ => 2 };",
                "3:13: a float cannot be a pattern",
            ),
            (
                "match D { D => 1, _ => 2 };",
                "3:11: a constant of type [str] cannot be a pattern",
            ),
            (
                "match 1 { 0..S => 1, _ => 2 };",
                "3:14: expected int, found str",
            ),
            (
                "match \"a\" { ..W => 1, _ => 2 };",
                "3:13: expected str, found int",
            ),
            // The values of constants do not count here.
            (
                "match 1 { ..W => 1, W.. => 2 };",
                "3:1: match is not exhaustive: add a _ arm",
            ),
            (
                "match true { B => 1, false => 2 };",
                "3:1: match is not exhaustive: true is not covered",
            ),
            (
                "let (W, _) = (1, 2);",
                "3:5: pattern does not match every value: (_, _) is not covered",
            ),
        ] {
            assert_eq!(errors(&format!("{consts}{code}")), [error], "{code}");
        }
        let code = "match 1 { W => 1, 8 => 2, W => 3, 0..W => 4, 0..W | W => 5, _ => 6, W => 7 };";
        let unreachable = |column| format!("3:{column}: unreachable pattern");
        assert_eq!(
            warnings(&format!("{consts}{code}")),
            [27, 46, 69].map(unreachable)
        );
    }

    #[test]
    fn values_of_constants() {
        for (value, what) in [
            ("f()", "call functions"),
            ("print(1)", "call functions"),
            ("[1].len()", "call functions"),
            ("f", "use functions"),
            ("|| 1", "use closures"),
            ("&1", "use references"),
            ("{ 1 }", "use blocks"),
            ("if true { 1 } else { 2 }", "use 'if'"),
            ("match 1 { _ => 1 }", "use 'match'"),
            ("loop {}", "use loops"),
            ("a = 1", "change variables"),
        ] {
            let code = format!("fn f() -> int {{ 1 }} const A: int = {value};");
            let found = errors(&code);
            let error = format!(": the value of a constant cannot {what}");
            assert!(found.len() == 1 && found[0].ends_with(&error), "{found:?}");
        }
        assert_eq!(
            errors("const A: [int] = [f(), 1 + g()]; fn f() {} fn g() {}"),
            [
                "1:19: the value of a constant cannot call functions",
                "1:28: the value of a constant cannot call functions"
            ]
        );
    }

    #[test]
    fn conditions_with_let() {
        for code in [
            "let x = Some(1); if let Some(n) = x && n > 0 && let Some(m) = Some(n) { m; }",
            "let x = Some(1); if let Some(x) = x && x > 0 { x + 1; }",
            "let x = Some(1); if true && let Some(n) = x { n } else { 2 };",
            "if let n = 1 && let m = n * 2 && m > 1 { m; }",
            // A later condition may not be reached.
            "fn f(x: Option<int>) -> int { if let Some(1) = x && return 1 { 2 } else { 3 } }",
        ] {
            assert_eq!(errors(code), [""; 0], "{code}");
            assert_eq!(warnings(code), [""; 0], "{code}");
        }
        for (code, error) in [
            ("if let 1 = 1 && 2 {}", "1:17: expected bool, found int"),
            ("if 2 && let 1 = 1 {}", "1:4: expected bool, found int"),
            (
                "if let Some(n) = Some(1) && n > 0 {} else { n; }",
                "1:45: undefined variable: n",
            ),
            (
                "if let Some(n) = Some(1) && n > 0 {} n;",
                "1:38: undefined variable: n",
            ),
            (
                "if let 1 = n && let Some(n) = Some(1) && n > 0 {}",
                "1:12: undefined variable: n",
            ),
            (
                "fn f(x: Option<int>) -> int { while let Some(1) = x && return 1 {} }",
                "1:31: expected int, found ()",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
        assert_eq!(
            warnings("while let Some(n) = Some(1) && let m = 2 && let k = 3 { k; }"),
            ["1:16: unused variable: n", "1:36: unused variable: m"]
        );
    }

    #[test]
    fn assignments_of_parts() {
        let vars = "let mut a = 1; let mut b = [2]; let c = 3; let t = (1, \"x\"); a; b; c; t;\n";
        for code in [
            "(a, b) = (2, []); (_, (a, b[0])) = (true, (1, a)); (a, a) = (1, 2);",
            "(a,) = (5,); (a, _) = t; match a { 1 => (a, _) = t, _ => {} }",
            "fn f() -> int { let mut n = 0; (n, _) = return 1; n }",
        ] {
            assert_eq!(errors(&format!("{vars}{code}")), [""; 0], "{code}");
        }
        for (code, error) in [
            ("(a, b[0]) = (1, \"x\");", "2:17: expected int, found str"),
            ("(a, a) = t;", "2:10: expected int, found str"),
            (
                "(a, b) = (1, 2, 3);",
                "2:10: expected (int, [int]), found (int, int, int)",
            ),
            ("(a, _) = 5;", "2:10: expected (int, _), found int"),
            (
                "(a, _) = (a, _) = (1, 2);",
                "2:10: expected (int, _), found ()",
            ),
            (
                "(a, (a, _)) = (1, 2);",
                "2:19: expected (int, _), found int",
            ),
            (
                "(a, c) = (1, 2);",
                "2:5: cannot assign to immutable variable: c",
            ),
            ("(a, z) = (1, 2);", "2:5: undefined variable: z"),
            (
                "const K: int = 1; (a, K) = (1, 2);",
                "2:23: cannot change constant K",
            ),
            (
                "let r = &b; (b[0], _) = (1, 2); r.len();",
                "2:14: cannot assign to b because it is borrowed",
            ),
            (
                "let mut r = &a; (r, _) = (1, 2); *r;",
                "2:27: expected &int, found int",
            ),
        ] {
            assert_eq!(errors(&format!("{vars}{code}")), [error], "{code}");
        }
        assert_eq!(
            errors(&format!("{vars}(a[0], a) = 7;")),
            [
                "2:2: cannot index a value of type int",
                "2:13: expected (_, int), found int"
            ]
        );
    }

    #[test]
    fn variables_of_let_else() {
        // Not in `else`, which is the only error there.
        assert_eq!(
            errors("fn f() -> int { let Some(n) = Some(1) else { print(n); }; n }"),
            ["1:52: undefined variable: n"]
        );
        assert_eq!(
            warnings(
                "fn f() { let k = 1; let Some(n) = Some(1) else { print(k); return; }; } f();"
            ),
            ["1:30: unused variable: n"]
        );
        assert_eq!(
            warnings("let (a, b) = (1, 2) else { panic(\"no\"); }; a + b"),
            ["1:5: the pattern of let else matches every value"]
        );
    }

    #[test]
    fn built_in_variants_are_shown_without_their_enum() {
        assert_eq!(
            errors("match Some(true) { Some(true) => 1 };"),
            ["1:1: match is not exhaustive: None, Some(false) are not covered"]
        );
        for (code, error) in [
            ("Some(1, 2);", "1:1: Some expects 1 argument, got 2"),
            ("Result::Err();", "1:1: Err expects 1 argument, got 0"),
            (
                "match Some(1) { Some(_, _) => 1, None => 2 };",
                "1:17: Some has 1 field, but the pattern has 2",
            ),
            (
                "{ enum Option { Some(int) } Option::Some(); }",
                "1:29: Option::Some expects 1 argument, got 0",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
        assert_eq!(
            errors("fn f(r: Result<int, str>) { let Ok(_x) = r; }"),
            ["1:33: pattern does not match every value: Err(_) is not covered"]
        );
        // A pattern, not a variable.
        assert_eq!(
            errors("let None = 5;"),
            ["1:5: expected int, found Option<_>"]
        );
    }

    #[test]
    fn changing_a_variant_without_fields() {
        assert_eq!(
            errors("enum E { A } impl E { fn f(&mut self) {} } E::A.f();"),
            ["1:49: can only borrow a variable or an element of one"]
        );
    }

    // A borrowed value that is not in a variable is a new one, so a later
    // change to a variable does not conflict with it.
    #[test]
    fn borrowing_temporaries() {
        assert_eq!(
            warnings(
                "struct C { n: int } impl C { fn get(&self) -> int { self.n } }
                 fn make() -> C { C { n: 1 } }
                 fn sum(a: &[int]) -> int { a.len() }
                 fn both(_a: &mut [int], _b: &[int]) {}
                 let mut a = [1, 2];
                 let s = &a[0..1];
                 a.push(3);
                 both(&mut a, &a[1..]);
                 let r = &make();
                 make().get() + sum(&[1]) + sum(s) + r.get() + (&make()).n"
            ),
            [] as [String; 0]
        );
    }

    // A statement of the block that declares `r` points it at another
    // place, so the old one is no longer borrowed.
    #[test]
    fn copying_and_repointing_references() {
        assert_eq!(
            warnings(
                "fn f(x: &mut [int]) { x.push(1); }
                 fn g(r: &mut [int]) -> int { f(&mut *r); let s = r; s.len() }
                 let mut a = [0];
                 let mut b = [1];
                 let mut r = &mut a;
                 r.push(2);
                 r = &mut b;
                 a.push(3);
                 let s = r;
                 s.push(4);
                 let x = 1;
                 let mut p = &x;
                 let y = 2;
                 p = &y;
                 let q = &*p;
                 g(&mut a) + *q"
            ),
            [] as [String; 0]
        );
    }

    // A returned reference borrows what the references passed to the call
    // lead to, the receiver of `&mut self` included.
    #[test]
    fn returning_references() {
        assert_eq!(
            warnings(
                "struct P { x: int }
                 impl P { fn x(&mut self) -> &mut int { &mut self.x } }
                 fn first(a: &mut [int]) -> &mut int { let r = &mut a[0]; r }
                 fn pick(a: &int, b: &int, c: bool) -> &int { if c { return a; } b }
                 fn inc(x: &mut int) { *x += 1; }
                 let mut a = [1];
                 let r = first(&mut a);
                 *r = 2;
                 inc(first(&mut a));
                 let mut p = P { x: 1 };
                 let x = p.x();
                 *x += a[0];
                 let g = first;
                 *pick(&a[0], &p.x, true) + *g(&mut a)"
            ),
            [] as [String; 0]
        );
    }

    #[test]
    fn struct_with_references() {
        let c = "struct C { r: &mut [int], n: int } struct V { r: &[int] }";
        for input in [
            "let mut a = [1]; let c = C { r: &mut a, n: 2 }; c.r.push(c.n); a.push(3);",
            "let a = [1]; let v = V { r: &a }; let w = V { r: v.r }; print(v.r[0] + w.r.len());",
            "fn f(c: C) -> &mut [int] { c.r } fn g(a: &mut [int]) -> C { C { r: a, n: 0 } }
             let mut a = [1]; f(g(&mut a)).push(2); g(&mut a).r[0] = 3;",
            "let mut a = [1]; let mut b = [2]; let mut c = C { r: &mut a, n: 0 };
             c = C { r: &mut b, n: 1 }; a.push(1); c.r.push(2);",
            "let mut n = 0; struct K { n: &mut int } let k = K { n: &mut n }; *k.n += 1; print(n);",
            "fn bump(n: &mut int) { *n += 1; } struct K { n: &mut int } let mut n = 0;
             let k = K { n: &mut n }; bump(&mut *k.n); let r = &*k.n; print(*r);",
            "fn g(a: &mut [int]) -> C { C { r: a, n: 0 } } let mut a = [1]; *g(&mut a).r = [2];",
            "struct S { x: int } fn f(r: &mut S) { let p = &mut (*r).x; *p = 1; }",
        ] {
            assert_eq!(
                warnings(&format!("{c} {input}")),
                Vec::<String>::new(),
                "{input}"
            );
        }
    }

    #[test]
    fn struct_with_references_errors() {
        let cases = [
            (
                "struct C { r: &mut [int] } let mut a = [1]; let c = C { r: &mut a }; a.push(2); c.r.push(3);",
                "1:70: cannot borrow a as mutable more than once at a time",
            ),
            (
                "struct C { r: &mut [int] } let mut a = [1]; let c = C { r: &mut a }; let d = c; print(a.len()); d.r.push(3);",
                "1:87: cannot use a because it is borrowed as mutable",
            ),
            (
                "struct V { r: &[int] } let a = [1]; let v = V { r: &a }; v.r.push(1);",
                "1:62: cannot change a value behind a & reference: v.r",
            ),
            (
                "struct V { r: &[int] } let a = [1]; let v = V { r: &a }; v.r[0] = 1;",
                "1:58: cannot change a value behind a & reference: v.r",
            ),
            (
                "struct C { r: &mut [int] } let mut a = [1]; let mut b = [2]; let c = C { r: &mut a }; c.r = &mut b;",
                "1:87: cannot point c.r at another place",
            ),
            (
                "struct C { r: &mut [int] } let mut a = [1]; let c = C { r: &mut a }; print(c);",
                "1:76: C holds references, so it can only be passed as an argument, taken by a let or returned",
            ),
            (
                "struct C { r: &mut [int] } struct D { c: C }",
                "1:39: a field cannot hold C, which holds references",
            ),
            (
                "struct C { r: &mut [int] } enum E { A([C]) }",
                "1:37: a field cannot hold C, which holds references",
            ),
            (
                "struct C { r: &mut [int] } fn f() -> C { let mut a = [1]; C { r: &mut a } }",
                "1:66: cannot return a reference to a, which ends with the function",
            ),
            (
                "struct C { r: &mut [int] } fn f(_c: &C) {}",
                "1:33: cannot take a reference to C, which holds references",
            ),
            (
                "struct C { r: &mut [int] } let mut a = [1]; let c = C { r: &mut a }; let _p = &c;",
                "1:79: cannot take a reference to C, which holds references",
            ),
            (
                "struct C { r: &mut [int] } fn id<T>(x: T) -> T { x } let mut a = [1]; let _c = id(C { r: &mut a });",
                "1:83: a type parameter cannot stand for a reference or a struct that holds one",
            ),
            (
                "struct V { r: &int } let _v = V { r: &1 };",
                "1:38: a value that is in no variable does not live as long as V",
            ),
            (
                "struct C { r: &mut [int] } let mut a = [1]; let c = C { r: &mut a }; let q = c.r; c.r.push(1); q.push(2);",
                "1:83: cannot borrow c as mutable more than once at a time",
            ),
            (
                "struct C { r: &mut [int] } let mut a = [1]; let c = C { r: &mut a }; *c.r[0] = 1;",
                "1:71: int cannot be dereferenced",
            ),
            (
                "struct K { n: &int } fn bump(n: &mut int) {} let n = 0; let k = K { n: &n }; bump(&mut *k.n);",
                "1:88: cannot change a value behind a & reference: k.n",
            ),
            (
                "struct S { x: int } let s = S { x: 1 }; let _p = &mut *s.x;",
                "1:55: int cannot be dereferenced",
            ),
            (
                "struct S { x: int } let s = S { x: 1 }; *s.x = 2;",
                "1:42: int cannot be dereferenced",
            ),
            (
                "struct V { r: &[int] } fn f(r: &[int]) -> V { V { r: r } } let a = [1]; *f(&a).r = [2];",
                "1:80: cannot change a value behind a & reference that a call returns",
            ),
            (
                "fn f() -> [int] { [1] } *f()[0] = 1;",
                "1:29: int cannot be dereferenced",
            ),
            (
                "struct V { r: &[int] } fn f(r: &[int]) -> V { V { r: r } } let a = [1]; f(&a).r[0] = 9;",
                "1:73: cannot change a value behind a & reference that a call returns",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(error(input), expected, "{input}");
        }
        assert_eq!(
            errors(
                "struct C { r: &mut [int] } let mut a = [1]; let c = C { r: &mut a }; let _f = || c.r.len();"
            ),
            ["1:79: a closure cannot capture c, which holds a reference"]
        );
        assert_eq!(
            errors(
                "struct C { r: &mut [int] } let mut x = [1]; let mut c = C { r: &mut x };
                 { let mut b = [2]; c = C { r: &mut b }; } c.r.push(1);"
            ),
            ["2:48: b does not live as long as c"]
        );
    }

    #[test]
    fn returned_reference_errors() {
        assert_eq!(
            error("fn f(a: [int]) -> &int { &a[0] }"),
            "1:26: cannot return a reference to a, which ends with the function"
        );
        assert_eq!(
            error("fn f(a: &int) -> &int { let x = 1; let r = &x; if true { return r; } a }"),
            "1:44: cannot return a reference to x, which ends with the function"
        );
        assert_eq!(
            error(
                "fn f(a: &mut [int]) -> &mut int { let mut b = [1]; g(&mut b) } fn g(a: &mut [int]) -> &mut int { &mut a[0] }"
            ),
            "1:54: cannot return a reference to b, which ends with the function"
        );
        assert_eq!(
            error("fn mk() -> int { 1 } fn f(_a: &int) -> &int { &mk() }"),
            "1:47: cannot return a reference to a value that is in no variable"
        );
        assert_eq!(
            error("fn f(_a: &int) -> &int { let r = &[1][0]; r }"),
            "1:43: cannot return a reference to a value that is in no variable"
        );
        assert_eq!(
            error("fn f(a: &[int]) -> &int { &a[0] } let r = f(&[1]); print(*r);"),
            "1:45: a value that is in no variable does not live as long as the reference that the call returns"
        );
        assert_eq!(
            error(
                "fn f(a: &mut [int]) -> &mut int { &mut a[0] } let mut a = [1]; let r = f(&mut a); print(a); *r = 2;"
            ),
            "1:89: cannot use a because it is borrowed as mutable"
        );
        assert_eq!(
            error(
                "fn f(a: &mut [int]) -> &mut int { &mut a[0] } fn g(_x: &mut int, _y: &[int]) {} let mut a = [1]; g(f(&mut a), &a);"
            ),
            "1:111: cannot borrow a as immutable because it is also borrowed as mutable"
        );
        assert_eq!(
            error(
                "fn f(a: &mut [int]) -> &mut int { &mut a[0] } let mut a = [1]; print(f(&mut a) + 1);"
            ),
            "1:70: a reference can only be passed as an argument, taken with & in a let or returned"
        );
        assert_eq!(
            error("fn f(a: &[int]) -> &int { &a[0] } let a = [1]; *f(&a) = 2;"),
            "1:49: cannot change a value behind a & reference that a call returns"
        );
        assert_eq!(
            error("fn f(a: &[int]) -> &[int] { a } let a = [1]; f(&a).push(2);"),
            "1:52: cannot change a value behind a & reference that a call returns"
        );
        assert_eq!(
            error("fn f() -> int { 1 } *f() = 2;"),
            "1:22: int cannot be dereferenced"
        );
        // `b.c()` borrows `b` for the call of `add` on what it returns.
        assert_eq!(
            error(
                "struct C { n: int } impl C { fn add(&mut self, o: &C) { self.n += o.n; } }
                 struct B { c: C } impl B { fn c(&mut self) -> &mut C { &mut self.c } }
                 let mut b = B { c: C { n: 1 } }; b.c().add(&b.c);"
            ),
            "3:61: cannot borrow b as immutable because it is also borrowed as mutable"
        );
        assert_eq!(
            error(
                "fn f(a: &mut [int]) -> &mut int { &mut a[0] } let mut a = [1]; *f(&mut a) = true;"
            ),
            "1:77: expected int, found bool"
        );
        assert_eq!(
            error(
                "fn f(a: &mut [int]) -> &mut int { &mut a[0] } let mut a = [1]; let r = f(&mut a); *f(&mut a) = 2; *r = 1;"
            ),
            "1:86: cannot borrow a as mutable more than once at a time"
        );
    }

    // `f(a).x = v` needs `f` to return a `&mut`, and the fields and indexes
    // after the call to lead to a place.
    #[test]
    fn assignment_after_a_call_errors() {
        assert_eq!(
            error("struct P { x: int } fn f(p: &P) -> &P { p } let p = P { x: 1 }; f(&p).x = 2;"),
            "1:65: cannot change a value behind a & reference that a call returns"
        );
        assert_eq!(
            error("fn f() -> [int] { [1] } f()[0] = 2;"),
            "1:25: cannot assign to a value that a call returns, only through a &mut reference"
        );
        assert_eq!(
            error("fn f() -> [int] { [1] } f()[0] += 2;"),
            "1:25: cannot assign to a value that a call returns, only through a &mut reference"
        );
        assert_eq!(
            error(
                "fn f(a: &mut [int]) -> &mut [int] { a } let mut a = [1, 2]; f(&mut a)[0..1] = [3];"
            ),
            "1:70: cannot assign to a slice"
        );
        assert_eq!(
            error("fn f(a: &mut [int]) -> &mut [int] { a } let mut a = [1]; f(&mut a).x = 3;"),
            "1:68: [int] has no fields"
        );
        assert_eq!(
            error(
                "struct P { x: int } impl P { fn me(&mut self) -> &mut P { self } } let mut p = P { x: 1 }; p.me().x = true;"
            ),
            "1:103: expected int, found bool"
        );
    }

    // While a statement goes on to use the reference that a call returns,
    // as the index, the value of `+=` and the arguments of a method on it
    // do, nothing else uses the places that it leads to. Those of a
    // reference passed to the call count too.
    #[test]
    fn returned_reference_borrows_for_the_rest_of_the_statement() {
        let decls = "struct P { x: int }
             impl P { fn me(&mut self) -> &mut P { self } fn set(&mut self, x: int) { self.x = x; } }
             fn id(p: &mut int) -> &mut int { p }
             fn ys(p: &mut [int]) -> &mut [int] { p }
             let mut a = 1; let mut v = [1]; let mut p = P { x: 1 };";
        let cases = [
            (
                "*id(&mut a) += { a = 5; 1 };",
                "cannot assign to a because it is borrowed",
            ),
            (
                "ys(&mut v)[0] += { v.pop(); 1 };",
                "cannot borrow v as mutable more than once at a time",
            ),
            (
                "ys(&mut v)[v.len()] = 0;",
                "cannot use v because it is borrowed as mutable",
            ),
            (
                "p.me().set(p.x);",
                "cannot use p because it is borrowed as mutable",
            ),
            (
                "ys(&mut v).push(v.len());",
                "cannot use v because it is borrowed as mutable",
            ),
            (
                "print(ys(&mut v)[v.len()]);",
                "cannot use v because it is borrowed as mutable",
            ),
            (
                "let r = &mut v; ys(r).push(v.len());",
                "cannot use v because it is borrowed as mutable",
            ),
        ];
        for (stmt, message) in cases {
            let found = error(&format!("{decls} {stmt}"));
            assert!(found.ends_with(message), "{stmt}: {found}");
        }
        // The value of `=` comes first, and so do the arguments of the call.
        assert_eq!(
            warnings(
                "fn ys(p: &mut [int]) -> &mut [int] { p }
                 let mut v = [1, 2];
                 ys(&mut v)[0] = v.len();
                 let k = v.len();
                 ys(&mut v)[k - 1] += k;
                 v.push(v.len());"
            ),
            Vec::<String>::new()
        );
    }

    // The arguments after a reference passed to a call, or after the value
    // that a method borrows, can read the place but not change it.
    #[test]
    fn arguments_cannot_change_borrowed_places() {
        let decls = "struct P { x: int }
             impl P { fn inc(&mut self, _n: int) {} fn get(&self, _n: int) -> int { 1 } }
             fn f(_a: &mut [int], _n: int) {}
             fn k(_a: &mut [int], _b: &mut [int]) {}
             let mut a = [1]; let mut p = P { x: 1 };";
        let cases = [
            (
                "f(&mut a, { a.push(1); 0 });",
                "cannot borrow a as mutable more than once at a time",
            ),
            (
                "f(&mut a, { a = [2]; 0 });",
                "cannot assign to a because it is borrowed",
            ),
            (
                "p.inc({ p.x = 2; 1 });",
                "cannot assign to p because it is borrowed",
            ),
            (
                "p.get({ p.x = 2; 1 });",
                "cannot assign to p because it is borrowed",
            ),
            (
                "a.push({ a.pop(); 1 });",
                "cannot borrow a as mutable more than once at a time",
            ),
            (
                "let r = &mut a; f(r, { r.push(1); 0 });",
                "cannot borrow r as mutable more than once at a time",
            ),
        ];
        for (stmt, message) in cases {
            let found = error(&format!("{decls} {stmt}"));
            assert!(found.ends_with(message), "{stmt}: {found}");
        }
        // Reported once, though both the borrow and the call reject it.
        let found = check_program(&format!("{decls} k(&mut a, &mut a);"));
        assert_eq!(found.errors.len(), 1);
        assert_eq!(
            warnings(&format!(
                "{decls} f(&mut a, a.len()); p.inc(p.x); a.push(a.len()); let r = &mut a; f(r, r.len());"
            )),
            Vec::<String>::new()
        );
    }

    // A branch that does not mention `r` uses `a` freely if nothing after
    // the branch mentions `r` either.
    #[test]
    fn borrows_end_in_branches() {
        assert_eq!(
            warnings(
                "let mut a = [1];
                 let c = true;
                 let r = &mut a;
                 if c { r.push(1); } else { a.push(2); }
                 let s = &mut a;
                 match c { true => s.push(1), false => a.push(2) }
                 let t = &a;
                 if c { print(t.len()); a.push(3); } else { a.push(4); }
                 let mut i = 0;
                 while i < 2 { let u = &mut a; u.push(i); a.push(i); i += 1; }"
            ),
            [] as [String; 0]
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
    fn irrefutable_pattern_warnings() {
        assert_eq!(
            warnings("if let (a, _) = (1, 2) { a } else { 0 };"),
            ["1:8: the pattern of if let matches every value"]
        );
        assert_eq!(
            warnings("enum E { A(int) } if let E::A(n) | E::A(n) = E::A(3) { n } else { 0 };"),
            ["1:26: the pattern of if let matches every value"]
        );
        assert_eq!(
            warnings("while let _ = 1 { break; }"),
            ["1:11: the pattern of while let matches every value"]
        );
        // A pattern that leaves a value out, or has an error, is not reported.
        assert_eq!(
            warnings("if let n @ 0..=9 = 3 { n } else { 0 };"),
            Vec::<String>::new()
        );
        assert_eq!(
            errors("if let (a, true) = 1 { a } else { 0 };"),
            ["1:8: expected int, found (_, _)"]
        );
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
        let checked = check(&parse("let mut x = 1; x"), &prelude::env());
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
    fn nested_declarations() {
        assert_eq!(
            warnings(
                "fn f() -> int { g() + P::new().x }
                 fn g() -> int { 1 }
                 struct P { x: int }
                 impl P { fn new() -> Self { P { x: 2 } } }
                 fn area(w: int) -> int {
                     let n = square(w);
                     struct P { w: str }
                     impl P { fn new() -> Self { Self { w: \"p\" } } }
                     fn square(n: int) -> int { n * n + f() }
                     let p: P = P::new();
                     let s: str = p.w;
                     let g = { fn g() -> int { 10 } g };
                     let inner = { struct P { x: bool } P { x: true } };
                     let x: bool = inner.x;
                     n + g()
                 }
                 area(2)"
            ),
            ["11:26: unused variable: s", "14:26: unused variable: x"]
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
    fn option_and_result_method_errors() {
        for (input, error) in [
            (
                "Option::Some(1).unwrap_or(\"a\");",
                "1:27: expected int, found str",
            ),
            (
                "impl<T> Option<T> { fn unwrap(self) {} }",
                "1:24: duplicate function: Option::unwrap",
            ),
            (
                "trait A { fn ok(&self); } impl A for Result<int, str> { fn ok(&self) {} }",
                "1:60: duplicate function: Result::ok",
            ),
        ] {
            assert_eq!(errors(input), [error], "{input}");
        }
    }

    #[test]
    fn unused_results() {
        let program = |code: &str| {
            format!(
                "fn f() -> Result<int, str> {{ Result::Ok(1) }}
struct S {{}}
impl S {{ fn m(&self) -> Result<int, str> {{ f() }} }}
{code}"
            )
        };
        for (code, pos) in [
            ("f();", "4:1"),
            ("write_file(\"a\", \"b\");", "4:1"),
            ("append_file(\"a\", \"b\");", "4:1"),
            ("make_dir(\"a\");", "4:1"),
            ("rename(\"a\", \"b\");", "4:1"),
            ("remove_file(\"a\");", "4:1"),
            ("remove_dir(\"a\");", "4:1"),
            ("let s = S {}; s.m();", "4:17"),
            ("f().map_err(|e| e.len());", "4:5"),
            ("fn g() { f(); }", "4:10"),
            ("(|| { f(); })();", "4:7"),
            ("let g = |x| { f(); x + 1 }; g(1);", "4:15"),
            ("let g = f; g();", "4:12"),
            ("match 1 { 1 => f(), _ => f() } print(1);", "4:1"),
            ("if true { f() } else { f() } print(1);", "4:1"),
            ("{ f() } print(1);", "4:3"),
            ("while false { f(); }", "4:15"),
            ("fn g<T>(x: T) -> T { x } g(f());", "4:26"),
        ] {
            let warning = format!("{pos}: unused Result: an error in it is lost");
            assert_eq!(warnings(&program(code)), [warning], "{code}");
        }
        for code in [
            "f().unwrap();",
            "f().is_ok();",
            "f().ok();",
            "let _ = f();",
            "match f() { Result::Ok(_) => print(1), Result::Err(_) => print(2) }",
            "fn g() -> Result<int, str> { f()?; f() }",
            "fn g() -> Result<int, str> { return f(); }",
            "(|| f())().unwrap();",
            "let mut r = f(); r = f(); print(r);",
            "let mut a = [1]; a.pop();",
            "f()",
        ] {
            assert_eq!(warnings(&program(code)), [""; 0], "{code}");
        }
        let own = "fn f() { enum Result { A } let g = || Result::A; g(); }";
        assert_eq!(warnings(own), [""; 0]);
    }

    #[test]
    fn file_function_errors() {
        for (input, error) in [
            ("read_file(5);", "1:11: expected str, found int"),
            ("write_file(\"a\", 5);", "1:17: expected str, found int"),
            ("list_dir(5);", "1:10: expected str, found int"),
            ("is_dir(5);", "1:8: expected str, found int"),
            ("is_dir();", "1:1: is_dir expects 1 argument, got 0"),
            ("make_dir();", "1:1: make_dir expects 1 argument, got 0"),
            ("rename(\"a\");", "1:1: rename expects 2 arguments, got 1"),
            ("rename(\"a\", 5);", "1:13: expected str, found int"),
            ("exists(5);", "1:8: expected str, found int"),
            ("now(1);", "1:1: now expects 0 arguments, got 1"),
            ("clock(1);", "1:1: clock expects 0 arguments, got 1"),
            ("let _t: int = clock();", "1:15: expected int, found float"),
            ("sleep(1);", "1:7: expected float, found int"),
            ("sleep();", "1:1: sleep expects 1 argument, got 0"),
            (
                "random_seed(1);",
                "1:1: random_seed expects 0 arguments, got 1",
            ),
            ("remove_file(5);", "1:13: expected str, found int"),
            (
                "remove_dir(\"a\", \"b\");",
                "1:1: remove_dir expects 1 argument, got 2",
            ),
            (
                "append_file(\"a\");",
                "1:1: append_file expects 2 arguments, got 1",
            ),
            (
                "let _n: int = list_dir(\"a\");",
                "1:15: expected int, found Result<[str], str>",
            ),
            (
                "write_file(\"a\");",
                "1:1: write_file expects 2 arguments, got 1",
            ),
            ("read_file();", "1:1: read_file expects 1 argument, got 0"),
            (
                "let _s: str = read_file(\"a\");",
                "1:15: expected str, found Result<str, str>",
            ),
            (
                "let _n: Result<int, str> = write_file(\"a\", \"b\");",
                "1:28: expected Result<int, str>, found Result<(), str>",
            ),
        ] {
            assert_eq!(errors(input), [error], "{input}");
        }
    }

    #[test]
    fn panic_fits_any_type() {
        for input in [
            "fn f() -> int { panic(\"a\") }",
            "fn f() -> str { panic(\"a\"); }",
            "fn f<T>(o: Option<T>) -> T {
                 match o { Option::Some(x) => x, Option::None => panic(\"a\") }
             }",
            "fn f(x: int) -> str { if x > 0 { \"a\" } else { panic(\"b\") } }",
            "fn f(x: int) -> int { 1 + if x > 0 { x } else { panic(\"b\") } }",
            "let _x: int = panic(\"a\");",
            "fn f(g: fn(int) -> int) -> int { g(1) } f(|x| panic(\"{x}\"));",
            "fn f() -> str { exit(1) }",
            "fn f() -> int { exit(1); }",
            "let _n = match \"1\".to_int() { Some(n) => n, None => { eprint(\"a\"); exit(2) } };",
            "let Some(n) = \"1\".to_int() else { exit(2); }; n",
        ] {
            assert_eq!(warnings(input), [""; 0], "{input}");
        }
    }

    #[test]
    fn panic_errors() {
        for (input, error) in [
            ("panic(5);", "1:7: expected str, found int"),
            ("panic();", "1:1: panic expects 1 argument, got 0"),
            (
                "panic(\"a\", \"b\");",
                "1:1: panic expects 1 argument, got 2",
            ),
            ("let _f = panic;", "1:10: undefined variable: panic"),
            (
                "fn f(x: int) -> int { while x > 0 { panic(\"a\"); } }",
                "1:23: expected int, found ()",
            ),
        ] {
            assert_eq!(errors(input), [error], "{input}");
        }
    }

    #[test]
    fn exit_and_eprint_errors() {
        for (input, error) in [
            ("exit();", "1:1: exit expects 1 argument, got 0"),
            ("exit(1, 2);", "1:1: exit expects 1 argument, got 2"),
            ("exit(\"a\");", "1:6: expected int, found str"),
            ("let _f = exit;", "1:10: undefined variable: exit"),
            ("eprint();", "1:1: eprint expects 1 argument, got 0"),
            ("let _f = eprint;", "1:10: undefined variable: eprint"),
        ] {
            assert_eq!(errors(input), [error], "{input}");
        }
    }

    #[test]
    fn program_args() {
        assert_eq!(warnings("let a: [str] = args(); a"), Vec::<String>::new());
        assert_eq!(
            errors("args(1);\nlet n: int = args();"),
            [
                "1:1: args expects 0 arguments, got 1",
                "2:14: expected int, found [str]",
            ]
        );
    }

    #[test]
    fn read_line() {
        assert_eq!(
            warnings("let s: Option<str> = read_line(); s"),
            Vec::<String>::new()
        );
        assert_eq!(
            warnings("fn read_line() -> int { 1 } read_line() + 1"),
            Vec::<String>::new()
        );
        assert_eq!(
            errors("read_line(1);\nlet s: str = read_line();\nread_line;"),
            [
                "1:1: read_line expects 0 arguments, got 1",
                "2:14: expected str, found Option<str>",
                "3:1: undefined variable: read_line",
            ]
        );
    }

    #[test]
    fn operand_types() {
        assert_eq!(error("1 +\n  true"), "2:3: expected int, found bool");
        assert_eq!(error("-false"), "1:2: expected int, found bool");
        assert_eq!(error("!1"), "1:2: expected bool, found int");
        assert_eq!(error("false < 1"), "1:9: expected bool, found int");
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
            error("fn f(a: int) -> int { a } [f][0](1, 2)"),
            "1:33: fn(int) -> int expects 1 argument, got 2"
        );
        assert_eq!(
            error("fn f(a: int) -> int { a } [f][0](\"s\")"),
            "1:34: expected int, found str"
        );
        assert_eq!(
            error("fn f() -> int { 1 } f()()"),
            "1:24: expected function, found int"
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
            errors("false - true"),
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
        assert_eq!(error("1.len();"), "1:3: no method len on int");
        assert_eq!(error("true.len();"), "1:6: no method len on bool");
        assert_eq!(error("fn f() {} f.len();"), "1:13: fn() has no methods");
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
        assert_eq!(error("let a = [];"), "1:9: type annotations needed for [_]");
        assert_eq!(
            error("let a = [[]];"),
            "1:9: type annotations needed for [[_]]"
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
    fn maps() {
        let input = "let mut m: Map<str, int> = [\"a\": 1]; let n: [str] = m.keys(); \
            let v: [int] = m.values(); let k: Option<int> = m.get(\"a\"); \
            let old: Option<int> = m.insert(\"b\", 2); let e: Map<int, bool> = [:]; \
            for (key, value) in m { let p: (str, int) = (key, value); } \
            n.len() + v.len() + e.len()";
        assert_eq!(errors(input), Vec::<String>::new());
    }

    #[test]
    fn map_errors() {
        assert_eq!(error("[\"a\": 1][1]"), "1:10: expected str, found int");
        assert_eq!(error("[1: \"a\", 2: 3]"), "1:13: expected str, found int");
        assert_eq!(error("[\"a\": 1].get(1)"), "1:14: expected str, found int");
        assert_eq!(
            error("let mut m = [\"a\": 1]; m.insert(\"b\", true);"),
            "1:37: expected int, found bool"
        );
        assert_eq!(
            error("let m = [\"a\": 1]; m.remove(\"a\");"),
            "1:19: cannot borrow immutable variable as mutable: m"
        );
        assert_eq!(
            error("[\"a\": 1] < [\"a\": 1]"),
            "1:10: cannot order values of type Map<str, int>"
        );
        assert_eq!(
            error("fn f() {} [1: f] == [1: f]"),
            "1:18: cannot compare values of type Map<int, fn()>"
        );
        assert_eq!(
            error("fn f() {} [f: 1]"),
            "1:12: cannot order values of type fn()"
        );
        assert_eq!(
            error("let m: Map<int, int> = [:]; m[0..1]"),
            "1:31: expected int, found Range"
        );
        assert_eq!(
            error("let m = [:];"),
            "1:9: type annotations needed for Map<_, _>"
        );
        assert_eq!(
            error("let a: Map<int> = [:];"),
            "1:8: Map expects 2 type arguments, got 1"
        );
        assert_eq!(error("struct Map {}"), "1:8: Map is a built-in type");
    }

    #[test]
    fn written_map_key_errors() {
        assert_eq!(
            error("let m: Map<fn(), int> = [:];"),
            "1:8: cannot order values of type fn()"
        );
        assert_eq!(
            error("fn h() {} let m: Map<fn(), int> = [h: 1];"),
            "1:18: cannot order values of type fn()"
        );
        assert_eq!(
            error("struct S { m: Map<Range, int> }"),
            "1:15: cannot order values of type Range"
        );
        assert_eq!(
            error("struct P { f: fn() } fn g(m: [Map<P, int>]) {}"),
            "1:31: cannot order values of type P"
        );
        assert_eq!(
            error("fn f<T: Eq>(m: Map<T, int>) {}"),
            "1:16: cannot order values of type T"
        );
        assert_eq!(
            error("let c = |m: Map<(int, fn()), int>| 1;"),
            "1:13: cannot order values of type (int, fn())"
        );
        let ordered = "fn f<T: Ord>(m: Map<T, int>) -> int { m.len() } \
            struct P { x: int } let m: Map<P, Map<[P], int>> = [:]; m.len() + f([\"a\": 1])";
        assert_eq!(errors(ordered), Vec::<String>::new());
    }

    #[test]
    fn change_by_key_errors() {
        assert_eq!(
            error("let m = [1: 2]; m[1] = 3;"),
            "1:17: cannot assign to immutable variable: m"
        );
        assert_eq!(
            error("let m = [1: [2]]; m[1].push(3);"),
            "1:19: cannot borrow immutable variable as mutable: m"
        );
        assert_eq!(
            error("let mut m = [1: 2]; m[1] = true;"),
            "1:28: expected int, found bool"
        );
        assert_eq!(
            error("let mut m = [1: 2]; let r = &m[1]; m.insert(1, 5); *r"),
            "1:36: cannot borrow m as mutable because it is also borrowed as immutable"
        );
        assert_eq!(
            error("let mut m = [1: 2]; let r = &mut m[1]; m[2] = 5; *r = 1;"),
            "1:40: cannot assign to m because it is borrowed"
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
    fn types_from_later_code() {
        let stack = "struct Stack<T> { items: [T] } impl<T> Stack<T> {
fn new() -> Stack<T> { Stack { items: [] } } fn len(&self) -> int { self.items.len() }
fn push(&mut self, x: T) { self.items.push(x); } }";
        // The type is known when an error names it.
        for (code, ty) in [
            ("let mut a = []; a.push(1);", "[int]"),
            ("let mut a = []; a[0] = 1;", "[int]"),
            ("let mut a = []; a = [1];", "[int]"),
            ("let mut a = []; a = []; a.push(1);", "[int]"),
            ("let a = []; a.contains(1);", "[int]"),
            ("let mut a = []; a.push(a.len());", "[int]"),
            ("let mut a = []; (a, _) = ([1], 2);", "[int]"),
            ("let mut a = [[]]; a[0].push(1);", "[[int]]"),
            ("let mut a = []; a.push([]); a[0].push(1);", "[[int]]"),
            ("let mut a = [None]; a[0] = Some(1);", "[Option<int>]"),
            ("let mut a = None; a = Some(1);", "Option<int>"),
            ("let mut a = Err(1); a = Ok(true);", "Result<bool, int>"),
            ("let mut a = (1, []); a.0 = 2; a.1.push(1);", "(int, [int])"),
            ("let mut a = [:]; a[1] = true;", "Map<int, bool>"),
            ("let mut a = [:]; a.insert(1, true);", "Map<int, bool>"),
            (
                "let mut a = [:]; if !a.contains(1) { a[1] = []; } a[1].push(1);",
                "Map<int, [int]>",
            ),
            (
                "let mut a = []; if true { a.push(1); } else { a.push(2); }",
                "[int]",
            ),
            ("let mut a = []; while a.len() < 3 { a.push(1); }", "[int]"),
            ("let mut a = []; let mut f = || a.push(1); f();", "[int]"),
            ("fn f(xs: [int]) {} let a = []; f(a);", "[int]"),
            ("fn f(xs: &[int]) {} let a = []; f(&a);", "[int]"),
            (
                "fn f(xs: &mut [int]) {} let mut a = []; f(&mut a);",
                "[int]",
            ),
            ("fn f<T>(x: T, xs: [T]) {} let a = []; f(1, a);", "[int]"),
            ("let a = []; let b: [int] = a;", "[int]"),
            ("let mut b = [1]; let a = []; b = a;", "[int]"),
            ("struct P { xs: [int] } let a = []; P { xs: a };", "[int]"),
            (
                "STACK let mut a = Stack::new(); a.len(); a.push(1);",
                "Stack<int>",
            ),
            (
                "STACK let mut a = Stack::new(); a.items.push(1);",
                "Stack<int>",
            ),
            (
                "STACK let mut a = Stack { items: [] }; a.items = [1];",
                "Stack<int>",
            ),
        ] {
            let code = code.replace("STACK", stack) + " a + 1;";
            let found = errors(&code);
            let expected = format!(": expected int, found {ty}");
            assert!(
                found.len() == 1 && found[0].ends_with(&expected),
                "{code} {found:?}"
            );
        }
        for body in ["let a = []; a", "let a = []; if true { return a; } [1]"] {
            assert_eq!(
                errors(&format!("fn f() -> [int] {{ {body} }}")),
                [""; 0],
                "{body}"
            );
        }
        let code = "fn f<T>(x: T) -> [T] { let mut a = []; a.push(x); a } f(1);";
        assert_eq!(errors(code), [""; 0]);
    }

    #[test]
    fn values_of_unknown_types() {
        for code in [
            "for x in a {}",
            "a[0];",
            "a[0..1];",
            "a.pop();",
            "a.sort();",
            "print(a);",
            "\"{a}\";",
            "a == [1];",
            "let b = a;",
            "let r = &a;",
            "let r = &mut a;",
            "let f = || a[0];",
            "[a];",
            "a[0] += 1;",
            // The function takes an array of any type.
            "f(a);",
        ] {
            let code = format!("fn f<T>(xs: [T]) {{}} let mut a = []; {code} a.push(1);");
            let at = code.rfind(" a.push").unwrap();
            let used = code[..at].rfind('a').unwrap() + 1;
            let error = error(&code);
            let start = "1:33: type annotations needed for [_]: a is used at 1:";
            let end = " before its type is known";
            assert!(error.starts_with(start) && error.ends_with(end), "{error}");
            if !code.contains("{a}") {
                assert_eq!(error, format!("{start}{used}{end}"), "{code}");
            }
        }
        assert_eq!(
            error("let mut m = [:]; m[1] += 1;"),
            "1:13: type annotations needed for Map<int, _>: m is used at 1:18 before its type is known"
        );
        // `low` needs an order, which a type from later code may not have.
        assert_eq!(
            error(
                "struct S<T> { xs: [T] } impl<T: Ord> S<T> { fn low(&mut self) { self.xs.sort(); } }
let mut s = S { xs: [] }; s.low(); s.xs.push(|| 1);"
            ),
            "2:13: type annotations needed for S<_>: s is used at 2:27 before its type is known"
        );
    }

    #[test]
    fn errors_of_types_from_later_code() {
        for (code, message) in [
            ("a.push(1); a.push(true);", "1:35: expected int, found bool"),
            (
                "if true { a.push(1); } else { a.push(true); }",
                "1:54: expected int, found bool",
            ),
            ("a = 1;", "1:21: expected [_], found int"),
            ("a.f(1); a.push(1);", "1:19: no method f on [_]"),
            ("a.push(x); a.push(1);", "1:24: undefined variable: x"),
            (
                "a.push(); a.push(1);",
                "1:19: push expects 1 argument, got 0",
            ),
            (
                "a.contains(|| 1);",
                "1:19: cannot compare values of type fn() -> int",
            ),
            (
                "a.push(&1);",
                "1:24: a reference can only be passed as an argument, taken with & in a let or returned",
            ),
        ] {
            assert_eq!(error(&format!("let mut a = []; {code}")), message, "{code}");
        }
        assert_eq!(
            error("let mut m = [:]; m[|| 1] = 1;"),
            "1:20: cannot order values of type fn() -> int"
        );
        let set = "struct S<T: Ord> { xs: [T] } impl<T: Ord> S<T> { fn add(&mut self, x: T) {} }";
        for code in ["s.xs.push(|| 1);", "s.add(|| 1);"] {
            let error = error(&format!("{set} let mut s = S {{ xs: [] }}; {code}"));
            assert!(error.contains("T: Ord is not satisfied"), "{error}");
        }
        assert_eq!(
            error("fn f(n: int) {} let a = None; f(a);"),
            "1:33: expected int, found Option<_>"
        );
    }

    #[test]
    fn index_of_an_error() {
        for (code, message) in [
            (r#"m["a"];"#, "1:1: undefined variable: m"),
            (r#"m["a"] = 1;"#, "1:1: undefined variable: m"),
            (r#"let m = x; m["a"];"#, "1:9: undefined variable: x"),
        ] {
            assert_eq!(error(code), message, "{code}");
        }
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
        assert_eq!(error(r#""a".pop();"#), "1:5: no method pop on str");
        assert_eq!(
            error(r#"let mut s = "a"; s.push("b");"#),
            "1:25: expected char, found str"
        );
        assert_eq!(
            error(r#"let s = "a"; s.push('b');"#),
            "1:14: cannot borrow immutable variable as mutable: s"
        );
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
        assert_eq!(error("1.bytes();"), "1:3: no method bytes on int");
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
            error("for x in [] {}"),
            "1:10: type annotations needed for [_]"
        );
        assert_eq!(
            error("for x in [[]] {}"),
            "1:10: type annotations needed for [[_]]"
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
    fn floats() {
        let ok = "fn half(x: float) -> float { let mut y = -x; y /= 2.0; y % 1.0 }
            fn max<T: Ord>(a: T, b: T) -> T { if a < b { b } else { a } }
            let m: Map<float, int> = [0.5: 1];
            half(max(1.5, 2.0)) == 1.0 && m.contains(0.5)";
        assert_eq!(warnings(ok), Vec::<String>::new());
        for (input, message) in [
            ("1 + 2.5", "1:1: expected float, found int"),
            ("2.5 * 1", "1:7: expected float, found int"),
            ("1 + 2 - 2.5", "1:3: expected float, found int"),
            ("\"a\" + 1.5", "1:7: expected str, found float"),
            ("1 < 2.5", "1:5: expected int, found float"),
            ("[1][1.0]", "1:5: expected int, found float"),
            ("0..2.5", "1:4: expected int, found float"),
            (
                "let mut x = 1; x += 1.5; x",
                "1:21: expected int, found float",
            ),
            (
                "let mut x = 1.5; x -= 1; x",
                "1:23: expected float, found int",
            ),
            ("struct float {}", "1:8: float is a built-in type"),
        ] {
            assert_eq!(error(input), message, "{input}");
        }
    }

    #[test]
    fn float_conversions() {
        let ok = "let x: float = 1.to_float(); let n: int = x.to_int();
            let s: str = x.to_str(); let o: Option<float> = s.to_float(); (n, o)";
        assert_eq!(warnings(ok), Vec::<String>::new());
        for (input, message) in [
            ("1.5.to_float();", "1:5: no method to_float on float"),
            ("1.to_int();", "1:3: no method to_int on int"),
            ("1.5.len();", "1:5: no method len on float"),
            ("1.to_float(2);", "1:3: to_float expects 0 arguments, got 1"),
            (
                "let x: float = \"1\".to_float();",
                "1:20: expected float, found Option<float>",
            ),
        ] {
            assert_eq!(error(input), message, "{input}");
        }
    }

    #[test]
    fn float_math() {
        let ok = "let x = 2.5; let y: float = x.floor() + x.ceil() + x.round();
            let z: float = x.sqrt() + x.abs(); let n: int = 1.abs(); (y, z, n)";
        assert_eq!(warnings(ok), Vec::<String>::new());
        for (input, message) in [
            ("1.floor();", "1:3: no method floor on int"),
            ("4.sqrt();", "1:3: no method sqrt on int"),
            ("4.sin();", "1:3: no method sin on int"),
            ("1.5.ln(2.0);", "1:5: ln expects 0 arguments, got 1"),
            ("1.5.pow();", "1:5: pow expects 1 argument, got 0"),
            ("1.5.pow(2);", "1:9: expected float, found int"),
            ("1.5.atan2(2);", "1:11: expected float, found int"),
            ("\"a\".abs();", "1:5: no method abs on str"),
            ("1.5.round(1);", "1:5: round expects 0 arguments, got 1"),
            (
                "let n: int = 1.5.floor();",
                "1:18: expected int, found float",
            ),
        ] {
            assert_eq!(error(input), message, "{input}");
        }
    }

    #[test]
    fn compound_assignment_to_an_error() {
        assert_eq!(error("y += \"a\";"), "1:1: undefined variable: y");
        assert_eq!(error("y -= 1.5;"), "1:1: undefined variable: y");
    }

    #[test]
    fn bitwise_errors() {
        for (code, error) in [
            ("1.5 & 2;", "1:1: expected int, found float"),
            ("1 << 2.0;", "1:6: expected int, found float"),
            ("true ^ 1;", "1:1: expected int, found bool"),
            ("1 | \"a\";", "1:5: expected int, found str"),
            ("~true;", "1:2: expected int, found bool"),
            ("!1;", "1:2: expected bool, found int"),
            (
                "let mut x = 1.5; x &= 1;",
                "1:18: expected int, found float",
            ),
            (
                "let mut x = 1; x >>= true;",
                "1:22: expected int, found bool",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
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
        assert_eq!(
            error("struct P { x: int } let x = \"s\"; P { x }"),
            "1:38: expected int, found str"
        );
        assert_eq!(
            error("struct P { x: int } struct Q { x: int } let q = Q { x: 1 }; P { ..q }"),
            "1:67: expected P, found Q"
        );
        // The value after `..` has the type of the whole literal.
        assert_eq!(
            error(
                "struct Pair<A, B> { a: A, b: B }
                 let s = Pair { a: 1, b: \"s\" };
                 Pair { a: \"x\", ..s }"
            ),
            "3:35: expected Pair<str, str>, found Pair<int, str>"
        );
    }

    #[test]
    fn struct_comparison_errors() {
        assert_eq!(
            error("struct P { f: fn() } fn g() {} P { f: g } == P { f: g }"),
            "1:43: cannot compare values of type P"
        );
        assert_eq!(
            error("struct P { f: fn() } fn g() {} P { f: g } < P { f: g }"),
            "1:43: cannot order values of type P"
        );
        assert_eq!(
            error("fn f() {} (1, [f]) < (1, [f])"),
            "1:20: cannot order values of type (int, [fn()])"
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
            "1:49: no method push on int"
        );
    }

    #[test]
    fn method_errors() {
        assert_eq!(
            error("struct P { f: fn(), x: int } fn g() {} P { f: g, x: 1 }.f()"),
            "1:57: no method f on P, but a field: call it as (value.f)(...)"
        );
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
                "1:14: no method f on int",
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
        assert_eq!(error("Q::new();"), "1:1: unknown type or module: Q");
        assert_eq!(error("let f = Q::new;"), "1:9: unknown type or module: Q");
        assert_eq!(error("str::len();"), "1:1: no function len on str");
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
    fn written_references() {
        assert_eq!(
            warnings(
                "fn f(a: &[int], x: &float) { print(a); print(\"{a}{a:9}{x:.1}{x:05}\"); }
                 f(&[1], &2.0); let mut n = 1; let r = &mut n; print(\"{r}\"); *r = 2; print(r);"
            ),
            [""; 0]
        );
        for (code, error) in [
            (
                "let n = 1; let r = &n; \"{r:.1}\"",
                "1:27: '.1' needs a float, found int",
            ),
            (
                "let mut n = 1; let r = &mut n; print(\"{r}{n}\"); *r = 2;",
                "1:43: cannot use n because it is borrowed as mutable",
            ),
            (
                "struct W { r: &int } let n = 1; let w = W { r: &n }; print(w);",
                "1:60: W holds references, so it can only be passed as an argument, taken by a let or returned",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
    }

    #[test]
    fn loops_over_references() {
        assert_eq!(
            warnings(
                "fn f(a: &mut [int]) { for x in a { a.push(x); } }
                 let mut a = [1]; f(&mut a); for x in &a { a.push(x); }
                 let r = &mut a; for x in r { r[0] = x; }"
            ),
            [""; 0]
        );
        for (code, error) in [
            (
                "let n = 1; let r = &n; for x in r { x; }",
                "1:33: cannot iterate over a value of type int",
            ),
            (
                "let mut a = [1]; for x in &mut a { *x += 1; }",
                "1:37: int cannot be dereferenced",
            ),
            (
                "struct W { r: &int } let n = 1; let w = W { r: &n }; for x in w { x; }",
                "1:63: W holds references, so it can only be passed as an argument, taken by a let or returned",
            ),
            (
                "let mut a = [1]; let r = &mut a; for x in r { a.push(x); r.push(x); }",
                "1:47: cannot borrow a as mutable more than once at a time",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
    }

    #[test]
    fn reference_errors() {
        assert_eq!(
            error("let mut a = 1; let r = &mut a; let s = (r, 1);"),
            "1:41: a reference can only be passed as an argument, taken with & in a let or returned"
        );
        assert_eq!(
            errors("fn f(x: &mut int) -> bool { [x]; x == x }"),
            [
                "1:30: a reference can only be passed as an argument, taken with & in a let or returned",
                "1:34: a reference can only be passed as an argument, taken with & in a let or returned",
                "1:39: a reference can only be passed as an argument, taken with & in a let or returned"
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
            "1:25: expected &mut int, found int"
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
            "1:45: a reference can only be passed as an argument, taken with & in a let or returned"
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
            error("fn f(x: &int) {} fn g() {} f(&g);"),
            "1:30: expected &int, found &fn()"
        );
        assert_eq!(
            error("let a = 1; let b = [&a];"),
            "1:21: a reference can only be passed as an argument, taken with & in a let or returned"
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
            error("let a = 1; let r = &a; let b = 2; r = &b;"),
            "1:35: cannot assign to immutable variable: r"
        );
        // A reference copied into another variable is borrowed by it, as
        // `&mut *r` would be.
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; let s = r; r.push(1); s.push(2);"),
            "1:45: cannot borrow r as mutable more than once at a time"
        );
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; let s = &mut *r; print(r.len()); s.push(2);"),
            "1:57: cannot use r because it is borrowed as mutable"
        );
        assert_eq!(
            error("let mut a = 1; let mut r = &mut a; { let mut b = 2; r = &mut b; } print(*r);"),
            "1:57: b does not live as long as r"
        );
        assert_eq!(
            error("fn f() -> int { 1 } let a = 1; let mut r = &a; r = &f(); print(*r);"),
            "1:52: a value that is in no variable does not live as long as r"
        );
        assert_eq!(
            error("fn f(mut r: &mut int) { let mut a = 1; r = &mut a; *r = 2; }"),
            "1:44: a does not live as long as r"
        );
        // After `if`, `r` may lead to either place.
        assert_eq!(
            error(
                "let mut a = 1; let mut b = 2; let mut r = &mut a;
                 if true { r = &mut b; } print(a); *r = 3;"
            ),
            "2:48: cannot use a because it is borrowed as mutable"
        );
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; if true { a.push(2); } r.push(1);"),
            "1:44: cannot borrow a as mutable more than once at a time"
        );
        // The next round of the loop mentions `r` again.
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; for x in 0..2 { a.push(x); r.push(1); }"),
            "1:50: cannot borrow a as mutable more than once at a time"
        );
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; while r.len() < 3 { a.push(1); }"),
            "1:54: cannot borrow a as mutable more than once at a time"
        );
        assert_eq!(
            error(
                "let mut a = [1]; let r = &mut a; match 1 { 0 => a.push(1), _ => {} } r.push(3);"
            ),
            "1:49: cannot borrow a as mutable more than once at a time"
        );
        assert_eq!(
            error("let mut a = [1]; let r = &mut a; { let r = 1; a.push(r); } r.push(2);"),
            "1:47: cannot borrow a as mutable more than once at a time"
        );
        assert_eq!(
            error("let x = 1; let r = &*x;"),
            "1:21: int cannot be dereferenced"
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
            error("match true { b @ true => b }"),
            "1:1: match is not exhaustive: false is not covered"
        );
        assert_eq!(
            error("match 1 { n @ 1 | 2 => n, _ => 0 }"),
            "1:19: n is not bound in every alternative"
        );
        assert_eq!(
            error("match 1 { n @ true => 1, _ => 0 }"),
            "1:15: expected int, found bool"
        );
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
            error("match 'a' { 'a' => 1 }"),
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
            "1:11: unknown type or module: Q"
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
            error("enum E { A(int), B } fn f(e: &E) -> int { match e { E::A(n) => n } }"),
            "1:43: match is not exhaustive: E::B is not covered"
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
            errors("match (1, 2) { (mut a, 1) | (a, 2) => a, _ => 0 }")[0],
            "1:30: a is mut in only some alternatives"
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
    fn refutable_pattern_errors() {
        let e = "enum E { A(int), B } ";
        assert_eq!(
            error(&format!("{e}let E::A(x) = E::B;")),
            "1:26: pattern does not match every value: E::B is not covered"
        );
        assert_eq!(
            error("let (a, 1) = (1, 2);"),
            "1:5: pattern does not match every value: (_, ..=0), (_, 2..) are not covered"
        );
        assert_eq!(
            error(r#"let "a" = "b";"#),
            "1:5: pattern does not match every value"
        );
        assert_eq!(
            error(&format!("{e}for E::A(x) in [E::B] {{ x; }}")),
            "1:26: pattern does not match every value: E::B is not covered"
        );
        // A pattern that does not fit the type gives only that error.
        assert_eq!(
            error("let (a, true) = (1, 2);"),
            "1:9: expected int, found bool"
        );
    }

    #[test]
    fn char_method_errors() {
        assert_eq!(error("'a'.len();"), "1:5: no method len on char");
        assert_eq!(error("'a'.to_char();"), "1:5: no method to_char on char");
        assert_eq!(error("1.is_digit();"), "1:3: no method is_digit on int");
        assert_eq!(
            error("'a'.is_alpha(1);"),
            "1:5: is_alpha expects 0 arguments, got 1"
        );
        assert_eq!(
            error("let c: char = 65.to_char();"),
            "1:18: expected char, found Option<char>"
        );
        assert_eq!(
            error("let n: bool = 'a'.to_int();"),
            "1:19: expected bool, found int"
        );
        assert_eq!(
            error("let s: int = 1.to_str();"),
            "1:16: expected int, found str"
        );
        assert_eq!(
            error("let s: int = true.to_str();"),
            "1:19: expected int, found str"
        );
        assert_eq!(error("\"a\".to_str();"), "1:5: no method to_str on str");
        assert_eq!(
            error("'a'.to_str(1);"),
            "1:5: to_str expects 0 arguments, got 1"
        );
    }

    #[test]
    fn string_method_errors() {
        assert_eq!(error("\"a\".split(1);"), "1:11: expected str, found int");
        assert_eq!(
            error("\"a\".trim(1);"),
            "1:5: trim expects 0 arguments, got 1"
        );
        assert_eq!(
            error("\"a\".to_upper(1);"),
            "1:5: to_upper expects 0 arguments, got 1"
        );
        assert_eq!(error("5.to_lower();"), "1:3: no method to_lower on int");
        assert_eq!(
            error("let s: str = 'a'.to_upper();"),
            "1:18: expected str, found char"
        );
        assert_eq!(
            error("let n: int = \"1\".to_int();"),
            "1:18: expected int, found Option<int>"
        );
        assert_eq!(
            error("\"1\".to_int(\"a\");"),
            "1:12: expected int, found str"
        );
        assert_eq!(
            error("\"1\".to_int(1, 2);"),
            "1:5: to_int expects at most 1 argument, got 2"
        );
        assert_eq!(
            error("'1'.to_int(2);"),
            "1:5: to_int expects 0 arguments, got 1"
        );
        assert_eq!(
            error("\"a\".contains('a');"),
            "1:14: expected str, found char"
        );
    }

    #[test]
    fn array_method_errors() {
        assert_eq!(
            error("let a = [1]; a.sort();"),
            "1:14: cannot borrow immutable variable as mutable: a"
        );
        assert_eq!(
            error("[1].reverse();"),
            "1:5: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("let mut f = [|x: int| x]; f.sort();"),
            "1:29: cannot order values of type fn(int) -> int"
        );
        assert_eq!(
            error("let f = [|x: int| x]; f.contains(f[0]);"),
            "1:25: cannot compare values of type fn(int) -> int"
        );
        assert_eq!(
            error("[1].contains(\"a\");"),
            "1:14: expected int, found str"
        );
        assert_eq!(error("[1].join(\",\");"), "1:5: no method join on [int]");
        assert_eq!(error("[\"a\"].join(1);"), "1:12: expected str, found int");
    }

    #[test]
    fn range_errors() {
        assert_eq!(error("let r = 0..true;"), "1:12: expected int, found bool");
        assert_eq!(
            error("let x: int = 0..1;"),
            "1:14: expected int, found Range"
        );
        assert_eq!(
            error("(0..1) < (1..2);"),
            "1:8: cannot order values of type Range"
        );
        assert_eq!(
            error("let r = 0..1; r.contains(true);"),
            "1:26: expected int, found bool"
        );
        assert_eq!(error("1[0..1];"), "1:1: cannot slice a value of type int");
        assert_eq!(error("struct Range {}"), "1:8: Range is a built-in type");
        // `a[r]` with a range `r` is a new value, as `a[0..1]` is.
        let a = "let mut a = [1, 2]; let r = 0..1; ";
        assert_eq!(
            error(&format!("{a}a[r] = [5];")),
            "1:36: cannot assign to a slice"
        );
        assert_eq!(
            error(&format!("{a}let mut b = &mut a[r];")),
            "1:53: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error(&format!("{a}a[r].push(3);")),
            "1:40: can only borrow a variable or an element of one"
        );
    }

    #[test]
    fn named_variant_errors() {
        let s = "enum S { C(int), R { w: int, h: int }, E } ";
        assert_eq!(
            error(&format!("{s}S::R(1, 2);")),
            "1:44: S::R has named fields: write S::R { ... }"
        );
        assert_eq!(
            error(&format!("{s}let f = S::R;")),
            "1:52: S::R has named fields: write S::R { ... }"
        );
        assert_eq!(
            error(&format!("{s}S::R {{ w: 1 }};")),
            "1:44: missing field h in S::R"
        );
        assert_eq!(
            error(&format!("{s}S::R {{ w: 1, h: true }};")),
            "1:60: expected int, found bool"
        );
        assert_eq!(
            error(&format!("{s}S::C {{ w: 1 }};")),
            "1:44: S::C has no named fields"
        );
        assert_eq!(
            error(&format!("{s}S::X {{ w: 1 }};")),
            "1:44: no variant or function X on S"
        );
        assert_eq!(
            error(&format!("{s}let r = S::E; S::R {{ w: 2, ..r }};")),
            "1:73: only a struct takes fields with .., not S::R"
        );
        assert_eq!(
            error(&format!("{s}match S::E {{ S::R(a, b) => 1, _ => 2 }};")),
            "1:57: S::R has named fields: write S::R { ... }"
        );
        assert_eq!(
            error(&format!("{s}match S::E {{ S::C {{ w }} => 1, _ => 2 }};")),
            "1:57: S::C has no named fields"
        );
        assert_eq!(
            error(&format!(
                "{s}match S::E {{ S::R {{ w: 0, .. }} => 1, S::C(_) | S::E => 2 }};"
            )),
            "1:44: match is not exhaustive: S::R { w: ..=-1, h: _ }, S::R { w: 1.., h: _ } are not covered"
        );
        assert_eq!(
            error("enum T { A { x: int, x: int } }"),
            "1:22: duplicate field: x"
        );
        assert_eq!(error("enum T { A { x: T } }"), "1:6: recursive type: T");
        assert_eq!(
            error("struct P { x: int } P::x { x: 1 };"),
            "1:21: P::x is not a variant"
        );
    }

    #[test]
    fn struct_pattern_errors() {
        let p = "struct P { x: int, y: bool } let p = P { x: 1, y: true }; ";
        assert_eq!(
            error(&format!("{p}let P {{ x: _ }} = p;")),
            "1:63: missing field y in P"
        );
        assert_eq!(
            error(&format!("{p}let P {{ z, .. }} = p;")),
            "1:67: unknown field z in P"
        );
        assert_eq!(
            error(&format!("{p}let P {{ x: _, x: _, .. }} = p;")),
            "1:73: duplicate field: x"
        );
        assert_eq!(
            error(&format!("{p}if let P {{ x: true, .. }} = p {{}}")),
            "1:73: expected int, found bool"
        );
        assert_eq!(
            error(&format!("{p}let Q {{ .. }} = p;")),
            "1:63: unknown type: Q"
        );
        assert_eq!(
            error("enum E { A } let E { .. } = E::A;"),
            "1:18: E is not a struct"
        );
        assert_eq!(
            error(&format!("{p}struct Q {{ x: int }} let Q {{ .. }} = p;")),
            "1:83: expected P, found Q"
        );
        assert_eq!(
            error(&format!("{p}match p {{ P {{ x: 0, .. }} => 1 }}")),
            "1:59: match is not exhaustive: P { x: ..=-1, y: _ }, P { x: 1.., y: _ } are not covered"
        );
        assert_eq!(
            error(&format!("{p}match p {{ P {{ y: true, .. }} => 1 }}")),
            "1:59: match is not exhaustive: P { x: _, y: false } is not covered"
        );
    }

    #[test]
    fn generic_errors() {
        let o = "enum O<T> { S(T), N } ";
        assert_eq!(
            error(&format!("{o}let x = O::N;")),
            "1:31: type annotations needed for O<_>"
        );
        assert_eq!(
            error(&format!("{o}let f = O::S;")),
            "1:31: type annotations needed for fn(_) -> O<_>"
        );
        assert_eq!(
            error(&format!("{o}let x: O = O::N;")),
            "1:30: O expects 1 type argument, got 0"
        );
        assert_eq!(
            error(&format!("{o}fn f(x: O<int, int>) {{}}")),
            "1:31: O expects 1 type argument, got 2"
        );
        assert_eq!(
            error(&format!("{o}let x: O<int> = O::S(\"a\");")),
            "1:39: expected O<int>, found O<str>"
        );
        assert_eq!(
            error(&format!("{o}match 1 {{ O::S(_) => 1, _ => 2 }}")),
            "1:33: expected int, found O<_>"
        );
        assert_eq!(
            error(&format!("{o}let a: [O<fn()>] = []; a == a;")),
            "1:48: cannot compare values of type [O<fn()>]"
        );
        assert_eq!(
            error(&format!("{o}struct S {{ o: O<S> }}")),
            "1:30: recursive type: S"
        );
    }

    #[test]
    fn generic_function_errors() {
        assert_eq!(
            error("fn f<T>(a: T, b: T) -> T { a } f(1, \"a\");"),
            "1:37: expected int, found str"
        );
        assert_eq!(
            error("fn f<T>(a: T, b: T) -> bool { a == b }"),
            "1:33: cannot compare values of type T"
        );
        assert_eq!(
            error("fn f<T>(a: T) -> int { a + 1 }"),
            "1:24: expected int, found T"
        );
        assert_eq!(
            error("fn f<T>(_a: T) -> T { 1 }"),
            "1:23: expected T, found int"
        );
        // A generic function as a value takes its type arguments from
        // where it goes, starting with its parameters.
        assert_eq!(
            error("fn id<T>(x: T) -> T { x } let g: fn(str) -> int = id;"),
            "1:51: expected fn(str) -> int, found fn(str) -> str"
        );
        assert_eq!(
            error("let a = [Option::Some];"),
            "1:9: type annotations needed for [fn(_) -> Option<_>]"
        );
        assert_eq!(
            error(
                "fn same<T: Eq>(a: T, b: T) -> bool { a == b }
                 let f: fn(fn(), fn()) -> bool = same;"
            ),
            "2:50: T: Eq is not satisfied, cannot compare values of type fn()"
        );
        assert_eq!(
            error("fn n<T>() -> [T] { [] } let a: [int] = n(); let b = n();"),
            "1:53: type annotations needed for [_]"
        );
        assert_eq!(
            error("fn id<T>(x: T) -> T { x } fn g(_r: &int) {} let a = 1; g(id(&a));"),
            "1:61: a type parameter cannot stand for a reference or a struct that holds one"
        );
        assert_eq!(
            error("struct P<T> { x: T } impl P {}"),
            "1:27: P expects 1 type argument, got 0"
        );
        assert_eq!(
            error("struct P<T> { x: T } impl P<int> { fn f(self) {} } P { x: \"a\" }.f();"),
            "1:65: expected P<int>, found P<str>"
        );
        assert_eq!(
            error("fn e<T: Eq>(a: T, b: T) -> bool { a == b } fn f() {} e(f, f);"),
            "1:54: T: Eq is not satisfied, cannot compare values of type fn()"
        );
        assert_eq!(
            error("fn e<T: Eq>(a: T, b: T) -> bool { a == b } fn g<U>(x: U) -> bool { e(x, x) }"),
            "1:68: T: Eq is not satisfied, cannot compare values of type U"
        );
        assert_eq!(
            error(
                "struct P<T> { a: T } impl<T: Eq> P<T> { fn f(&self) -> bool { self.a == self.a } }
                 fn g() {} let p = P { a: g }; p.f();"
            ),
            "2:50: T: Eq is not satisfied, cannot compare values of type fn()"
        );
        assert_eq!(
            error("fn lt<T: Ord>(a: T, b: T) -> bool { a < b } fn f() {} lt([f], []);"),
            "1:55: T: Ord is not satisfied, cannot order values of type [fn()]"
        );
        assert_eq!(
            error(
                "fn lt<T: Ord>(a: T, b: T) -> bool { a < b } fn g<U: Eq>(x: U) -> bool { lt(x, x) }"
            ),
            "1:73: T: Ord is not satisfied, cannot order values of type U"
        );
        assert_eq!(
            error("fn lt<T: Eq>(a: T, b: T) -> bool { a < b }"),
            "1:38: cannot order values of type T"
        );
        assert_eq!(
            error("fn lt<T: Ord>(a: T) -> bool { a < 1 }"),
            "1:35: expected T, found int"
        );
    }

    #[test]
    fn type_bounds() {
        let ordered = "struct Index<K: Ord, V> { m: Map<K, V> } \
            impl<K: Ord, V> Index<K, V> { fn has(self, k: K) -> bool { self.m.contains(k) } } \
            enum Tree<T: Ord> { Leaf, Node(T) } \
            struct W<U: Ord> { s: Index<U, int>, t: Tree<U> } \
            fn smaller<T: Ord>(t: Tree<T>, x: T) -> bool { match t { Tree::Node(y) => y < x, _ => false } } \
            let i = Index { m: [\"a\": 1] }; let t: Tree<str> = Tree::Leaf; \
            i.has(\"a\") && smaller(Tree::Node(1), 2)";
        assert_eq!(errors(ordered), Vec::<String>::new());
    }

    #[test]
    fn type_bound_errors() {
        let index = "struct Index<K: Ord, V> { m: Map<K, V> } fn f() {}";
        assert_eq!(
            error(&format!(
                "{index} let i: Index<fn(), int> = Index {{ m: [:] }};"
            )),
            "1:59: K: Ord is not satisfied, cannot order values of type fn()"
        );
        assert_eq!(
            error(&format!("{index} let i = Index {{ m: [f: 1] }};")),
            "1:72: cannot order values of type fn()"
        );
        assert_eq!(
            error(&format!(
                "{index} impl<K, V> Index<K, V> {{ fn n(self) -> int {{ 0 }} }}"
            )),
            "1:63: K: Ord is not satisfied, cannot order values of type K"
        );
        assert_eq!(
            error(&format!("{index} struct W<U> {{ i: Index<U, int> }}")),
            "1:69: K: Ord is not satisfied, cannot order values of type U"
        );
        assert_eq!(
            error("struct S<T: Ord> { x: T } fn f() {} let s = S { x: f };"),
            "1:45: T: Ord is not satisfied, cannot order values of type fn()"
        );
        assert_eq!(
            error("enum E<T: Eq> { A(T), B } fn f() {} let e = E::A(f);"),
            "1:45: T: Eq is not satisfied, cannot compare values of type fn()"
        );
        assert_eq!(
            error("enum E<T: Eq> { A(T), B } fn f() {} let e: E<fn()> = E::B;"),
            "1:44: T: Eq is not satisfied, cannot compare values of type fn()"
        );
        assert_eq!(
            error("struct S<T> { m: Map<T, int> }"),
            "1:18: cannot order values of type T"
        );
    }

    #[test]
    fn error_arguments_leave_no_unknown_types() {
        assert_eq!(
            error("struct S<T> { x: [T] } let s = S { x: y };"),
            "1:39: undefined variable: y"
        );
        assert_eq!(
            error("enum E<T> { A([T]) } let e = E::A(y);"),
            "1:35: undefined variable: y"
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

    #[test]
    fn pop_errors() {
        assert_eq!(
            error("let a = [1]; a.pop(); a"),
            "1:14: cannot borrow immutable variable as mutable: a"
        );
        assert_eq!(
            error("let mut a = [1]; let x: int = a.pop(); x"),
            "1:33: expected int, found Option<int>"
        );
        assert_eq!(
            error("[1].pop();"),
            "1:5: can only borrow a variable or an element of one"
        );
        assert_eq!(
            error("fn f(a: &[int]) { a.pop(); }"),
            "1:19: cannot change a value behind a & reference: a"
        );
        assert_eq!(
            error("let mut a = [1]; a.pop(1); a"),
            "1:20: pop expects 0 arguments, got 1"
        );
        assert_eq!(
            error("enum Option<T> { Some(T) }"),
            "1:6: duplicate type: Option"
        );
    }

    #[test]
    fn assignment_expression_errors() {
        assert_eq!(
            errors("let mut a = 0; let mut b = 0; a = b = 1; a + b"),
            ["1:35: expected int, found ()"]
        );
        assert_eq!(
            error("let mut x = 1; if x = 2 { } x"),
            "1:19: expected bool, found ()"
        );
        assert_eq!(
            error("let mut x = 1; let y: int = x += 1; x + y"),
            "1:29: expected int, found ()"
        );
    }

    #[test]
    fn tuple_errors() {
        assert_eq!(
            error("let t = (1, 2); t.2"),
            "1:19: unknown field 2 in (int, int)"
        );
        assert_eq!(error("let t = (1, 2); t.0.0"), "1:21: int has no fields");
        assert_eq!(
            error("let x: (int, str) = (1, 2); x"),
            "1:21: expected (int, str), found (int, int)"
        );
        assert_eq!(
            error("let x = (1, []); x"),
            "1:9: type annotations needed for (int, [_]): x is used at 1:18 before its type is known"
        );
        assert_eq!(
            errors("let (a, b, c) = (1, 2);")[0],
            "1:5: expected (int, int), found (_, _, _)"
        );
        assert_eq!(
            errors("for (a, b) in [1, 2] {}")[0],
            "1:5: expected int, found (_, _)"
        );
        assert_eq!(
            error("match (true, false) { (true, _) => 1, (false, true) => 2 }"),
            "1:1: match is not exhaustive: (false, false) is not covered"
        );
        assert_eq!(
            error("match (true,) { (true,) => 1 }"),
            "1:1: match is not exhaustive: (false,) is not covered"
        );
        assert_eq!(
            error("let t: (int,) = 1; t"),
            "1:17: expected (int,), found int"
        );
        assert_eq!(
            error("let t = (1, 2); t.0 = 5; t"),
            "1:17: cannot assign to immutable variable: t"
        );
        assert_eq!(
            errors("let (a, mut b) = (1, 2); a = b; b = a;")[0],
            "1:26: cannot assign to immutable variable: a"
        );
        assert_eq!(error("struct S { t: (S, int) }"), "1:8: recursive type: S");
        assert_eq!(
            error("fn f(t: (fn(int) -> int, int)) -> bool { t == t }"),
            "1:44: cannot compare values of type (fn(int) -> int, int)"
        );
    }

    #[test]
    fn closures() {
        // A variable that only a closure uses is used, and a parameter that
        // the body does not use is not.
        assert_eq!(
            warnings("let k = 1; let f = |x: int, y: int| x + k; f(1, 2)"),
            ["1:29: unused variable: y"]
        );
        assert_eq!(
            warnings(
                "fn twice<T>(f: fn(T) -> T) -> fn(T) -> T { |x: T| f(f(x)) }
                 let g: fn(int) -> int = twice(|n: int| n * 3);
                 let sign = |n: int| { if n < 0 { return \"-\"; } \"+\" };
                 let unit = || { return; };
                 unit();
                 g(sign(1).len()) == 3"
            ),
            Vec::<String>::new()
        );
        // A function fits where a `fn mut` goes, and both make a `fn mut`.
        assert_eq!(
            warnings(
                "fn inc(x: int) -> int { x + 1 }
                 let mut n = 0;
                 let mut fs = [inc, |x: int| { n += x; n }];
                 let mut g: fn mut(int) -> int = inc;
                 fn tick(f: &mut fn mut(int) -> int) -> int { f(1) }
                 fs[1](2) + g(1) + tick(&mut g)"
            ),
            Vec::<String>::new()
        );
        // The type that a function returns gives the closure it returns the
        // types of its parameters, through blocks, `if`, `match` and
        // `return`, and so does the type of a closure for the closure that
        // it returns.
        assert_eq!(
            warnings(
                "fn adder(n: int) -> fn(int) -> int { |x| x + n }
                 fn curry() -> fn(int) -> fn(int) -> int { |a| |b| a + b }
                 fn pick(c: str) -> fn(int, int) -> int {
                     if c == \"-\" { return |a, b| a - b; }
                     match c { \"+\" => |a, b| a + b, _ => { |a, b| a * b } }
                 }
                 adder(1)(2) + curry()(3)(4) + pick(\"+\")(5, 6)"
            ),
            Vec::<String>::new()
        );
        // A parameter without its type takes it from where the closure goes,
        // after the arguments before it give the type arguments.
        assert_eq!(
            warnings(
                "fn apply(f: fn(int, str) -> str) -> str { f(2, \"a\") }
                 let f: fn(int) -> bool = |n| n > 0;
                 fn pairs<T, U>(a: [T], f: fn(T) -> U) -> [(T, U)] {
                     let mut out: [(T, U)] = [];
                     for x in a { out.push((x, f(x))); }
                     out
                 }
                 let ps = pairs([1, -2], |n| (f(n), apply(|_k, s| s + s)));
                 ps[0].1.1.len() == 2"
            ),
            Vec::<String>::new()
        );
        // A closure in a variable takes the types of its parameters from
        // where the variable is first used: the arguments of a call, also
        // in another closure, or where its value goes. Its body sees the
        // variables declared before it, not those declared later.
        assert_eq!(
            warnings(
                "let base = 10;
                 let add = |x, y: int| x + y + base;
                 let base = \"s\";
                 let mut n = 0;
                 let mut inc = |by| { n += by; n };
                 let wrap = |v| [v];
                 let call = || wrap(\"a\");
                 fn twice() -> fn(int) -> int { let f = |x| x * 2; f }
                 let len = |s| s.len();
                 inc(add(1, 2)) + call()[0].len() + twice()(len(base))"
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn closure_errors() {
        // A closure can only change its copy of a `mut` variable, and is then
        // a `fn mut`, which only a `mut` variable can call.
        assert_eq!(
            error("let n = 0; let mut f = || { n += 1; }; f()"),
            "1:29: cannot assign to immutable variable: n"
        );
        assert_eq!(
            error("let mut a = [1]; let f = || a.push(2); f()"),
            "1:40: cannot call a fn mut through immutable variable: f"
        );
        assert_eq!(
            error(
                "struct P { f: fn mut() }
                 let mut n = 0;
                 let p = P { f: || { n += 1; } };
                 (p.f)()"
            ),
            "4:23: cannot call a fn mut through immutable variable: p"
        );
        assert_eq!(
            error("fn f(g: &fn mut()) { g() }"),
            "1:22: cannot change a value behind a & reference: g"
        );
        // A `fn mut` cannot go where a function that changes nothing is
        // expected.
        assert_eq!(
            error("fn f(g: fn()) {} let mut n = 0; f(|| { n += 1; })"),
            "1:35: expected fn(), found fn mut()"
        );
        assert_eq!(
            error("fn f(r: &mut int) -> int { let g = || *r; g() }"),
            "1:36: a closure cannot capture r, which holds a reference"
        );
        assert_eq!(
            error("let f = || Option::None; f()"),
            "1:9: type annotations needed for fn() -> Option<_>"
        );
        assert_eq!(
            error("let f = |x: int| -> int { \"s\" }; f(1)"),
            "1:27: expected int, found str"
        );
        assert_eq!(
            error("let f = |b: bool| { if b { return 1; } \"s\" }; f(true)"),
            "1:40: expected int, found str"
        );
        assert_eq!(
            error("let f = |x: int| x; f(\"s\")"),
            "1:23: expected int, found str"
        );
        // The first use of the closure gives the types of its parameters,
        // so a later one has to fit them.
        assert_eq!(
            error("let f = |x| x; f(1); f(\"s\")"),
            "1:24: expected int, found str"
        );
        assert_eq!(
            error("let f = |x| x; f(1, 2)"),
            "1:16: f expects 1 argument, got 2"
        );
        assert_eq!(
            errors("let f = |x| x; let g = |y| y; print(g)"),
            [
                "1:10: type annotations needed for parameter x",
                "1:25: type annotations needed for parameter y"
            ]
        );
        assert_eq!(
            error("let f = |x| x; f(Option::None)"),
            "1:10: type annotations needed for parameter x"
        );
        // `T` is not known before the closure gives it.
        assert_eq!(
            error("fn h<T>(f: fn(T) -> T) {} h(|x| x)"),
            "1:30: type annotations needed for parameter x"
        );
        assert_eq!(
            error("fn h(f: fn(int) -> int) -> int { f(1) } h(|x: str| 1)"),
            "1:43: expected fn(int) -> int, found fn(str) -> int"
        );
    }

    #[test]
    fn nested_declaration_errors() {
        assert_eq!(
            error("{ fn helper() {} } helper()"),
            "1:20: undefined function: helper"
        );
        assert_eq!(
            error("{ struct P {} } let p: P = 1;"),
            "1:24: unknown type: P"
        );
        assert_eq!(
            error("fn f() { fn g() {} fn g() {} }"),
            "1:23: duplicate function: g"
        );
        assert_eq!(
            error("fn f() { let n = 1; fn g() -> int { n } }"),
            "1:37: undefined variable: n"
        );
        assert_eq!(
            error("fn f() { struct P { x: int } let p: P = 1; }"),
            "1:41: expected P, found int"
        );
    }

    #[test]
    fn traits() {
        let shape = "trait Shape { fn area(&self) -> int; } struct P { x: int }
            impl Shape for P { fn area(&self) -> int { self.x } } ";
        for code in [
            "fn f<T: Shape + Ord>(a: T, b: T) -> bool { a.area() > 1 && a < b && a == b }
             f(P { x: 1 }, P { x: 2 })",
            "struct H<T: Shape> { v: T } impl<T: Shape> Shape for H<T> {
                 fn area(&self) -> int { self.v.area() }
             }
             fn f<T: Shape>(a: T) -> int { a.area() } f(H { v: H { v: P { x: 1 } } })",
            "fn f<T: Shape>(a: T) -> int { a.area() } let g: fn(P) -> int = f; g(P { x: 1 })",
            "impl Later for P { fn n(self, p: P) -> Self { p } }
             trait Later { fn n(self, p: Self) -> Self; } P { x: 1 }.n(P { x: 2 })",
        ] {
            let input = format!("{shape}{code}");
            assert_eq!(warnings(&input), Vec::<String>::new(), "{code}");
        }
        for (code, message) in [
            (
                "fn f<T: Shape>(a: T) -> int { a.area() } f(1);",
                "3:42: T: Shape is not satisfied, int does not implement Shape",
            ),
            (
                "struct B<T> { v: T } impl Shape for B<int> { fn area(&self) -> int { self.v } }
fn f<T: Shape>(a: T) -> int { a.area() } f(B { v: true });",
                "4:42: T: Shape is not satisfied, B<bool> does not implement Shape",
            ),
            (
                "struct B<T> { v: T } impl<T: Ord> Shape for B<T> { fn area(&self) -> int { 1 } }
fn f<T: Shape>(a: T) -> int { a.area() } f(B { v: || 1 });",
                "4:42: T: Shape is not satisfied, B<fn() -> int> does not implement Shape",
            ),
            (
                "fn f<T: Shape>(a: T) -> int { a.area() } fn g<U: Ord>(u: U) -> int { f(u) }",
                "3:70: T: Shape is not satisfied, U does not implement Shape",
            ),
            (
                "fn f<T: Shape>(a: T) -> bool { a == a }",
                "3:34: cannot compare values of type T",
            ),
            (
                "fn f<T: Ord>(a: T) -> int { a.area() }",
                "3:31: no method area on T",
            ),
            (
                "fn f<T: Shape>(a: T) -> int { a.area(1) }",
                "3:33: area expects 0 arguments, got 1",
            ),
            (
                "trait Flat { fn area(&self) -> int; }
fn f<T: Shape + Flat>(a: T) -> int { a.area() }",
                "4:40: area is in both Shape and Flat",
            ),
            (
                "fn f<T: Shap>(a: T) -> int { a.area() } f(1);",
                "3:9: unknown trait Shap",
            ),
            ("fn f(_a: Shape) {}", "3:10: Shape is a trait, not a type"),
            ("trait P {}", "3:7: duplicate type: P"),
            ("trait Ord {}", "3:7: Ord is a built-in trait"),
            (
                "trait D { fn d(self); fn d(self); }",
                "3:26: duplicate function: D::d",
            ),
        ] {
            let input = format!("{}\n{code}", shape.trim_end());
            assert_eq!(error(&input), message, "{code}");
        }
    }

    #[test]
    fn bounds_of_traits() {
        for code in [
            // `T: B` gives what `B` and `A` need.
            "trait B: A {} trait A: Ord { fn a(&self) -> int; }
             fn g<U: A>(x: U) -> int { x.a() }
             fn f<T: B>(x: T, y: T) -> bool { x < y && x == y && x.a() == g(y) }
             impl B for int {} impl A for int { fn a(&self) -> int { *self } } f(1, 2)",
            "trait A: Ord { fn max(self, o: Self) -> Self { if self > o { self } else { o } } }
             impl<T: A> A for [T] {} impl A for int {} [1].max([2])",
            // Two ways to the same trait.
            "trait A { fn a(self) {} } trait B: A {} trait C: A {} trait D: B + C {}
             fn f<T: D + A>(x: T) { x.a() }",
        ] {
            assert_eq!(warnings(code), Vec::<String>::new(), "{code}");
        }
        for (code, expected) in [
            (
                "trait A {} trait B: A + Ord {} struct F { f: fn() } impl B for F {}",
                vec![
                    "1:64: Self: A is not satisfied, F does not implement A",
                    "1:64: Self: Ord is not satisfied, cannot order values of type F",
                ],
            ),
            (
                "trait A: Eq {} impl<T> A for [T] {} impl<T: Eq> A for Map<int, T> {}",
                vec!["1:30: Self: Eq is not satisfied, cannot compare values of type [T]"],
            ),
            (
                "trait A: B {} trait B: A {} trait C: C {} trait D: A {}",
                vec![
                    "1:7: recursive trait: A",
                    "1:21: recursive trait: B",
                    "1:35: recursive trait: C",
                ],
            ),
            (
                "trait A: Foo {} fn f<T: A>(x: T) { x.n() }",
                vec!["1:10: unknown trait Foo"],
            ),
            (
                "trait A: B { fn n(self); } trait B { fn n(self); } fn f<T: A>(x: T) { x.n() }",
                vec!["1:73: n is in both A and B"],
            ),
            (
                "trait A: Eq { fn a(self) -> bool { self < self } }",
                vec!["1:41: cannot order values of type Self"],
            ),
        ] {
            assert_eq!(errors(code), expected, "{code}");
        }
    }

    #[test]
    fn default_methods() {
        let shape =
            "trait Shape { fn area(&self) -> int; fn big(&self) -> bool { self.area() > 9 } }
            struct P {} fn f<T: Shape>(x: T) -> bool { x.big() }";
        for code in [
            "impl Shape for P { fn area(&self) -> int { 1 } } P {}.big() || f(P {}) || P::big(&P {})",
            "impl Shape for P { fn area(&self) -> int { 1 } fn big(&self) -> bool { true } } f(P {})",
            "impl<T> Shape for [T] { fn area(&self) -> int { self.len() } } [1].big() || f([true])",
            "trait Me { fn me(self, o: Self) -> [Self] { let x: Self = self; [x, o] } }
             impl Me for int {} 1.me(2)[0] + 1",
        ] {
            let input = format!("{shape}{code}");
            assert_eq!(warnings(&input), Vec::<String>::new(), "{code}");
        }
        for (code, expected) in [
            (
                "impl Shape for P {}",
                vec!["3:16: P does not implement area of Shape"],
            ),
            (
                "impl Shape for P { fn area(&self) -> int { 1 } fn big(&self) {} }",
                vec!["3:51: big of Shape has type fn(&P) -> bool, found fn(&P)"],
            ),
            (
                "trait A { fn a(&self) -> int { self.w } fn b(self) -> bool { self == self }
fn c(self) -> int { true } fn d(self) { self.e(); } }",
                vec![
                    "3:37: Self has no fields",
                    "3:67: cannot compare values of type Self",
                    "4:21: expected int, found bool",
                    "4:46: no method e on Self",
                ],
            ),
            (
                "trait A { fn a(self) {} } impl A for P {} impl P { fn a(self) {} }",
                vec!["3:38: duplicate function: P::a"],
            ),
            (
                "trait A { fn a(self) {} } trait B { fn a(self) {} } impl A for P {} impl B for P {}",
                vec!["3:80: duplicate function: P::a"],
            ),
            (
                "trait A { fn a(self) {} } impl A for P {} impl A for P {}",
                vec!["3:54: A is already implemented for P"],
            ),
            (
                "trait A { fn a(self) {} } enum E { a } impl A for E {}",
                vec!["3:51: duplicate function: E::a"],
            ),
            (
                "trait A { fn len(self) {} } impl A for str {}",
                vec!["3:40: str already has a method len"],
            ),
            (
                "trait A { fn get(self) {} } impl A for [int] {}",
                vec!["3:40: [int] already has a method get"],
            ),
            (
                r#"[1].get("a"); [1].get();"#,
                vec![
                    "3:9: expected int, found str",
                    "3:19: get expects 1 argument, got 0",
                ],
            ),
            (
                "trait A { fn a(self) {} } impl A for P {} A::a(P {});",
                vec!["3:43: no function a on A"],
            ),
        ] {
            let input = format!("{shape}\n{code}");
            assert_eq!(errors(&input), expected, "{code}");
        }
    }

    #[test]
    fn traits_of_builtin_types() {
        let show = "trait Show { fn show(&self) -> str; }
            impl Show for int { fn show(&self) -> str { self.to_str() } }
            fn f<T: Show>(x: T) -> str { x.show() } ";
        for code in [
            "f(1) + 1.show() + int::show(&1)",
            "impl<T: Show> Show for [T] { fn show(&self) -> str { self[0].show() } }
             f([[1]]) + [].show() + [1].show()",
            "impl<K: Ord + Show, V> Show for Map<K, V> { fn show(&self) -> str { \"\" } }
             f([1: true]) + [1: 2.5].show()",
            "impl Show for Range { fn show(&self) -> str { self.start().show() } }
             trait Start { fn start(&self) -> int; }
             impl Start for Range { fn start(&self) -> int { for i in *self { return i; } 0 } }
             f(1..2)",
        ] {
            let input = format!("{show}{code}");
            assert_eq!(warnings(&input), Vec::<String>::new(), "{code}");
        }
        let blank = "{ fn show(&self) -> str { \"\" } }";
        for (code, message) in [
            (
                "f([1]);",
                "4:1: T: Show is not satisfied, [int] does not implement Show",
            ),
            ("true.show();", "4:6: no method show on bool"),
            ("[1].show();", "4:5: no method show on [int]"),
            (
                "impl Show for int BLANK",
                "4:15: Show is already implemented for int",
            ),
            (
                "impl Show for [int] BLANK impl<T> Show for [T] BLANK",
                "4:71: Show is already implemented for arrays",
            ),
            (
                "impl Show for [int] BLANK f([true]);",
                "4:54: T: Show is not satisfied, [bool] does not implement Show",
            ),
            (
                "impl Show for [int] BLANK [true].show();",
                "4:61: expected [int], found [bool]",
            ),
            (
                "impl<T: Show> Show for [T] BLANK [true].show();",
                "4:68: T: Show is not satisfied, bool does not implement Show",
            ),
            (
                "impl Show for [int] {}",
                "4:15: [int] does not implement show of Show",
            ),
            (
                "impl Show for Map<int> BLANK",
                "4:15: Map expects 2 type arguments, got 1",
            ),
            (
                "trait Len { fn len(&self) -> int; }
impl Len for str { fn len(&self) -> int { 0 } }",
                "5:23: str already has a method len",
            ),
            (
                "trait Inc { fn inc(&mut self); }
impl Inc for int { fn inc(&mut self) { *self += 1; } } let n = 1; n.inc();",
                "5:67: cannot borrow immutable variable as mutable: n",
            ),
            (
                "trait A { fn a(self) -> int; }
impl A for [int] { fn a(self) -> int { if let Self::B = self { 1 } else { 2 } } }",
                "5:47: []::B is not a variant",
            ),
        ] {
            let code = code.replace("BLANK", blank);
            assert_eq!(error(&format!("{show}\n{code}")), message, "{code}");
        }
    }

    // A trait must not take the name of a method that the type has.
    #[test]
    fn builtin_methods_are_taken() {
        for (ty, value, methods) in [
            ("int", "1", "abs() to_char() to_float() to_str()"),
            (
                "float",
                "1.5",
                "abs() acos() asin() atan() atan2(1.0) ceil() cos() exp() floor() ln() log10() \
                 log2() pow(1.0) round() sin() sqrt() tan() to_int() to_str()",
            ),
            ("bool", "true", "to_str()"),
            (
                "char",
                "'a'",
                "is_alpha() is_digit() is_space() to_int() to_lower() to_str() to_upper()",
            ),
            (
                "str",
                "\"\"",
                "bytes() chars() contains(\"\") len() push('a') split(\"\") to_float() to_int() to_lower() to_upper() trim()",
            ),
            ("Range", "(0..1)", "contains(1) len()"),
            (
                "[str]",
                "[\"\"]",
                "contains(\"\") join(\"\") len() pop() push(\"\") reverse() sort()",
            ),
            (
                "Map<int, int>",
                "[1: 2]",
                "contains(1) get(1) insert(1,1) keys() len() remove(1) values()",
            ),
        ] {
            for call in methods.split(' ') {
                let input = format!("let mut v: {ty} = {value}; v.{call}; v");
                assert_eq!(errors(&input), Vec::<String>::new(), "{input}");
                let (method, _) = call.split_once('(').unwrap();
                let input = format!(
                    "trait A {{ fn {method}(self); }} impl A for {ty} {{ fn {method}(self) {{}} }}"
                );
                let message = format!("{ty} already has a method {method}");
                assert!(error(&input).ends_with(&message), "{input}");
            }
        }
    }

    #[test]
    fn trait_impl_errors() {
        for (code, expected) in [
            ("impl A for P {}", vec!["2:12: P does not implement a of A"]),
            (
                "impl A for P { fn a(&self) -> str { \"\" } fn b(self) {} }",
                vec![
                    "2:19: a of A has type fn(&P) -> int, found fn(&P) -> str",
                    "2:45: no method b in trait A",
                ],
            ),
            (
                "impl A for P { fn a(self) -> int { 1 } }",
                vec!["2:19: a of A has type fn(&P) -> int, found fn(P) -> int"],
            ),
            (
                "impl A for P { fn a(p: &P) -> int { p.x } }",
                vec!["2:19: a of A takes self"],
            ),
            (
                "impl A for P { fn a(&self) -> int { 1 } } impl A for P { fn a(&self) -> int { 2 } }",
                vec!["2:54: A is already implemented for P"],
            ),
            (
                "impl A for P { fn a(&self) -> int { 1 } } impl P { fn a(&self) -> int { 2 } }",
                vec!["2:55: duplicate function: P::a"],
            ),
            ("impl B for P {}", vec!["2:6: unknown trait B"]),
            ("impl P for P {}", vec!["2:6: unknown trait P"]),
            ("impl Ord for P {}", vec!["2:6: Ord is a built-in trait"]),
            (
                "impl A for P { fn a(&self) -> Foo { 1 } }",
                vec!["2:31: unknown type: Foo"],
            ),
        ] {
            let input = format!("trait A {{ fn a(&self) -> int; }} struct P {{ x: int }}\n{code}");
            assert_eq!(errors(&input), expected, "{code}");
        }
    }

    #[test]
    fn tests_are_checked() {
        let f = "fn f() -> int { 1 }";
        for (code, expected) in [
            ("test \"a\" { assert(f() == 1); return; }", vec![]),
            (
                "let x = 1; test \"a\" { print(x); } x",
                vec!["2:29: undefined variable: x"],
            ),
            ("test \"a\" { 5 }", vec!["2:12: expected (), found int"]),
            (
                "test \"a\" {} test \"b\" {} test \"a\" {}",
                vec!["2:30: test \"a\" is already defined"],
            ),
            // A test has no name in the program.
            ("test \"f\" {}", vec![]),
            ("test \"a\" {} a()", vec!["2:13: undefined function: a"]),
        ] {
            assert_eq!(errors(&format!("{f}\n{code}")), expected, "{code}");
        }
        assert_eq!(
            warnings("test \"a\" { let x = 1; }"),
            ["1:16: unused variable: x"]
        );
    }

    #[test]
    fn assert_takes_a_bool() {
        for (input, expected) in [
            ("assert(1 < 2);", vec![]),
            ("assert(5);", vec!["1:8: expected bool, found int"]),
            ("assert();", vec!["1:1: assert expects 1 argument, got 0"]),
            (
                "assert(true, \"a\");",
                vec!["1:1: assert expects 1 argument, got 2"],
            ),
            (
                "let n: int = assert(true); n",
                vec!["1:14: expected int, found ()"],
            ),
            ("fn assert(n: int) -> int { n } assert(1) + 1", vec![]),
        ] {
            assert_eq!(errors(input), expected, "{input}");
        }
    }
}
