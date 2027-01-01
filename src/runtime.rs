use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::ops::Range;
use std::rc::Rc;

use crate::ast::{BinaryOp, MathFn, UnaryOp};
use crate::lexer::Pos;
use crate::value::Value;

pub const MAX_CALL_DEPTH: usize = 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeError {
    pub kind: RuntimeErrorKind,
    pub pos: Pos,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.pos, self.kind)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeErrorKind {
    DivisionByZero,
    IntegerOverflow,
    FloatOverflow,
    // By how many bits.
    ShiftOutOfRange(i64),
    NegativeSqrt,
    Logarithm,
    // The method and the number.
    NotSine(&'static str, String),
    FractionalPower,
    // For `to_int`.
    BadBase(i64),
    StackOverflow,
    IndexOutOfBounds { index: i64, len: usize },
    SliceOutOfBounds { index: i64, len: usize },
    SliceOrder { start: usize, end: usize },
    NotCharBoundary(usize),
    // The key as an array would print it.
    KeyNotFound(String),
    Output(io::ErrorKind),
    Input(io::ErrorKind),
    // The message that the program gives to `panic`.
    Panic(String),
    // Not an error outside a test: the program ends with this code.
    Exit(u8),
    // For `exit`.
    BadExitCode(i64),
    // The comparison that does not hold, or none for another condition.
    Assertion(Option<String>),
}

impl RuntimeErrorKind {
    pub fn at(self, pos: Pos) -> RuntimeError {
        RuntimeError { kind: self, pos }
    }
}

impl fmt::Display for RuntimeErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            RuntimeErrorKind::DivisionByZero => write!(f, "division by zero"),
            RuntimeErrorKind::IntegerOverflow => write!(f, "integer overflow"),
            RuntimeErrorKind::FloatOverflow => write!(f, "float overflow"),
            RuntimeErrorKind::ShiftOutOfRange(n) => {
                write!(f, "cannot shift by {n}, only by 0 to 63")
            }
            RuntimeErrorKind::NegativeSqrt => write!(f, "square root of a negative number"),
            RuntimeErrorKind::Logarithm => {
                write!(f, "logarithm of a number that is not positive")
            }
            RuntimeErrorKind::NotSine(method, x) => {
                write!(f, "{method} needs a number from -1 to 1, got {x}")
            }
            RuntimeErrorKind::FractionalPower => {
                write!(f, "fractional power of a negative number")
            }
            RuntimeErrorKind::BadBase(base) => {
                write!(f, "to_int needs a base from 2 to 36, got {base}")
            }
            RuntimeErrorKind::StackOverflow => {
                write!(f, "stack overflow: more than {MAX_CALL_DEPTH} nested calls")
            }
            RuntimeErrorKind::IndexOutOfBounds { index, len } => {
                write!(f, "index {index} out of bounds for length {len}")
            }
            RuntimeErrorKind::SliceOutOfBounds { index, len } => {
                write!(f, "slice index {index} out of bounds for length {len}")
            }
            RuntimeErrorKind::SliceOrder { start, end } => {
                write!(f, "slice starts at {start} but ends at {end}")
            }
            RuntimeErrorKind::NotCharBoundary(index) => {
                write!(f, "byte index {index} is not a char boundary")
            }
            RuntimeErrorKind::KeyNotFound(key) => write!(f, "key not found: {key}"),
            RuntimeErrorKind::Output(kind) => write!(f, "cannot write output: {kind}"),
            RuntimeErrorKind::Input(kind) => write!(f, "cannot read input: {kind}"),
            RuntimeErrorKind::Panic(message) => write!(f, "{message}"),
            RuntimeErrorKind::Exit(code) => write!(f, "exit with code {code}"),
            RuntimeErrorKind::BadExitCode(code) => {
                write!(f, "exit needs a code from 0 to 255, got {code}")
            }
            RuntimeErrorKind::Assertion(None) => write!(f, "assertion failed"),
            RuntimeErrorKind::Assertion(Some(sides)) => write!(f, "assertion failed: {sides}"),
        }
    }
}

pub fn unary(op: &UnaryOp, value: Value) -> Result<Value, RuntimeErrorKind> {
    match op {
        UnaryOp::Neg if let Value::Float(x) = value => Ok(Value::Float(-x)),
        UnaryOp::Neg => checked(value.as_int().checked_neg()),
        UnaryOp::Flip => Ok(Value::Int(!value.as_int())),
        UnaryOp::Not => Ok(Value::Bool(!value.as_bool())),
    }
}

// For two ints there is `int_binary`.
pub fn binary(op: &BinaryOp, l: Value, r: Value) -> Result<Value, RuntimeErrorKind> {
    if let (Value::Float(l), Value::Float(r)) = (&l, &r)
        && let Some(result) = float_arithmetic(op, *l, *r)
    {
        return result.map(Value::Float);
    }
    match op {
        BinaryOp::Eq => Ok(Value::Bool(l == r)),
        BinaryOp::Ne => Ok(Value::Bool(l != r)),
        BinaryOp::Lt => Ok(Value::Bool(l < r)),
        BinaryOp::Le => Ok(Value::Bool(l <= r)),
        BinaryOp::Gt => Ok(Value::Bool(l > r)),
        BinaryOp::Ge => Ok(Value::Bool(l >= r)),
        _ => match (l, r) {
            // A string that nothing else holds grows without a copy.
            (Value::Str(mut l), Value::Str(r)) => {
                match Rc::get_mut(&mut l) {
                    Some(l) => l.push_str(&r),
                    None => l = Rc::new([l.as_str(), &r].concat()),
                }
                Ok(Value::Str(l))
            }
            (l, r) => panic!("the checker lets no {op:?} take {l} and {r}"),
        },
    }
}

#[inline]
pub fn int_binary(op: &BinaryOp, l: i64, r: i64) -> Result<Value, RuntimeErrorKind> {
    match op {
        BinaryOp::Eq => Ok(Value::Bool(l == r)),
        BinaryOp::Ne => Ok(Value::Bool(l != r)),
        BinaryOp::Lt => Ok(Value::Bool(l < r)),
        BinaryOp::Le => Ok(Value::Bool(l <= r)),
        BinaryOp::Gt => Ok(Value::Bool(l > r)),
        BinaryOp::Ge => Ok(Value::Bool(l >= r)),
        BinaryOp::Add => checked(l.checked_add(r)),
        BinaryOp::Sub => checked(l.checked_sub(r)),
        BinaryOp::Mul => checked(l.checked_mul(r)),
        BinaryOp::Div => checked(l.checked_div(divisor(r)?)),
        // `i64::MIN % -1` is 0. `checked_rem` reports an overflow there,
        // as the quotient does not fit, but the remainder does.
        BinaryOp::Rem => Ok(Value::Int(l.wrapping_rem(divisor(r)?))),
        BinaryOp::BitAnd => Ok(Value::Int(l & r)),
        BinaryOp::BitOr => Ok(Value::Int(l | r)),
        BinaryOp::BitXor => Ok(Value::Int(l ^ r)),
        // The bits that do not fit are lost, which is no overflow.
        BinaryOp::Shl => Ok(Value::Int(l << shift(r)?)),
        BinaryOp::Shr => Ok(Value::Int(l >> shift(r)?)),
    }
}

fn shift(n: i64) -> Result<u32, RuntimeErrorKind> {
    match u32::try_from(n) {
        Ok(bits) if bits < i64::BITS => Ok(bits),
        _ => Err(RuntimeErrorKind::ShiftOutOfRange(n)),
    }
}

// The result of `op`, unless it is a comparison. One that is not a number or
// is infinite is an error, which keeps such values out of the program.
fn float_arithmetic(op: &BinaryOp, l: f64, r: f64) -> Option<Result<f64, RuntimeErrorKind>> {
    let result = match op {
        BinaryOp::Add => l + r,
        BinaryOp::Sub => l - r,
        BinaryOp::Mul => l * r,
        BinaryOp::Div | BinaryOp::Rem if r == 0.0 => {
            return Some(Err(RuntimeErrorKind::DivisionByZero));
        }
        BinaryOp::Div => l / r,
        BinaryOp::Rem => l % r,
        _ => return None,
    };
    Some(finite(result))
}

fn finite(x: f64) -> Result<f64, RuntimeErrorKind> {
    if x.is_finite() {
        Ok(x)
    } else {
        Err(RuntimeErrorKind::FloatOverflow)
    }
}

pub fn truncate(x: f64) -> Result<Value, RuntimeErrorKind> {
    // `i64::MAX` has no float of its own and would round up to 2^63, which
    // does not fit, so the end is `-i64::MIN`.
    let least = i64::MIN as f64;
    let whole = x.trunc();
    checked((least..-least).contains(&whole).then_some(whole as i64))
}

pub fn sqrt(x: f64) -> Result<f64, RuntimeErrorKind> {
    if x < 0.0 {
        return Err(RuntimeErrorKind::NegativeSqrt);
    }
    Ok(x.sqrt())
}

pub fn math(function: MathFn, x: f64) -> Result<f64, RuntimeErrorKind> {
    let not_sine = |method| {
        let x = Value::Float(x).to_string();
        Err(RuntimeErrorKind::NotSine(method, x))
    };
    match function {
        MathFn::Ln | MathFn::Log2 | MathFn::Log10 if x <= 0.0 => Err(RuntimeErrorKind::Logarithm),
        MathFn::Asin if x.abs() > 1.0 => not_sine("asin"),
        MathFn::Acos if x.abs() > 1.0 => not_sine("acos"),
        MathFn::Sin => Ok(x.sin()),
        MathFn::Cos => Ok(x.cos()),
        MathFn::Tan => finite(x.tan()),
        MathFn::Asin => Ok(x.asin()),
        MathFn::Acos => Ok(x.acos()),
        MathFn::Atan => Ok(x.atan()),
        MathFn::Exp => finite(x.exp()),
        MathFn::Ln => Ok(x.ln()),
        MathFn::Log2 => Ok(x.log2()),
        MathFn::Log10 => Ok(x.log10()),
    }
}

pub fn pow(x: f64, power: f64) -> Result<f64, RuntimeErrorKind> {
    if x == 0.0 && power < 0.0 {
        return Err(RuntimeErrorKind::DivisionByZero);
    }
    if x < 0.0 && power.fract() != 0.0 {
        return Err(RuntimeErrorKind::FractionalPower);
    }
    finite(x.powf(power))
}

pub fn abs(value: Value) -> Result<Value, RuntimeErrorKind> {
    match value {
        Value::Float(x) => Ok(Value::Float(x.abs())),
        value => checked(value.as_int().checked_abs()),
    }
}

// The float that `s` writes as a literal does, though the fraction may be
// left out, a sign may come first, as in `to_int`, and `E` may stand for `e`,
// as other programs write it.
pub fn parse_float(s: &str) -> Option<f64> {
    let unsigned = s.strip_prefix(['-', '+']).unwrap_or(s);
    let (number, power) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let power = power.strip_prefix(['-', '+']).unwrap_or(power);
    let (whole, fraction) = number.split_once('.').unwrap_or((number, "0"));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || !digits(fraction) || !digits(power) {
        return None;
    }
    s.parse().ok().filter(|x: &f64| x.is_finite())
}

// The first and the last int in a range. An empty range gives a first int
// greater than the last, which for `start..i64::MIN` takes another pair.
pub fn bounds(start: i64, end: i64, inclusive: bool) -> (i64, i64) {
    match (inclusive, end.checked_sub(1)) {
        (true, _) => (start, end),
        (false, Some(last)) => (start, last),
        (false, None) => (1, 0),
    }
}

// How many ints a range holds.
pub fn range_len(start: i64, end: i64, inclusive: bool) -> Result<i64, RuntimeErrorKind> {
    let (first, last) = bounds(start, end, inclusive);
    if first > last {
        return Ok(0);
    }
    let len = i128::from(last) - i128::from(first) + 1;
    i64::try_from(len).map_err(|_| RuntimeErrorKind::IntegerOverflow)
}

// A slice by a range of indexes, as `value[start..end]` takes. The end of
// `a..=i64::MAX` is past any string or array.
pub fn slice_by(
    value: Value,
    start: i64,
    end: i64,
    inclusive: bool,
) -> Result<Value, RuntimeErrorKind> {
    let end = if inclusive {
        end.saturating_add(1)
    } else {
        end
    };
    slice(value, Some(start), Some(end))
}

// A string is sliced by bytes, but only between characters.
pub fn slice(
    value: Value,
    start: Option<i64>,
    end: Option<i64>,
) -> Result<Value, RuntimeErrorKind> {
    match value {
        Value::Str(s) => {
            let range = slice_range(start, end, s.len())?;
            let inside = [range.start, range.end]
                .into_iter()
                .find(|&i| !s.is_char_boundary(i));
            if let Some(index) = inside {
                return Err(RuntimeErrorKind::NotCharBoundary(index));
            }
            Ok(Value::str(&s[range]))
        }
        Value::Array(items) => {
            let range = slice_range(start, end, items.len())?;
            Ok(Value::Array(Rc::new(items[range].to_vec())))
        }
        other => panic!("the checker rejects slicing {other}"),
    }
}

fn slice_range(
    start: Option<i64>,
    end: Option<i64>,
    len: usize,
) -> Result<Range<usize>, RuntimeErrorKind> {
    let bound = |index: Option<i64>, missing: usize| match index {
        None => Ok(missing),
        Some(index) => usize::try_from(index)
            .ok()
            .filter(|&i| i <= len)
            .ok_or(RuntimeErrorKind::SliceOutOfBounds { index, len }),
    };
    let (start, end) = (bound(start, 0)?, bound(end, len)?);
    if start > end {
        return Err(RuntimeErrorKind::SliceOrder { start, end });
    }
    Ok(start..end)
}

fn divisor(n: i64) -> Result<i64, RuntimeErrorKind> {
    match n {
        0 => Err(RuntimeErrorKind::DivisionByZero),
        n => Ok(n),
    }
}

fn checked(result: Option<i64>) -> Result<Value, RuntimeErrorKind> {
    result
        .map(Value::Int)
        .ok_or(RuntimeErrorKind::IntegerOverflow)
}

// The map of a literal, where a later value for a key takes the place of an
// earlier one.
pub fn map(values: Vec<Value>) -> Value {
    let mut entries = BTreeMap::new();
    let mut values = values.into_iter();
    while let (Some(key), Some(value)) = (values.next(), values.next()) {
        entries.insert(key, value);
    }
    Value::Map(Rc::new(entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_messages() {
        let messages = [
            (RuntimeErrorKind::DivisionByZero, "division by zero"),
            (RuntimeErrorKind::IntegerOverflow, "integer overflow"),
            (RuntimeErrorKind::FloatOverflow, "float overflow"),
            (
                RuntimeErrorKind::NegativeSqrt,
                "square root of a negative number",
            ),
            (
                RuntimeErrorKind::Logarithm,
                "logarithm of a number that is not positive",
            ),
            (
                RuntimeErrorKind::NotSine("asin", "2.0".to_string()),
                "asin needs a number from -1 to 1, got 2.0",
            ),
            (
                RuntimeErrorKind::FractionalPower,
                "fractional power of a negative number",
            ),
            (RuntimeErrorKind::Exit(3), "exit with code 3"),
            (
                RuntimeErrorKind::BadExitCode(256),
                "exit needs a code from 0 to 255, got 256",
            ),
            (
                RuntimeErrorKind::StackOverflow,
                "stack overflow: more than 1000 nested calls",
            ),
            (
                RuntimeErrorKind::IndexOutOfBounds { index: -1, len: 3 },
                "index -1 out of bounds for length 3",
            ),
            (
                RuntimeErrorKind::SliceOutOfBounds { index: 4, len: 3 },
                "slice index 4 out of bounds for length 3",
            ),
            (
                RuntimeErrorKind::SliceOrder { start: 2, end: 1 },
                "slice starts at 2 but ends at 1",
            ),
            (
                RuntimeErrorKind::NotCharBoundary(1),
                "byte index 1 is not a char boundary",
            ),
            (
                RuntimeErrorKind::KeyNotFound("\"x\"".to_string()),
                "key not found: \"x\"",
            ),
            (
                RuntimeErrorKind::Output(io::ErrorKind::BrokenPipe),
                "cannot write output: broken pipe",
            ),
            (
                RuntimeErrorKind::Input(io::ErrorKind::InvalidData),
                "cannot read input: invalid data",
            ),
        ];
        for (kind, message) in messages {
            assert_eq!(kind.to_string(), message);
        }
    }
}
