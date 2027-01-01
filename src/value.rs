use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use crate::ast::written;
use crate::chunk::Function;
use crate::lexer::{Base, Fill, Format, quote, write_float};
use crate::prelude::short_name;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    // Never NaN or infinite, so that floats have an order.
    Float(f64),
    Bool(bool),
    Str(Rc<String>),
    Char(char),
    // `start..end`, or `start..=end` with `inclusive`.
    Range {
        start: i64,
        end: i64,
        inclusive: bool,
    },
    Array(Rc<Vec<Value>>),
    Map(Rc<BTreeMap<Value, Value>>),
    Tuple(Rc<Vec<Value>>),
    Struct(Rc<Struct>),
    Enum(Rc<Enum>),
    Unit,
    Function(Rc<Function>),
    Closure(Rc<Closure>),
    // The checker makes sure that it never outlives its place.
    Ref(Place),
}

// No float is NaN, so every value equals itself.
impl Eq for Value {}

impl PartialOrd for Value {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// The order of `<`, `sort` and the keys of a map. `false` comes before `true`,
// and an enum value of an earlier variant before one of a later variant.
impl Ord for Value {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Value::Float(l), Value::Float(r)) => l.partial_cmp(r).expect("no float is NaN"),
            (Value::Str(l), Value::Str(r)) => l.cmp(r),
            (Value::Char(l), Value::Char(r)) => l.cmp(r),
            (Value::Bool(l), Value::Bool(r)) => l.cmp(r),
            (Value::Unit, Value::Unit) => Ordering::Equal,
            (Value::Array(l), Value::Array(r)) | (Value::Tuple(l), Value::Tuple(r)) => l.cmp(r),
            (Value::Struct(l), Value::Struct(r)) => l.fields.cmp(&r.fields),
            (Value::Enum(l), Value::Enum(r)) => {
                (l.variant.cmp(&r.variant)).then_with(|| l.fields.cmp(&r.fields))
            }
            _ => self.as_int().cmp(&other.as_int()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Closure {
    pub function: Rc<Function>,
    pub captures: Vec<Value>,
}

// A local, followed by fields and elements inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    // Counted from the first local of the program, not of a function.
    pub slot: usize,
    // `None` for the local itself, so that a reference to it takes no memory.
    path: Option<Rc<Path>>,
}

// Most places inside a local are one step away, which needs no `Vec`.
#[derive(Debug, Clone, PartialEq)]
struct Path {
    first: Key,
    rest: Vec<Key>,
}

impl Place {
    pub fn local(slot: usize) -> Self {
        Self { slot, path: None }
    }

    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        let path = self.path.as_deref();
        let first = path.map(|path| &path.first);
        first
            .into_iter()
            .chain(path.map_or(&[][..], |path| &path.rest))
    }

    pub fn push(&mut self, key: Key) {
        match &mut self.path {
            Some(path) => Rc::make_mut(path).rest.push(key),
            None => {
                let rest = Vec::new();
                self.path = Some(Rc::new(Path { first: key, rest }));
            }
        }
    }

    pub fn pop(&mut self) -> Option<Key> {
        let path = Rc::make_mut(self.path.as_mut()?);
        let last = path.rest.pop();
        last.or_else(|| self.path.take().map(|path| path.first.clone()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    Index(i64),
    // A key of a map, which leads to its value wherever the entry is.
    Entry(Value),
    Field(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Struct {
    pub def: Rc<StructDef>,
    // In the order of `def.fields`.
    pub fields: Vec<Value>,
}

// What a struct value needs to know about its declaration to be printed.
#[derive(Debug, PartialEq)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Enum {
    pub def: Rc<EnumDef>,
    // The place of the variant in `def.variants`.
    pub variant: usize,
    pub fields: Vec<Value>,
}

// The names of the variants, each with the names of its fields if they
// have them.
#[derive(Debug, PartialEq)]
pub struct EnumDef {
    pub name: String,
    pub variants: Vec<(String, Vec<String>)>,
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Value::Int(n) => write!(f, "{n}"),
            Value::Float(x) => write_float(f, *x),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Str(s) => write!(f, "{s}"),
            Value::Char(c) => write!(f, "{c}"),
            Value::Range {
                start,
                end,
                inclusive,
            } => {
                let op = if *inclusive { "..=" } else { ".." };
                write!(f, "{start}{op}{end}")
            }
            Value::Array(items) => {
                write!(f, "[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write_inner(f, item)?;
                }
                write!(f, "]")
            }
            Value::Map(entries) if entries.is_empty() => write!(f, "[:]"),
            Value::Map(entries) => {
                write!(f, "[")?;
                for (i, (key, value)) in entries.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write_inner(f, key)?;
                    write!(f, ": ")?;
                    write_inner(f, value)?;
                }
                write!(f, "]")
            }
            Value::Tuple(items) => {
                write!(f, "(")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write_inner(f, item)?;
                }
                if items.len() == 1 {
                    write!(f, ",")?;
                }
                write!(f, ")")
            }
            Value::Struct(value) => write_named(
                f,
                &written(&value.def.name),
                &value.def.fields,
                &value.fields,
            ),
            Value::Enum(value) => {
                let (name, names) = &value.def.variants[value.variant];
                if !names.is_empty() {
                    return write_named(f, name, names, &value.fields);
                }
                write!(f, "{name}")?;
                if value.fields.is_empty() {
                    return Ok(());
                }
                write!(f, "(")?;
                for (i, field) in value.fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write_inner(f, field)?;
                }
                write!(f, ")")
            }
            Value::Unit => write!(f, "()"),
            Value::Function(function) => write!(f, "<fn {}>", written(short_name(&function.name))),
            Value::Closure(_) => write!(f, "<closure>"),
            Value::Ref(_) => write!(f, "<ref>"),
        }
    }
}

impl Value {
    pub fn str(text: impl Into<String>) -> Self {
        Value::Str(Rc::new(text.into()))
    }

    pub fn field(&self, place: usize) -> &Value {
        match self {
            Value::Struct(value) => &value.fields[place],
            Value::Enum(value) => &value.fields[place],
            Value::Tuple(items) => &items[place],
            _ => panic!("the checker only lets structs, variants and tuples have fields"),
        }
    }

    // The value as `{x:8.2}` in a string writes it.
    pub fn formatted(&self, format: Format) -> String {
        let text = match (self, format.decimals, format.base) {
            (Value::Float(x), decimals, _) if format.exponent => scientific(*x, decimals),
            (Value::Float(x), Some(decimals), _) => fixed(*x, decimals),
            (Value::Int(n), _, Some(base)) => in_base(*n, base),
            _ => self.to_string(),
        };
        let missing = format.width.saturating_sub(text.chars().count());
        let is_number = matches!(self, Value::Int(_) | Value::Float(_));
        match format.fill {
            Some(Fill::Zeros) => {
                let digits = text.trim_start_matches('-');
                let sign = &text[..text.len() - digits.len()];
                format!("{sign}{}{digits}", "0".repeat(missing))
            }
            Some(Fill::Before) => " ".repeat(missing) + &text,
            None if is_number => " ".repeat(missing) + &text,
            Some(Fill::After) | None => text + &" ".repeat(missing),
        }
    }
}

fn in_base(n: i64, base: Base) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let n = n.unsigned_abs();
    match base {
        Base::Binary => format!("{sign}{n:b}"),
        Base::Octal => format!("{sign}{n:o}"),
        Base::Hex => format!("{sign}{n:x}"),
        Base::UpperHex => format!("{sign}{n:X}"),
    }
}

// The digits of a half rounded away from zero, where `rounded` has them from
// `format!` and `half` has one more, its 5.
fn away_from_zero(mut rounded: String, half: &str) -> String {
    // `format!` takes a half to the even digit. If that was toward zero, the
    // digit is at most 8, so one more needs no carry.
    if half[..half.len() - 1].trim_end_matches('.') == rounded
        && let Some(digit) = rounded.pop()
    {
        rounded.push(char::from(digit as u8 + 1));
    }
    rounded
}

// `x` with a power of 10 after a digit from 1 to 9, and with this many digits
// after the dot or as many as make it read back the same.
fn scientific(x: f64, decimals: Option<usize>) -> String {
    let Some(decimals) = decimals else {
        return format!("{x:e}");
    };
    // No minus before zeros, as in `fixed`.
    let x = if x == 0.0 { 0.0 } else { x };
    let parts = |decimals: usize| {
        let text = format!("{x:.decimals$e}");
        let (digits, power) = text.split_once('e').expect("this format has an `e`");
        (digits.to_string(), power.to_string())
    };
    let (rounded, power) = parts(decimals);
    let (half, _) = parts(decimals + 1);
    // No float has more digits than this, so these are all of them.
    let is_half = || parts(800).0.trim_end_matches('0') == half;
    if half.ends_with('5') && is_half() {
        return format!("{}e{power}", away_from_zero(rounded, &half));
    }
    format!("{rounded}e{power}")
}

// `x` with this many digits after the dot. A half goes away from zero, as in
// `round`, and there is no minus before zeros.
fn fixed(x: f64, decimals: usize) -> String {
    // Whether `x` is exactly between two results. A float whose last digit is
    // at place n after the dot in binary has it at place n in decimal too, so
    // `x` is then odd in units of the next binary place.
    let halves = x.abs() * 2f64.powi(decimals as i32 + 1);
    let mut text = format!("{x:.decimals$}");
    if halves % 2.0 == 1.0 {
        text = away_from_zero(text, &format!("{x:.*}", decimals + 1));
    }
    match text.strip_prefix('-') {
        Some(zeros) if zeros.chars().all(|c| matches!(c, '0' | '.')) => zeros.to_string(),
        _ => text,
    }
}

// `P { x: 1, y: 2 }`, or `P {}` without fields.
fn write_named(
    f: &mut fmt::Formatter,
    name: &str,
    names: &[String],
    fields: &[Value],
) -> fmt::Result {
    write!(f, "{name} {{")?;
    for (i, (name, field)) in names.iter().zip(fields).enumerate() {
        if i > 0 {
            write!(f, ",")?;
        }
        write!(f, " {name}: ")?;
        write_inner(f, field)?;
    }
    if !fields.is_empty() {
        write!(f, " ")?;
    }
    write!(f, "}}")
}

// Quotes keep `["a, b"]` apart from `["a", "b"]`, and `['1']` from `[1]`.
fn write_inner(f: &mut fmt::Formatter, value: &Value) -> fmt::Result {
    match value {
        Value::Str(s) => write!(f, "{}", quote(s)),
        Value::Char(c) => write!(f, "{c:?}"),
        _ => write!(f, "{value}"),
    }
}

// `value` as it is written inside an array.
pub fn inner(value: &Value) -> String {
    struct Inner<'a>(&'a Value);
    impl fmt::Display for Inner<'_> {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write_inner(f, self.0)
        }
    }
    Inner(value).to_string()
}

// The checker guarantees the operand types, so a mismatch here is a bug.
impl Value {
    pub fn as_int(&self) -> i64 {
        match self {
            Value::Int(n) => *n,
            other => panic!("expected int, found {other}"),
        }
    }

    // The start, the end and whether the end is in the range.
    pub fn as_range(&self) -> (i64, i64, bool) {
        match *self {
            Value::Range {
                start,
                end,
                inclusive,
            } => (start, end, inclusive),
            ref other => panic!("expected range, found {other}"),
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            other => panic!("expected bool, found {other}"),
        }
    }
}
