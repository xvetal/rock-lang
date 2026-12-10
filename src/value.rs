use std::fmt;
use std::rc::Rc;

use crate::chunk::Function;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Bool(bool),
    Str(Rc<str>),
    Char(char),
    Array(Rc<Vec<Value>>),
    Tuple(Rc<Vec<Value>>),
    Struct(Rc<Struct>),
    Enum(Rc<Enum>),
    Unit,
    Function(Rc<Function>),
    Closure(Rc<Closure>),
    // Only a parameter holds one, so it never outlives its place.
    Ref(Rc<Place>),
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
    pub path: Vec<Key>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    Index(i64),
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

// The names of the variants, each with its number of fields.
#[derive(Debug, PartialEq)]
pub struct EnumDef {
    pub name: String,
    pub variants: Vec<(String, usize)>,
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Value::Int(n) => write!(f, "{n}"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Str(s) => write!(f, "{s}"),
            Value::Char(c) => write!(f, "{c}"),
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
            Value::Struct(value) => {
                write!(f, "{} {{", value.def.name)?;
                for (i, (name, field)) in value.def.fields.iter().zip(&value.fields).enumerate() {
                    if i > 0 {
                        write!(f, ",")?;
                    }
                    write!(f, " {name}: ")?;
                    write_inner(f, field)?;
                }
                if !value.fields.is_empty() {
                    write!(f, " ")?;
                }
                write!(f, "}}")
            }
            Value::Enum(value) => {
                write!(f, "{}", value.def.variants[value.variant].0)?;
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
            Value::Function(function) => write!(f, "<fn {}>", function.name),
            Value::Closure(_) => write!(f, "<closure>"),
            Value::Ref(_) => write!(f, "<ref>"),
        }
    }
}

// Quotes keep `["a, b"]` apart from `["a", "b"]`, and `['1']` from `[1]`.
fn write_inner(f: &mut fmt::Formatter, value: &Value) -> fmt::Result {
    match value {
        Value::Str(s) => write!(f, "{s:?}"),
        Value::Char(c) => write!(f, "{c:?}"),
        _ => write!(f, "{value}"),
    }
}

// The checker guarantees the operand types, so a mismatch here is a bug.
impl Value {
    pub fn as_int(&self) -> i64 {
        match self {
            Value::Int(n) => *n,
            other => panic!("expected int, found {other}"),
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            other => panic!("expected bool, found {other}"),
        }
    }
}
