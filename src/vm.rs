use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::mem;
use std::path::Path;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::ast::{ARRAY, BinaryOp, MAP};
use crate::chunk::{Bytecode, Function, Op, Step, indexes};
use crate::runtime::{
    MAX_CALL_DEPTH, RuntimeError, RuntimeErrorKind, abs, binary, bounds, int_binary, map, math,
    parse_float, pow, range_len, slice, slice_by, sqrt, truncate, unary,
};
use crate::value::{Closure, Enum, EnumDef, Key, Place, Struct, Value, inner};

// Reads a line into the string, with its line break, as `BufRead::read_line`
// does. The REPL reads its own lines between those of the program, so the
// input of the VM cannot keep stdin locked.
type ReadLine = Box<dyn FnMut(&mut String) -> io::Result<usize>>;

const BALANCED: &str = "the compiler keeps the stack balanced";

pub struct Vm<W: Write> {
    out: W,
    errors: Box<dyn Write>,
    input: ReadLine,
    args: Rc<Vec<Value>>,
    start: Instant,
    stack: Vec<Value>,
    locals: Vec<Value>,
    frames: Vec<Frame>,
    functions: Vec<Rc<Function>>,
    constants: Vec<Value>,
    // The places in `functions` of those in `impl` blocks and traits, by the
    // names of the type or the trait and the function.
    methods: HashMap<String, HashMap<String, usize>>,
}

struct Frame {
    function: Rc<Function>,
    ip: usize,
    locals: usize,
    stack: usize,
    // The place of the closure that a call of a `fn mut` changes, with the
    // number of its copies, which are the first locals of the call.
    keep: Option<(Place, usize)>,
}

impl<W: Write> Vm<W> {
    pub fn new(out: W) -> Self {
        Self {
            out,
            errors: Box::new(io::stderr()),
            input: Box::new(|_| Ok(0)),
            args: Rc::new(Vec::new()),
            start: Instant::now(),
            stack: Vec::new(),
            locals: Vec::new(),
            frames: Vec::new(),
            functions: Vec::new(),
            constants: Vec::new(),
            methods: HashMap::new(),
        }
    }

    // Without an input, the program finds its end at once.
    pub fn input(
        mut self,
        read_line: impl FnMut(&mut String) -> io::Result<usize> + 'static,
    ) -> Self {
        self.input = Box::new(read_line);
        self
    }

    pub fn args(mut self, args: &[String]) -> Self {
        let args = args.iter().map(|arg| Value::str(arg.as_str()));
        self.args = Rc::new(args.collect());
        self
    }

    pub fn run(&mut self, bytecode: &Bytecode) -> Result<Value, RuntimeError> {
        let locals = self.locals.len();
        let functions = self.functions.len();
        let constants = self.constants.len();
        for function in &bytecode.functions {
            if let Some((ty, name)) = function.name.split_once("::") {
                let methods = self.methods.entry(ty.to_string()).or_default();
                methods.insert(name.to_string(), self.functions.len());
            }
            self.functions.push(Rc::clone(function));
        }
        let mut result = self.execute(&bytecode.main);
        if let Err(error) = &mut result {
            // The program sees where it called the library, not what failed
            // there.
            if error.pos.in_library() {
                let calls = self.frames.iter().rev();
                let mut calls = calls.map(|f| f.function.chunk.positions[f.ip - 1]);
                error.pos = calls.find(|pos| !pos.in_library()).unwrap_or(error.pos);
            }
            self.stack.clear();
            self.frames.clear();
            self.locals.truncate(locals);
            self.functions.truncate(functions);
            self.constants.truncate(constants);
            for methods in self.methods.values_mut() {
                methods.retain(|_, index| *index < functions);
            }
        }
        result
    }

    fn execute(&mut self, main: &Rc<Function>) -> Result<Value, RuntimeError> {
        let mut frame = Frame {
            function: Rc::clone(main),
            ip: 0,
            locals: 0,
            stack: 0,
            keep: None,
        };
        while let Some(op) = frame.function.chunk.code.get(frame.ip) {
            let ip = frame.ip;
            let at = |kind: RuntimeErrorKind| kind.at(frame.function.chunk.positions[ip]);
            frame.ip += 1;
            match op {
                &Op::Int(n) => self.stack.push(Value::Int(n)),
                &Op::Float(x) => self.stack.push(Value::Float(x)),
                &Op::Bool(b) => self.stack.push(Value::Bool(b)),
                Op::Str(s) => self.stack.push(Value::Str(Rc::clone(s))),
                &Op::Char(c) => self.stack.push(Value::Char(c)),
                Op::Unit => self.stack.push(Value::Unit),
                Op::Pop => {
                    self.pop();
                }
                Op::DefineLocal => {
                    let value = self.pop();
                    self.locals.push(value);
                }
                &Op::GetLocal(slot) => self.stack.push(self.locals[frame.locals + slot].clone()),
                &Op::GetField { slot, field } => {
                    let value = match &self.locals[frame.locals + slot] {
                        Value::Ref(place) => self.read(place).map_err(at)?,
                        value => value,
                    };
                    let field = value.field(field).clone();
                    self.stack.push(field);
                }
                Op::GetItem {
                    slot,
                    before,
                    fields,
                } => {
                    let (before, after) = fields.split_at(*before);
                    let mut value = match &self.locals[frame.locals + slot] {
                        Value::Ref(place) => read_in(&self.locals, place).map_err(at)?,
                        value => value,
                    };
                    for &field in before {
                        value = value.field(field);
                    }
                    let index = self.stack.last_mut().expect(BALANCED);
                    value = item(value, index).map_err(at)?;
                    for &field in after {
                        value = value.field(field);
                    }
                    *index = value.clone();
                }
                &Op::SetLocal(slot) => self.locals[frame.locals + slot] = self.pop(),
                &Op::DropLocals(count) => self.locals.truncate(self.locals.len() - count),
                Op::DefineConstant => {
                    let value = self.pop();
                    self.constants.push(value);
                }
                &Op::GetConstant(place) => self.stack.push(self.constants[place].clone()),
                Op::Unary(op) => {
                    let value = self.pop();
                    self.stack.push(unary(op, value).map_err(at)?);
                }
                Op::Binary(op) => {
                    if let [.., left, Value::Int(r)] = &mut self.stack[..]
                        && let Value::Int(l) = left
                    {
                        *left = int_binary(op, *l, *r).map_err(at)?;
                        self.stack.pop();
                        continue;
                    }
                    let r = self.pop();
                    let l = self.pop();
                    self.stack.push(binary(op, l, r).map_err(at)?);
                }
                &Op::Jump(target) => frame.ip = target,
                &Op::Try { ok, target } => {
                    let Some(Value::Enum(value)) = self.stack.last() else {
                        panic!("the checker only lets ? take an Option or a Result");
                    };
                    if value.variant == ok {
                        let value = Rc::clone(value);
                        self.pop();
                        let [inner] = &value.fields[..] else {
                            panic!("Some and Ok hold one value");
                        };
                        self.stack.push(inner.clone());
                        frame.ip = target;
                    }
                }
                &Op::JumpIfFalse(target) => {
                    if !self.pop().as_bool() {
                        frame.ip = target;
                    }
                }
                &Op::NextInt { counter, target } => {
                    let [n, last] = &mut self.locals[frame.locals + counter..][..2] else {
                        unreachable!("the slice has two locals");
                    };
                    let item = n.as_int();
                    if item > last.as_int() {
                        frame.ip = target;
                        continue;
                    }
                    match item.checked_add(1) {
                        Some(next) => *n = Value::Int(next),
                        // No int is greater, so the range has to end below.
                        None => *last = Value::Int(i64::MIN),
                    }
                    self.locals.push(Value::Int(item));
                }
                &Op::NextItem { items, target } => {
                    let [Value::Array(items), Value::Int(count)] =
                        &mut self.locals[frame.locals + items..][..2]
                    else {
                        panic!("the compiler keeps an array and a count for a loop");
                    };
                    let Some(item) = items.get(*count as usize).cloned() else {
                        frame.ip = target;
                        continue;
                    };
                    *count += 1;
                    self.locals.push(item);
                }
                &Op::Function(index) => {
                    let function = Rc::clone(&self.functions[index]);
                    self.stack.push(Value::Function(function));
                }
                Op::Closure { function, captures } => {
                    let captures = self.stack.split_off(self.stack.len() - captures);
                    let function = Rc::clone(function);
                    let closure = Closure { function, captures };
                    self.stack.push(Value::Closure(Rc::new(closure)));
                }
                Op::FindMethod { of, name, argc } => {
                    let args = self.stack.len() - argc;
                    let mut receiver = self.stack[args].clone();
                    if let Value::Ref(place) = &receiver {
                        receiver = self.read(place).map_err(at)?.clone();
                    }
                    let ty = match &receiver {
                        Value::Struct(value) => &value.def.name,
                        Value::Enum(value) => &value.def.name,
                        // As in `Type::impl_name`.
                        Value::Int(_) => "int",
                        Value::Float(_) => "float",
                        Value::Bool(_) => "bool",
                        Value::Str(_) => "str",
                        Value::Char(_) => "char",
                        Value::Range { .. } => "Range",
                        Value::Array(_) => ARRAY,
                        Value::Map(_) => MAP,
                        _ => panic!("the checker lets no other type have traits"),
                    };
                    let own = self.methods.get(ty).and_then(|m| m.get(&**name));
                    let index = *own.unwrap_or_else(|| &self.methods[&**of][&**name]);
                    let function = Rc::clone(&self.functions[index]);
                    self.stack[args - 1] = Value::Function(function);
                }
                &Op::Call(argc) => {
                    let args = self.stack.len() - argc;
                    let mut place = None;
                    if let Value::Ref(callee) = &self.stack[args - 1] {
                        let callee = callee.clone();
                        self.stack[args - 1] = self.place(&callee).map_err(at)?.clone();
                        place = Some(callee);
                    }
                    if self.frames.len() == MAX_CALL_DEPTH {
                        return Err(at(RuntimeErrorKind::StackOverflow));
                    }
                    let locals = self.locals.len();
                    let mut keep = None;
                    let function = match mem::replace(&mut self.stack[args - 1], Value::Unit) {
                        Value::Function(function) => function,
                        Value::Closure(closure) => {
                            self.locals.extend(closure.captures.iter().cloned());
                            keep = place.map(|place| (place, closure.captures.len()));
                            Rc::clone(&closure.function)
                        }
                        _ => panic!("the checker only lets functions be called"),
                    };
                    for arg in &mut self.stack[args..] {
                        self.locals.push(mem::replace(arg, Value::Unit));
                    }
                    self.stack.truncate(args - 1);
                    let callee = Frame {
                        function,
                        ip: 0,
                        locals,
                        stack: self.stack.len(),
                        keep,
                    };
                    self.frames.push(mem::replace(&mut frame, callee));
                }
                Op::Return => {
                    let value = self.pop();
                    self.stack.truncate(frame.stack);
                    if let Some((place, count)) = &frame.keep {
                        self.locals.truncate(frame.locals + count);
                        let copies = self.locals.split_off(frame.locals);
                        if let Value::Closure(closure) = self.place(place).map_err(at)? {
                            Rc::make_mut(closure).captures = copies;
                        }
                    }
                    self.locals.truncate(frame.locals);
                    frame = self.frames.pop().expect("main never returns");
                    self.stack.push(value);
                }
                Op::Print => {
                    let value = self.pop();
                    writeln!(self.out, "{value}")
                        .map_err(|e| at(RuntimeErrorKind::Output(e.kind())))?;
                    self.stack.push(Value::Unit);
                }
                Op::Eprint => {
                    // In one write, as nothing buffers this stream.
                    let line = format!("{}\n", self.pop());
                    (self.errors.write_all(line.as_bytes()))
                        .map_err(|e| at(RuntimeErrorKind::Output(e.kind())))?;
                    self.stack.push(Value::Unit);
                }
                Op::ReadLine(option) => {
                    let mut line = String::new();
                    let read = (self.input)(&mut line);
                    let read = read.map_err(|e| at(RuntimeErrorKind::Input(e.kind())))?;
                    let line = (read > 0).then(|| {
                        let line = line.strip_suffix('\n').unwrap_or(&line);
                        let line = line.strip_suffix('\r').unwrap_or(line);
                        Value::str(line)
                    });
                    self.stack.push(option_value(option, line));
                }
                Op::Panic => {
                    let message = self.pop().to_string();
                    return Err(at(RuntimeErrorKind::Panic(message)));
                }
                Op::Exit => {
                    let code = self.pop().as_int();
                    return Err(at(match u8::try_from(code) {
                        Ok(code) => RuntimeErrorKind::Exit(code),
                        Err(_) => RuntimeErrorKind::BadExitCode(code),
                    }));
                }
                Op::Assert(None) => {
                    if !self.pop().as_bool() {
                        return Err(at(RuntimeErrorKind::Assertion(None)));
                    }
                    self.stack.push(Value::Unit);
                }
                Op::Assert(Some(op)) => {
                    let r = self.pop();
                    let l = self.pop();
                    let holds = binary(op, l.clone(), r.clone()).map_err(at)?;
                    if !holds.as_bool() {
                        let sign = op.comparison().expect("the compiler gives a comparison");
                        let sides = format!("{} {sign} {}", inner(&l), inner(&r));
                        return Err(at(RuntimeErrorKind::Assertion(Some(sides))));
                    }
                    self.stack.push(Value::Unit);
                }
                Op::ReadFile(result) => {
                    let path = self.pop().to_string();
                    let text = fs::read_to_string(&path)
                        .map(Value::str)
                        .map_err(|e| format!("cannot read '{path}': {e}"));
                    self.stack.push(result_value(result, text));
                }
                Op::WriteFile(result) => {
                    let text = self.pop().to_string();
                    let path = self.pop().to_string();
                    let written = fs::write(&path, text)
                        .map(|()| Value::Unit)
                        .map_err(|e| format!("cannot write '{path}': {e}"));
                    self.stack.push(result_value(result, written));
                }
                Op::AppendFile(result) => {
                    let text = self.pop().to_string();
                    let path = self.pop().to_string();
                    let file = OpenOptions::new().append(true).create(true).open(&path);
                    let written = file
                        .and_then(|mut file| file.write_all(text.as_bytes()))
                        .map(|()| Value::Unit)
                        .map_err(|e| format!("cannot write '{path}': {e}"));
                    self.stack.push(result_value(result, written));
                }
                Op::ListDir(result) => {
                    let path = self.pop().to_string();
                    let names = names_in(&path)
                        .map(|names| {
                            let names = names.into_iter().map(Value::str);
                            Value::Array(Rc::new(names.collect()))
                        })
                        .map_err(|e| format!("cannot list '{path}': {e}"));
                    self.stack.push(result_value(result, names));
                }
                Op::MakeDir(result) => {
                    let path = self.pop().to_string();
                    let made = fs::create_dir_all(&path)
                        .map(|()| Value::Unit)
                        .map_err(|e| format!("cannot make '{path}': {e}"));
                    self.stack.push(result_value(result, made));
                }
                Op::RemoveFile(result) => {
                    let path = self.pop().to_string();
                    let removed = fs::remove_file(&path)
                        .map(|()| Value::Unit)
                        .map_err(|e| format!("cannot remove '{path}': {e}"));
                    self.stack.push(result_value(result, removed));
                }
                Op::RemoveDir(result) => {
                    let path = self.pop().to_string();
                    let removed = fs::remove_dir(&path)
                        .map(|()| Value::Unit)
                        .map_err(|e| format!("cannot remove '{path}': {e}"));
                    self.stack.push(result_value(result, removed));
                }
                Op::Rename(result) => {
                    let to = self.pop().to_string();
                    let from = self.pop().to_string();
                    let renamed = fs::rename(&from, &to)
                        .map(|()| Value::Unit)
                        .map_err(|e| format!("cannot rename '{from}' to '{to}': {e}"));
                    self.stack.push(result_value(result, renamed));
                }
                Op::Exists => {
                    let path = self.pop().to_string();
                    self.stack.push(Value::Bool(Path::new(&path).exists()));
                }
                Op::IsDir => {
                    let path = self.pop().to_string();
                    self.stack.push(Value::Bool(Path::new(&path).is_dir()));
                }
                Op::RandomSeed => {
                    // The only source of random numbers in the standard library:
                    // each `RandomState` hashes the same value differently.
                    let seed = RandomState::new().hash_one(0);
                    self.stack.push(Value::Int(seed as i64));
                }
                Op::Now => {
                    let seconds = match SystemTime::now().duration_since(SystemTime::UNIX_EPOCH) {
                        Ok(after) => after.as_secs() as i64,
                        // The clock of the system is set to a time before 1970.
                        Err(e) => -(e.duration().as_secs() as i64),
                    };
                    self.stack.push(Value::Int(seconds));
                }
                Op::Clock => {
                    let seconds = self.start.elapsed().as_secs_f64();
                    self.stack.push(Value::Float(seconds));
                }
                Op::Sleep => {
                    let Value::Float(seconds) = self.pop() else {
                        panic!("the checker only lets sleep take a float");
                    };
                    if seconds > 0.0 {
                        // Only a time that is too long for a `Duration` fails.
                        let time = Duration::try_from_secs_f64(seconds);
                        thread::sleep(time.unwrap_or(Duration::MAX));
                    }
                    self.stack.push(Value::Unit);
                }
                Op::Args => self.stack.push(Value::Array(Rc::clone(&self.args))),
                Op::Len => {
                    let len = match self.pop() {
                        Value::Str(s) => s.len() as i64,
                        Value::Array(items) => items.len() as i64,
                        Value::Map(entries) => entries.len() as i64,
                        Value::Range {
                            start,
                            end,
                            inclusive,
                        } => range_len(start, end, inclusive).map_err(at)?,
                        other => panic!("the checker rejects len of {other}"),
                    };
                    self.stack.push(Value::Int(len));
                }
                Op::Bytes => {
                    let Value::Str(s) = self.pop() else {
                        panic!("the checker only lets bytes take a string");
                    };
                    let bytes = s.bytes().map(|b| Value::Int(i64::from(b))).collect();
                    self.stack.push(Value::Array(Rc::new(bytes)));
                }
                Op::Chars => {
                    let Value::Str(s) = self.pop() else {
                        panic!("the checker only lets chars take a string");
                    };
                    let chars = s.chars().map(Value::Char).collect();
                    self.stack.push(Value::Array(Rc::new(chars)));
                }
                Op::IsDigit | Op::IsAlpha | Op::IsSpace | Op::ToInt => {
                    let Value::Char(c) = self.pop() else {
                        panic!("the checker only lets {op:?} take a char");
                    };
                    self.stack.push(match op {
                        Op::IsDigit => Value::Bool(c.is_ascii_digit()),
                        Op::IsAlpha => Value::Bool(c.is_alphabetic()),
                        Op::IsSpace => Value::Bool(c.is_whitespace()),
                        _ => Value::Int(i64::from(u32::from(c))),
                    });
                }
                Op::ToChar(option) => {
                    let Value::Int(n) = self.pop() else {
                        panic!("the checker only lets to_char take an int");
                    };
                    let c = u32::try_from(n).ok().and_then(char::from_u32);
                    self.stack.push(option_value(option, c.map(Value::Char)));
                }
                &Op::Range(inclusive) => {
                    let end = self.pop().as_int();
                    let start = self.pop().as_int();
                    self.stack.push(Value::Range {
                        start,
                        end,
                        inclusive,
                    });
                }
                Op::Bounds => {
                    let (start, end, inclusive) = self.pop().as_range();
                    let (first, last) = bounds(start, end, inclusive);
                    self.stack.push(Value::Int(last));
                    self.stack.push(Value::Int(first));
                }
                Op::Contains => {
                    let found = match (self.pop(), self.pop()) {
                        (Value::Str(part), Value::Str(s)) => s.contains(&*part),
                        (value, Value::Array(items)) => items.contains(&value),
                        (key, Value::Map(entries)) => entries.contains_key(&key),
                        (Value::Int(n), range) => {
                            let (start, end, inclusive) = range.as_range();
                            let below = if inclusive { n <= end } else { n < end };
                            start <= n && below
                        }
                        (_, other) => panic!("the checker rejects contains on {other}"),
                    };
                    self.stack.push(Value::Bool(found));
                }
                Op::ToStr => {
                    let value = self.pop();
                    if !matches!(
                        value,
                        Value::Int(_) | Value::Float(_) | Value::Char(_) | Value::Bool(_)
                    ) {
                        panic!("the checker only lets to_str take a number, a char or a bool");
                    }
                    self.stack.push(Value::str(value.to_string()));
                }
                Op::ParseInt(option) => {
                    let Value::Str(s) = self.pop() else {
                        panic!("the checker only lets to_int take a string");
                    };
                    let n = s.parse().ok().map(Value::Int);
                    self.stack.push(option_value(option, n));
                }
                Op::ParseIntIn(option) => {
                    let base = self.pop().as_int();
                    let Value::Str(s) = self.pop() else {
                        panic!("the checker only lets to_int take a string");
                    };
                    if !(2..=36).contains(&base) {
                        return Err(at(RuntimeErrorKind::BadBase(base)));
                    }
                    let n = i64::from_str_radix(&s, base as u32).ok();
                    self.stack.push(option_value(option, n.map(Value::Int)));
                }
                Op::ToFloat => {
                    let n = self.pop().as_int();
                    self.stack.push(Value::Float(n as f64));
                }
                Op::Truncate => {
                    let Value::Float(x) = self.pop() else {
                        panic!("the checker only lets Truncate take a float");
                    };
                    self.stack.push(truncate(x).map_err(at)?);
                }
                Op::Floor | Op::Ceil | Op::Round | Op::Sqrt => {
                    let Value::Float(x) = self.pop() else {
                        panic!("the checker only lets {op:?} take a float");
                    };
                    let result = match op {
                        Op::Floor => x.floor(),
                        Op::Ceil => x.ceil(),
                        Op::Round => x.round(),
                        _ => sqrt(x).map_err(at)?,
                    };
                    self.stack.push(Value::Float(result));
                }
                &Op::Math(function) => {
                    let Value::Float(x) = self.pop() else {
                        panic!("the checker only lets {op:?} take a float");
                    };
                    let result = math(function, x).map_err(at)?;
                    self.stack.push(Value::Float(result));
                }
                Op::Atan2 | Op::Pow => {
                    let (Value::Float(second), Value::Float(first)) = (self.pop(), self.pop())
                    else {
                        panic!("the checker only lets {op:?} take floats");
                    };
                    let result = match op {
                        Op::Atan2 => first.atan2(second),
                        _ => pow(first, second).map_err(at)?,
                    };
                    self.stack.push(Value::Float(result));
                }
                Op::Abs => {
                    let value = self.pop();
                    self.stack.push(abs(value).map_err(at)?);
                }
                Op::ParseFloat(option) => {
                    let Value::Str(s) = self.pop() else {
                        panic!("the checker only lets to_float take a string");
                    };
                    let x = parse_float(&s).map(Value::Float);
                    self.stack.push(option_value(option, x));
                }
                Op::Trim => {
                    let Value::Str(s) = self.pop() else {
                        panic!("the checker only lets trim take a string");
                    };
                    self.stack.push(Value::str(s.trim()));
                }
                Op::ToUpper => {
                    let value = match self.pop() {
                        Value::Str(s) => Value::str(s.to_uppercase()),
                        Value::Char(c) => Value::Char(only(c.to_uppercase()).unwrap_or(c)),
                        _ => panic!("the checker only lets to_upper take a string or a char"),
                    };
                    self.stack.push(value);
                }
                Op::ToLower => {
                    let value = match self.pop() {
                        Value::Str(s) => Value::str(s.to_lowercase()),
                        Value::Char(c) => Value::Char(only(c.to_lowercase()).unwrap_or(c)),
                        _ => panic!("the checker only lets to_lower take a string or a char"),
                    };
                    self.stack.push(value);
                }
                Op::Join => {
                    let (Value::Str(separator), Value::Array(items)) = (self.pop(), self.pop())
                    else {
                        panic!("the checker only lets join take an array of strings");
                    };
                    let parts: Vec<&str> = (items.iter())
                        .map(|item| match item {
                            Value::Str(s) => s.as_str(),
                            other => panic!("the checker only lets join take strings, not {other}"),
                        })
                        .collect();
                    self.stack.push(Value::str(parts.join(&separator)));
                }
                Op::Split => {
                    let (Value::Str(separator), Value::Str(s)) = (self.pop(), self.pop()) else {
                        panic!("the checker only lets split take strings");
                    };
                    let parts = s.split(&*separator).map(Value::str);
                    self.stack.push(Value::Array(Rc::new(parts.collect())));
                }
                &Op::Format(count) => {
                    let parts = self.stack.split_off(self.stack.len() - count);
                    let s: String = parts.iter().map(ToString::to_string).collect();
                    self.stack.push(Value::str(s));
                }
                &Op::Write(format) => {
                    let text = self.pop().formatted(format);
                    self.stack.push(Value::str(text));
                }
                &Op::Array(count) => {
                    let items = self.stack.split_off(self.stack.len() - count);
                    self.stack.push(Value::Array(Rc::new(items)));
                }
                &Op::Map(count) => {
                    let values = self.stack.split_off(self.stack.len() - 2 * count);
                    self.stack.push(map(values));
                }
                Op::Get(option) => {
                    let key = self.pop();
                    let value = match (self.pop(), &key) {
                        (Value::Array(items), &Value::Int(i)) => {
                            usize::try_from(i).ok().and_then(|i| items.get(i).cloned())
                        }
                        (Value::Map(entries), key) => entries.get(key).cloned(),
                        _ => panic!("the checker only lets get take an array or a map"),
                    };
                    self.stack.push(option_value(option, value));
                }
                Op::Keys | Op::Values | Op::Entries => {
                    let Value::Map(entries) = self.pop() else {
                        panic!("the checker only lets {op:?} take a map");
                    };
                    let items = entries.iter().map(|(key, value)| match op {
                        Op::Keys => key.clone(),
                        Op::Values => value.clone(),
                        _ => Value::Tuple(Rc::new(vec![key.clone(), value.clone()])),
                    });
                    self.stack.push(Value::Array(Rc::new(items.collect())));
                }
                &Op::Tuple(count) => {
                    let items = self.stack.split_off(self.stack.len() - count);
                    self.stack.push(Value::Tuple(Rc::new(items)));
                }
                Op::Struct { def, fields } => {
                    let fields = self.fields(fields);
                    let def = Rc::clone(def);
                    let value = Struct { def, fields };
                    self.stack.push(Value::Struct(Rc::new(value)));
                }
                Op::StructUpdate(fields) => {
                    let Value::Struct(mut base) = self.pop() else {
                        panic!("the checker only lets a struct give the other fields");
                    };
                    let values = self.stack.split_off(self.stack.len() - fields.len());
                    let updated = Rc::make_mut(&mut base);
                    for (value, &place) in values.into_iter().zip(fields) {
                        updated.fields[place] = value;
                    }
                    self.stack.push(Value::Struct(base));
                }
                Op::Enum {
                    def,
                    variant,
                    fields,
                } => {
                    let fields = self.fields(fields);
                    let value = Enum {
                        def: Rc::clone(def),
                        variant: *variant,
                        fields,
                    };
                    self.stack.push(Value::Enum(Rc::new(value)));
                }
                Op::Index => {
                    let index = self.pop();
                    let value = self.stack.last_mut().expect(BALANCED);
                    *value = item(value, &index).map_err(at)?.clone();
                }
                Op::SliceBy => {
                    let (start, end, inclusive) = self.pop().as_range();
                    let value = self.pop();
                    let slice = slice_by(value, start, end, inclusive).map_err(at)?;
                    self.stack.push(slice);
                }
                &Op::Field(place) => {
                    let field = self.pop().field(place).clone();
                    self.stack.push(field);
                }
                &Op::IsVariant(variant) => {
                    let Value::Enum(value) = self.pop() else {
                        panic!("the checker only lets enums be matched against variants");
                    };
                    self.stack.push(Value::Bool(value.variant == variant));
                }
                Op::Slice { start, end } => {
                    let end = end.then(|| self.pop().as_int());
                    let start = start.then(|| self.pop().as_int());
                    let value = self.pop();
                    self.stack.push(slice(value, start, end).map_err(at)?);
                }
                Op::SetPlace { slot, path } => {
                    self.set(frame.locals + slot, path).map_err(at)?;
                }
                Op::Append { slot, path } => {
                    self.append(frame.locals + slot, path).map_err(at)?;
                }
                Op::Push { slot, path } => {
                    let value = self.pop();
                    let place = self.resolve(frame.locals + slot, path);
                    match (self.place(&place).map_err(at)?, value) {
                        (Value::Array(items), value) => Rc::make_mut(items).push(value),
                        (Value::Str(s), Value::Char(c)) => Rc::make_mut(s).push(c),
                        _ => panic!("the checker only lets push change an array or a string"),
                    }
                    self.stack.push(Value::Unit);
                }
                Op::ArrayPop { slot, path, option } => {
                    let place = self.resolve(frame.locals + slot, path);
                    let Value::Array(items) = self.place(&place).map_err(at)? else {
                        panic!("the checker only lets pop change an array");
                    };
                    let item = Rc::make_mut(items).pop();
                    self.stack.push(option_value(option, item));
                }
                Op::Insert { slot, path, option } => {
                    let value = self.pop();
                    let key = self.pop();
                    let place = self.resolve(frame.locals + slot, path);
                    let Value::Map(entries) = self.place(&place).map_err(at)? else {
                        panic!("the checker only lets insert change a map");
                    };
                    let old = Rc::make_mut(entries).insert(key, value);
                    self.stack.push(option_value(option, old));
                }
                Op::Remove { slot, path, option } => {
                    let key = self.pop();
                    let place = self.resolve(frame.locals + slot, path);
                    let Value::Map(entries) = self.place(&place).map_err(at)? else {
                        panic!("the checker only lets remove change a map");
                    };
                    // A missing key does not need a copy of a shared map.
                    let old = if entries.contains_key(&key) {
                        Rc::make_mut(entries).remove(&key)
                    } else {
                        None
                    };
                    self.stack.push(option_value(option, old));
                }
                Op::Sort { slot, path } | Op::Reverse { slot, path } => {
                    let sort = matches!(op, Op::Sort { .. });
                    let place = self.resolve(frame.locals + slot, path);
                    let Value::Array(items) = self.place(&place).map_err(at)? else {
                        panic!("the checker only lets sort and reverse change an array");
                    };
                    let items = Rc::make_mut(items);
                    if sort {
                        items.sort();
                    } else {
                        items.reverse();
                    }
                    self.stack.push(Value::Unit);
                }
                Op::Ref { slot, path } => {
                    let place = self.resolve(frame.locals + slot, path);
                    self.read(&place).map_err(at)?;
                    self.stack.push(Value::Ref(place));
                }
                Op::Load => {
                    let Value::Ref(place) = self.pop() else {
                        panic!("the compiler only loads through a reference");
                    };
                    let value = self.read(&place).map_err(at)?.clone();
                    self.stack.push(value);
                }
            }
        }
        Ok(self.stack.pop().unwrap_or(Value::Unit))
    }

    // Assigns to the place that `path` leads to from the local in `slot`, taking
    // the indexes and keys and the value below them off the stack.
    fn set(&mut self, slot: usize, path: &[Step]) -> Result<(), RuntimeErrorKind> {
        let first = self.stack.len() - indexes(path);
        if let Some(old) = place_at(&mut self.locals, slot, path, &self.stack[first..]) {
            *old = mem::replace(&mut self.stack[first - 1], Value::Unit);
            self.stack.truncate(first - 1);
            return Ok(());
        }
        let place = self.resolve(slot, path);
        let value = self.pop();
        self.store(place, value)
    }

    // Adds to the string in a place. The place lets go of the string first, as
    // `binary` copies one that is held twice.
    fn append(&mut self, slot: usize, path: &[Step]) -> Result<(), RuntimeErrorKind> {
        let first = self.stack.len() - indexes(path);
        if let Some(old) = place_at(&mut self.locals, slot, path, &self.stack[first..]) {
            *old = Value::Unit;
            self.stack.truncate(first);
            let added = self.stack.pop().expect(BALANCED);
            let text = self.stack.pop().expect(BALANCED);
            *old = binary(&BinaryOp::Add, text, added)?;
            return Ok(());
        }
        let place = self.resolve(slot, path);
        let added = self.pop();
        let text = self.pop();
        if let Ok(old) = self.place(&place) {
            *old = Value::Unit;
        }
        self.store(place, binary(&BinaryOp::Add, text, added)?)
    }

    // A key of a map that is missing is put in.
    fn store(&mut self, mut place: Place, value: Value) -> Result<(), RuntimeErrorKind> {
        if let Some(Key::Entry(_)) = place.keys().last() {
            let Some(Key::Entry(key)) = place.pop() else {
                unreachable!("matched above");
            };
            let Value::Map(entries) = self.place(&place)? else {
                panic!("the checker only lets maps be indexed by a key");
            };
            Rc::make_mut(entries).insert(key, value);
        } else {
            *self.place(&place)? = value;
        }
        Ok(())
    }

    // The place that `path` leads to from the local in `slot`, taking the
    // indexes and keys off the stack. A reference on the way, in the local or in a
    // field, leads to its own place, so that a returned reference does not lead
    // into a local of the function.
    fn resolve(&mut self, slot: usize, path: &[Step]) -> Place {
        let first = self.stack.len() - indexes(path);
        let mut place = Place::local(slot);
        let mut value = Some(&self.locals[slot]);
        if let Some(Value::Ref(target)) = value {
            place = target.clone();
            value = self.peek(target);
        }
        let mut indexes = self.stack[first..].iter();
        for step in path {
            let key = match step {
                Step::Index => Key::Index(indexes.next().expect("counted above").as_int()),
                Step::Key => Key::Entry(indexes.next().expect("counted above").clone()),
                Step::Field(field) => Key::Field(*field),
            };
            value = value.and_then(|value| value_in(value, &key));
            if let Some(Value::Ref(target)) = value {
                place = target.clone();
                value = self.peek(target);
            } else {
                place.push(key);
            }
        }
        self.stack.truncate(first);
        place
    }

    // The value at `place`, if it is there. A missing one is reported when
    // the place is used.
    fn peek(&self, place: &Place) -> Option<&Value> {
        place.keys().try_fold(&self.locals[place.slot], value_in)
    }

    // As `place`, but without copies of what is shared.
    fn read(&self, place: &Place) -> Result<&Value, RuntimeErrorKind> {
        read_in(&self.locals, place)
    }

    fn place(&mut self, place: &Place) -> Result<&mut Value, RuntimeErrorKind> {
        place_in(&mut self.locals, place)
    }

    fn pop(&mut self) -> Value {
        self.stack.pop().expect(BALANCED)
    }

    // Takes the values of fields in the order of a literal, where `places`
    // gives the place of each one in the struct or the variant.
    fn fields(&mut self, places: &[usize]) -> Vec<Value> {
        let values = self.stack.split_off(self.stack.len() - places.len());
        let mut fields = vec![Value::Unit; places.len()];
        for (value, &place) in values.into_iter().zip(places) {
            fields[place] = value;
        }
        fields
    }
}

fn read_in<'a>(locals: &'a [Value], place: &Place) -> Result<&'a Value, RuntimeErrorKind> {
    let mut value = &locals[place.slot];
    for key in place.keys() {
        value = value_in(value, key).ok_or_else(|| missing(value, key))?;
    }
    Ok(value)
}

// The item of an array at `index`, or the value of a map for that key.
fn item<'a>(value: &'a Value, index: &Value) -> Result<&'a Value, RuntimeErrorKind> {
    match value {
        Value::Map(entries) => {
            (entries.get(index)).ok_or_else(|| RuntimeErrorKind::KeyNotFound(inner(index)))
        }
        Value::Array(items) => {
            let index = index.as_int();
            let item = usize::try_from(index).ok().and_then(|i| items.get(i));
            let len = items.len();
            item.ok_or(RuntimeErrorKind::IndexOutOfBounds { index, len })
        }
        _ => panic!("the checker only lets arrays and maps be indexed"),
    }
}

// The value that `key` leads to in `value`, if it is there.
fn value_in<'a>(value: &'a Value, key: &Key) -> Option<&'a Value> {
    match (value, key) {
        (Value::Array(items), Key::Index(index)) => items.get(usize::try_from(*index).ok()?),
        (Value::Map(entries), Key::Entry(key)) => entries.get(key),
        (Value::Struct(value), Key::Field(field)) => Some(&value.fields[*field]),
        (Value::Tuple(items), Key::Field(field)) => Some(&items[*field]),
        _ => None,
    }
}

// The error for a `key` that leads to nothing in `value`.
fn missing(value: &Value, key: &Key) -> RuntimeErrorKind {
    match (value, key) {
        (Value::Array(items), &Key::Index(index)) => RuntimeErrorKind::IndexOutOfBounds {
            index,
            len: items.len(),
        },
        (Value::Map(_), Key::Entry(key)) => RuntimeErrorKind::KeyNotFound(inner(key)),
        _ => panic!("the checker only lets arrays, maps, structs and tuples have places inside"),
    }
}

// Copies every array, map and struct on the way that another value still
// shares, so a change through the result is not seen through that value.
// Each index is checked again, though no call can pass a `&mut` to an
// array together with a reference into it.
fn place_in<'a>(locals: &'a mut [Value], place: &Place) -> Result<&'a mut Value, RuntimeErrorKind> {
    let mut value = &mut locals[place.slot];
    for key in place.keys() {
        value = match *key {
            Key::Entry(ref key) => {
                let Value::Map(entries) = value else {
                    panic!("the checker only lets maps be indexed by a key");
                };
                let value = Rc::make_mut(entries).get_mut(key);
                value.ok_or_else(|| RuntimeErrorKind::KeyNotFound(inner(key)))?
            }
            Key::Index(index) => {
                let Value::Array(items) = value else {
                    panic!("the checker only lets arrays be indexed");
                };
                let items = Rc::make_mut(items);
                let len = items.len();
                usize::try_from(index)
                    .ok()
                    .and_then(|i| items.get_mut(i))
                    .ok_or(RuntimeErrorKind::IndexOutOfBounds { index, len })?
            }
            Key::Field(field) => match value {
                Value::Struct(value) => &mut Rc::make_mut(value).fields[field],
                Value::Tuple(items) => &mut Rc::make_mut(items)[field],
                _ => panic!("the checker only lets structs and tuples have fields"),
            },
        };
    }
    Ok(value)
}

// The value that `resolve` and `place` find, but without a `Place`, which takes
// memory for each path. Gives `None` if it is not there or the path goes through
// another reference than one in the local.
fn place_at<'a>(
    locals: &'a mut [Value],
    slot: usize,
    path: &[Step],
    indexes: &[Value],
) -> Option<&'a mut Value> {
    let start = match &locals[slot] {
        Value::Ref(place) => {
            let place = place.clone();
            place_in(locals, &place).ok()?
        }
        _ => &mut locals[slot],
    };
    step_to(start, path, indexes)
}

// The value that `path` with these indexes and keys leads to from `value`, or
// `None` if it is not there or a reference is on the way. It copies as
// `place_in` does.
fn step_to<'a>(value: &'a mut Value, path: &[Step], indexes: &[Value]) -> Option<&'a mut Value> {
    let mut value = value;
    let mut indexes = indexes.iter();
    for step in path {
        value = match (step, value) {
            (Step::Index, Value::Array(items)) => {
                let index = usize::try_from(indexes.next()?.as_int()).ok()?;
                Rc::make_mut(items).get_mut(index)?
            }
            (Step::Key, Value::Map(entries)) => Rc::make_mut(entries).get_mut(indexes.next()?)?,
            (Step::Field(field), Value::Struct(value)) => &mut Rc::make_mut(value).fields[*field],
            (Step::Field(field), Value::Tuple(items)) => &mut Rc::make_mut(items)[*field],
            _ => return None,
        };
    }
    (!matches!(value, Value::Ref(_))).then_some(value)
}

// `Some(value)`, or `None` without a value, of the `Option` that `def` is.
fn option_value(def: &Rc<EnumDef>, value: Option<Value>) -> Value {
    let (variant, fields) = match value {
        Some(value) => (1, vec![value]),
        None => (0, Vec::new()),
    };
    let value = Enum {
        def: Rc::clone(def),
        variant,
        fields,
    };
    Value::Enum(Rc::new(value))
}

// The character, if there is just one.
fn only(mut chars: impl Iterator<Item = char>) -> Option<char> {
    let first = chars.next();
    if chars.next().is_none() { first } else { None }
}

// The names of the files and folders in a folder. The system gives them in
// any order, so they are sorted for a program to do the same everywhere.
fn names_in(path: &str) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        let name = (name.into_string())
            .map_err(|name| format!("the name '{}' is not text", name.display()))?;
        names.push(name);
    }
    names.sort();
    Ok(names)
}

// `Ok` of the value, or `Err` of the message, of the `Result` that `def` is.
fn result_value(def: &Rc<EnumDef>, result: Result<Value, String>) -> Value {
    let (variant, field) = match result {
        Ok(value) => (0, value),
        Err(message) => (1, Value::str(message)),
    };
    let value = Enum {
        def: Rc::clone(def),
        variant,
        fields: vec![field],
    };
    Value::Enum(Rc::new(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;

    use crate::checker::check;
    use crate::compiler::compile;
    use crate::lexer::tokenize;
    use crate::parser::Parser;
    use crate::prelude;

    fn run(input: &str) -> (Result<Value, RuntimeError>, String) {
        run_reading(input, io::empty())
    }

    // Runs `input` with `text` as the input that it reads.
    fn run_reading(
        input: &str,
        mut text: impl BufRead + 'static,
    ) -> (Result<Value, RuntimeError>, String) {
        let program = Parser::new(tokenize(input).unwrap()).parse().unwrap();
        let mut out = Vec::new();
        let mut vm = Vm::new(&mut out).input(move |line| text.read_line(line));
        let (env, scope) = prelude::load(&mut vm);
        let checked = check(&program, &env);
        assert_eq!(checked.errors, []);
        let bytecode = compile(&program, &checked.resolved, &scope);
        let result = vm.run(&bytecode);
        (result, String::from_utf8(out).unwrap())
    }

    fn vm(input: &str) -> Result<Value, RuntimeError> {
        run(input).0
    }

    fn output(input: &str) -> String {
        run(input).1
    }

    fn error(input: &str) -> String {
        vm(input).unwrap_err().to_string()
    }

    fn session(lines: &[&str]) -> Vec<Result<Value, String>> {
        let mut vm = Vm::new(Vec::new());
        let (mut env, mut scope) = prelude::load(&mut vm);
        lines
            .iter()
            .map(|line| {
                let program = Parser::new(tokenize(line).unwrap())
                    .first_id(env.next_id())
                    .parse()
                    .unwrap();
                let checked = check(&program, &env);
                if let Some(error) = checked.errors.first() {
                    return Err(error.to_string());
                }
                let bytecode = compile(&program, &checked.resolved, &scope);
                let value = vm.run(&bytecode).map_err(|e| e.to_string())?;
                env = checked.env;
                scope = bytecode.scope;
                Ok(value)
            })
            .collect()
    }

    #[test]
    fn arithmetic() {
        assert_eq!(vm("1 + 2 * 3"), Ok(Value::Int(7)));
        assert_eq!(vm("-(4 - 10) / 2"), Ok(Value::Int(3)));
        assert_eq!(vm("10 - 3 - 2"), Ok(Value::Int(5)));
        assert_eq!(vm("-9223372036854775808"), Ok(Value::Int(i64::MIN)));
        assert_eq!(vm("-9223372036854775807 - 1"), Ok(Value::Int(i64::MIN)));
        assert_eq!(vm("7 / 2"), Ok(Value::Int(3)));
        assert_eq!(vm("--5"), Ok(Value::Int(5)));
    }

    #[test]
    fn comparisons() {
        assert_eq!(vm("1 + 1 == 2"), Ok(Value::Bool(true)));
        assert_eq!(vm("3 <= 2"), Ok(Value::Bool(false)));
        assert_eq!(vm("true != false"), Ok(Value::Bool(true)));
        assert_eq!(vm("1 < 2"), Ok(Value::Bool(true)));
        assert_eq!(vm("1 > 2"), Ok(Value::Bool(false)));
        assert_eq!(vm("2 >= 2"), Ok(Value::Bool(true)));
        assert_eq!(vm("print(1) == print(2)"), Ok(Value::Bool(true)));
    }

    #[test]
    fn logical_operators() {
        assert_eq!(vm("!true"), Ok(Value::Bool(false)));
        for (input, expected) in [
            ("true && true", true),
            ("true && false", false),
            ("false && true", false),
            ("false && false", false),
            ("true || true", true),
            ("true || false", true),
            ("false || true", true),
            ("false || false", false),
        ] {
            assert_eq!(vm(input), Ok(Value::Bool(expected)), "{input}");
        }
    }

    #[test]
    fn logical_operators_short_circuit() {
        assert_eq!(vm("false && 1 / 0 == 0"), Ok(Value::Bool(false)));
        assert_eq!(vm("true || 1 / 0 == 0"), Ok(Value::Bool(true)));
    }

    #[test]
    fn if_else() {
        assert_eq!(vm("if 1 < 2 { 10 } else { 20 }"), Ok(Value::Int(10)));
        assert_eq!(vm("if 1 > 2 { 10 } else { 20 }"), Ok(Value::Int(20)));
        assert_eq!(
            vm("if false { 1 } else if false { 2 } else { 3 }"),
            Ok(Value::Int(3))
        );
        assert_eq!(vm("if false { 1; }"), Ok(Value::Unit));
        assert_eq!(vm("if false { 1 / 0 } else { 2 }"), Ok(Value::Int(2)));
        assert_eq!(output("if true { print(1); } else { print(2); }"), "1\n");
    }

    #[test]
    fn blocks_and_statements() {
        assert_eq!(vm("{ 1; 2; 3 }"), Ok(Value::Int(3)));
        assert_eq!(vm("{ 1 + 2; }"), Ok(Value::Unit));
        assert_eq!(vm("{}"), Ok(Value::Unit));
        assert_eq!(vm("1; 2;"), Ok(Value::Unit));
        assert_eq!(vm(""), Ok(Value::Unit));
        assert_eq!(vm("if true { 1; } 2"), Ok(Value::Int(2)));
    }

    #[test]
    fn top_level_variables() {
        assert_eq!(vm("let x = 2; let y = x * 3; y + 1"), Ok(Value::Int(7)));
        assert_eq!(vm("let mut x = 1; x = x + 10; x"), Ok(Value::Int(11)));
        assert_eq!(vm("let x = 1; let x = x + 1; x"), Ok(Value::Int(2)));
    }

    #[test]
    fn local_variables() {
        assert_eq!(vm("{ let a = 1; let b = 2; a + b }"), Ok(Value::Int(3)));
        assert_eq!(vm("{ let a = 1; { let b = 2; a + b } }"), Ok(Value::Int(3)));
        assert_eq!(vm("let x = 1; { let x = x + 1; x }"), Ok(Value::Int(2)));
        assert_eq!(
            vm("let x = 1; { let mut x = 2; x = 3; } x"),
            Ok(Value::Int(1))
        );
        assert_eq!(
            vm("let mut x = 1; { let y = 2; x = x + y; } x"),
            Ok(Value::Int(3))
        );
        assert_eq!(
            vm("let x = 1; let y = { let x = 2; x }; x + y"),
            Ok(Value::Int(3))
        );
        assert_eq!(vm("let x = 1; if true { let x = 2; } x"), Ok(Value::Int(1)));
    }

    #[test]
    fn locals_below_temporaries() {
        assert_eq!(vm("1 + { let a = 2; let b = 3; a * b }"), Ok(Value::Int(7)));
        assert_eq!(
            vm("let x = 5; if x > 3 { let y = x * 2; y } else { 0 }"),
            Ok(Value::Int(10))
        );
    }

    #[test]
    fn locals_dropped_after_block() {
        assert_eq!(
            vm("{ let a = 1; } { let b = 2; } { let c = 3; c }"),
            Ok(Value::Int(3))
        );
    }

    #[test]
    fn while_loops() {
        assert_eq!(
            vm("let mut i = 0; let mut sum = 0; while i < 5 { i = i + 1; sum = sum + i; } sum"),
            Ok(Value::Int(15))
        );
        assert_eq!(vm("while false { 1; }"), Ok(Value::Unit));
        assert_eq!(
            vm("let mut i = 0; while i < 3 { let j = i; i = j + 1; } i"),
            Ok(Value::Int(3))
        );
    }

    #[test]
    fn break_and_continue() {
        assert_eq!(
            vm("let mut i = 0; while true { i = i + 1; if i == 4 { break; } } i"),
            Ok(Value::Int(4))
        );
        assert_eq!(
            vm("let mut i = 0; let mut sum = 0;
                 while i < 5 { i = i + 1; if i == 3 { continue; } sum = sum + i; }
                 sum"),
            Ok(Value::Int(12))
        );
        assert_eq!(vm("while true { break; }"), Ok(Value::Unit));
    }

    #[test]
    fn break_leaves_only_inner_loop() {
        assert_eq!(
            vm("let mut i = 0; let mut count = 0;
                 while i < 3 {
                     i = i + 1;
                     let mut j = 0;
                     while true { j = j + 1; if j == 2 { break; } count = count + 1; }
                 }
                 count"),
            Ok(Value::Int(3))
        );
    }

    #[test]
    fn break_and_continue_clean_up_stacks() {
        assert_eq!(vm("while true { 1 + break; };"), Ok(Value::Unit));
        assert_eq!(vm("while true { [1, 2, break]; };"), Ok(Value::Unit));
        assert_eq!(vm("while true { [1][break]; };"), Ok(Value::Unit));
        assert_eq!(vm("while true { [1][0..break]; };"), Ok(Value::Unit));
        assert_eq!(
            vm("let mut a = [[0]]; while true { a[0][break] = 1; } a[0][0]"),
            Ok(Value::Int(0))
        );
        assert_eq!(
            vm("let mut a = [[0]]; while true { a[0].push(break); };"),
            Ok(Value::Unit)
        );
        assert_eq!(
            vm("let mut i = 0; while i < 3 { i = i + 1; 2 * { let a = i; continue; }; };"),
            Ok(Value::Unit)
        );
        assert_eq!(
            vm("while true { let a = 1; { let b = 2; break; } } { let c = 3; c }"),
            Ok(Value::Int(3))
        );
        assert_eq!(
            vm("let mut i = 0; while i < 3 { let a = i; i = i + 1; continue; } { let c = 7; c }"),
            Ok(Value::Int(7))
        );
    }

    #[test]
    fn functions() {
        assert_eq!(
            vm("fn add(a: int, b: int) -> int { a + b } add(1, 2)"),
            Ok(Value::Int(3))
        );
        assert_eq!(vm("fn f() {} f()"), Ok(Value::Unit));
        assert_eq!(
            vm("fn fact(n: int) -> int { if n <= 1 { 1 } else { n * fact(n - 1) } } fact(10)"),
            Ok(Value::Int(3628800))
        );
        assert_eq!(
            vm("fn f(x: int) -> int { let y = x * 2; y + 1 } let a = 1; f(5) + a"),
            Ok(Value::Int(12))
        );
        assert_eq!(vm("fn f() {}"), Ok(Value::Unit));
        assert_eq!(
            vm("fn f() -> int { 1 } { let y = 2; f() + y }"),
            Ok(Value::Int(3))
        );
    }

    #[test]
    fn mut_parameters() {
        assert_eq!(
            vm(
                "fn steps(mut n: int) -> int { let mut count = 0; while n > 1 { n = n / 2; count = count + 1; } count } steps(8)"
            ),
            Ok(Value::Int(3))
        );
        assert_eq!(
            vm("fn inc(mut n: int) -> int { n = n + 1; n } let x = 5; inc(x) + x"),
            Ok(Value::Int(11))
        );
    }

    #[test]
    fn parameters_and_locals_are_separate_from_outer_variables() {
        assert_eq!(
            vm("let x = 1; fn f(x: int) -> int { x } f(2) + x"),
            Ok(Value::Int(3))
        );
        assert_eq!(
            vm("let x = 1; fn f() -> int { let x = 2; x } f() + x"),
            Ok(Value::Int(3))
        );
    }

    #[test]
    fn mutual_recursion() {
        assert_eq!(
            vm(
                "fn even(n: int) -> bool { if n == 0 { true } else { odd(n - 1) } }
                 fn odd(n: int) -> bool { if n == 0 { false } else { even(n - 1) } }
                 even(10)"
            ),
            Ok(Value::Bool(true))
        );
    }

    #[test]
    fn functions_are_visible_before_declaration() {
        assert_eq!(vm("let x = f(); fn f() -> int { 7 } x"), Ok(Value::Int(7)));
    }

    #[test]
    fn return_from_function() {
        assert_eq!(
            vm("fn abs(x: int) -> int { if x < 0 { return -x; } x } abs(-5) + abs(3)"),
            Ok(Value::Int(8))
        );
        assert_eq!(
            vm(
                "fn root(n: int) -> int { let mut i = 0; while true { if i * i >= n { return i; } i = i + 1; } 0 } root(50)"
            ),
            Ok(Value::Int(8))
        );
        assert_eq!(vm("fn f() { return; 1; } f()"), Ok(Value::Unit));
        assert_eq!(
            vm("fn sign(x: int) -> int { if x < 0 { return -1 } 1 } sign(-3)"),
            Ok(Value::Int(-1))
        );
        assert_eq!(
            vm("fn g() -> int { return 1; } fn f() -> int { g() + 1 } f()"),
            Ok(Value::Int(2))
        );
        assert_eq!(output("fn f() { print(1); return; print(2); } f();"), "1\n");
    }

    #[test]
    fn return_cleans_up_stacks() {
        assert_eq!(
            vm("fn f() -> int { 1 + return 2; } 10 + f()"),
            Ok(Value::Int(12))
        );
        assert_eq!(
            vm("fn f() -> int { let a = 1; { let b = 2; return a + b; } } let x = 5; f() + x"),
            Ok(Value::Int(8))
        );
        assert_eq!(
            vm("fn f() -> int { { { return 1; } } } { let y = 2; f() + y }"),
            Ok(Value::Int(3))
        );
    }

    #[test]
    fn functions_are_values() {
        assert_eq!(
            vm("fn add(a: int, b: int) -> int { a + b } let plus = add; plus(1, 2)"),
            Ok(Value::Int(3))
        );
        assert_eq!(
            vm(
                "fn twice(f: fn(int) -> int, x: int) -> int { f(f(x)) } fn inc(x: int) -> int { x + 1 } twice(inc, 5)"
            ),
            Ok(Value::Int(7))
        );
        assert_eq!(
            output("fn add(a: int, b: int) -> int { a + b } print(add);"),
            "<fn add>\n"
        );
    }

    #[test]
    fn variables_shadow_functions() {
        assert_eq!(vm("fn f() -> int { 1 } let f = 2; f"), Ok(Value::Int(2)));
        assert_eq!(
            vm("fn f() -> int { 1 } fn g(f: int) -> int { f } g(5)"),
            Ok(Value::Int(5))
        );
    }

    #[test]
    fn deep_recursion_needs_no_big_stack() {
        assert_eq!(
            vm("fn down(n: int) -> int { if n == 1 { return 1; } down(n - 1) } down(1000)"),
            Ok(Value::Int(1))
        );
    }

    #[test]
    fn long_chains_need_no_big_stack() {
        let sum = format!("{}1", "1 + ".repeat(100_000));
        assert_eq!(vm(&sum), Ok(Value::Int(100_001)));
        let all = format!("{}true", "true && ".repeat(100_000));
        assert_eq!(vm(&all), Ok(Value::Bool(true)));
    }

    #[test]
    fn print() {
        assert_eq!(output("let x = 1 + 2 * 3; print(x);"), "7\n");
        assert_eq!(output("print(false); print(print(1));"), "false\n1\n()\n");
        assert_eq!(
            output("false && { print(1); true }; true || { print(2); true };"),
            ""
        );
        assert_eq!(
            output("let mut i = 0; while i < 3 { print(i); i = i + 1; }"),
            "0\n1\n2\n"
        );
        assert_eq!(
            output("fn hello(x: int) { print(x); } hello(1); hello(2);"),
            "1\n2\n"
        );
    }

    #[test]
    fn strings() {
        assert_eq!(vm(r#""Ro" + "ck""#), Ok(Value::str("Rock")));
        assert_eq!(vm(r#""a" == "a""#), Ok(Value::Bool(true)));
        assert_eq!(vm(r#""a" + "b" != "ab""#), Ok(Value::Bool(false)));
        assert_eq!(
            output(
                r#"fn greet(name: str) -> str { "Hello, " + name + "!" }
                   let mut s = "";
                   let mut i = 0;
                   while i < 3 { s = s + "*"; i = i + 1; }
                   print(greet("Rock"));
                   print(s);
                   print("a\tb\n");"#
            ),
            "Hello, Rock!\n***\na\tb\n\n"
        );
    }

    #[test]
    fn strings_compare_by_character_codes() {
        assert_eq!(vm(r#""apple" < "banana""#), Ok(Value::Bool(true)));
        assert_eq!(vm(r#""Zebra" < "apple""#), Ok(Value::Bool(true)));
        assert_eq!(vm(r#""ab" > "a""#), Ok(Value::Bool(true)));
        assert_eq!(vm(r#""" < "a""#), Ok(Value::Bool(true)));
        assert_eq!(vm(r#""a" <= "a" && "a" >= "a""#), Ok(Value::Bool(true)));
    }

    #[test]
    fn len_counts_bytes() {
        assert_eq!(vm(r#""".len()"#), Ok(Value::Int(0)));
        assert_eq!(vm(r#""Rock".len()"#), Ok(Value::Int(4)));
        assert_eq!(vm(r#""a\n".len()"#), Ok(Value::Int(2)));
        assert_eq!(vm(r#""привет".len()"#), Ok(Value::Int(12)));
    }

    #[test]
    fn bytes() {
        assert_eq!(output(r#"print("Rock".bytes());"#), "[82, 111, 99, 107]\n");
        assert_eq!(output(r#"print("ж\n".bytes());"#), "[208, 182, 10]\n");
        assert_eq!(output(r#"print("".bytes());"#), "[]\n");
        assert_eq!(
            vm(r#""привет".bytes().len() == "привет".len()"#),
            Ok(Value::Bool(true))
        );
    }

    #[test]
    fn arrays() {
        assert_eq!(vm("[10, 20, 30][1]"), Ok(Value::Int(20)));
        assert_eq!(vm("let a = [[1], [2, 3]]; a[1][1]"), Ok(Value::Int(3)));
        assert_eq!(vm("[1, 2, 3].len()"), Ok(Value::Int(3)));
        assert_eq!(vm("[1, 2] == [1, 2]"), Ok(Value::Bool(true)));
        assert_eq!(vm("[[1], [2]] != [[1], [3]]"), Ok(Value::Bool(true)));
        assert_eq!(
            output(r#"print([1, 2]); print([["a, b"], ["c"]]); print([[true]]);"#),
            "[1, 2]\n[[\"a, b\"], [\"c\"]]\n[[true]]\n"
        );
    }

    #[test]
    fn maps() {
        assert_eq!(
            output(r#"print(['b': 2, 'a': 1, 'b': 3]); print(["k": ["x"]]); print([1: 2][1]);"#),
            "['a': 1, 'b': 3]\n[\"k\": [\"x\"]]\n2\n"
        );
        let empty = "let m: Map<int, int> = [:]; print(m); print(m.len()); print([m]);";
        assert_eq!(output(empty), "[:]\n0\n[[:]]\n");
        assert_eq!(vm("[1: 2] == [1: 2]"), Ok(Value::Bool(true)));
        assert_eq!(vm("[1: 2] != [1: 3]"), Ok(Value::Bool(true)));
        assert_eq!(vm("[2: 0, 1: 0] == [1: 0, 2: 0]"), Ok(Value::Bool(true)));
        assert_eq!(
            output("for (k, v) in [3: \"c\", 1: \"a\", 2: \"b\"] { print((k, v)); }"),
            "(1, \"a\")\n(2, \"b\")\n(3, \"c\")\n"
        );
        assert_eq!(
            error(r#"let m = ["a": 1]; print(m["b"]);"#),
            "1:26: key not found: \"b\""
        );
    }

    #[test]
    fn map_methods() {
        let input = r#"
            let mut m = ["a": 1];
            print((m.contains("a"), m.contains("b")));
            print((m.get("a"), m.get("b")));
            print((m.insert("b", 2), m.insert("a", 3)));
            print((m.keys(), m.values()));
            print((m.remove("a"), m.remove("a"), m));
        "#;
        assert_eq!(
            output(input),
            "(true, false)\n(Some(1), None)\n(None, Some(1))\n([\"a\", \"b\"], [3, 2])\n\
             (Some(3), None, [\"b\": 2])\n"
        );
    }

    #[test]
    fn map_places() {
        let input = r#"
            let mut count: Map<str, int> = [:];
            for w in "a b a".split(" ") {
                if count.contains(w) { count[w] += 1; } else { count[w] = 1; }
            }
            print(count);
        "#;
        assert_eq!(output(input), "[\"a\": 2, \"b\": 1]\n");
        let input = "let mut m = [1: [2]]; m[1].push(3); m[0] = []; \
            let r = &mut m[1]; r.push(4); print(m);";
        assert_eq!(output(input), "[0: [], 1: [2, 3, 4]]\n");
        let input = "let mut m = [\"k\": [1: (2, 3)]]; m[\"k\"][1].0 = 5; m[\"k\"][4] = (0, 0); \
            print(m);";
        assert_eq!(output(input), "[\"k\": [1: (5, 3), 4: (0, 0)]]\n");
        let input = "fn g(r: &mut Map<str, int>) { r[\"x\"] = 1; r[\"x\"] += 1; } \
            let mut m: Map<str, int> = [:]; g(&mut m); print(m);";
        assert_eq!(output(input), "[\"x\": 2]\n");
        let input = "let mut a = [[1: 2]]; let n = a; a[0][1] = 0; print((a, n));";
        assert_eq!(output(input), "([[1: 0]], [[1: 2]])\n");
    }

    #[test]
    fn strings_grow_in_place() {
        let input = r#"struct W { out: &mut str }
            impl W { fn go(self) { *self.out += "1"; *self.out += "2"; } }
            let mut s = "a"; let t = s;
            s += { s = "zz"; "b" }; print((s, t));
            s += s; let u = s; s.push('!'); s += "?"; print((s, u));
            W { out: &mut s }.go(); print((s, u));
            let mut a = ["x", "y"]; let b = a;
            a[0] += a[1]; a[1] += { a[1] = "q"; "w" }; print((a, b));
            let mut m = ["k": ["v"]]; let n = m; m["k"][0] += "1"; print((m, n));
            let mut o = ["k": "v"]; o["k"] += { o.remove("k"); "1" }; print(o);
            let mut z = ["x", "y"]; z[1] += { z = ["c"]; "1" };"#;
        let (result, out) = run(input);
        let expected = r#"("ab", "a")
("abab!?", "abab")
("abab!?12", "abab")
(["xy", "yw"], ["x", "y"])
(["k": ["v1"]], ["k": ["v"]])
["k": "v1"]
"#;
        assert_eq!(out, expected);
        assert_eq!(
            result.unwrap_err().to_string(),
            "11:37: index 1 out of bounds for length 1"
        );
    }

    #[test]
    fn writes_leave_copies_alone() {
        let input = r#"struct C { items: &mut [int], at: int }
            impl C {
                fn put(mut self, x: int) {
                    self.items[self.at] = x; self.at += 1; self.items[self.at] = x + 1;
                }
            }
            fn f(r: &mut [[int]]) { r[0][1] = 6; let q = &mut r[1]; q[1] = 7; *q = [0]; }
            let mut xs = [0, 0, 0]; C { items: &mut xs, at: 0 }.put(7); print(xs);
            let mut g = [[1, 2], [3, 4]]; let old = g; let row = g[1];
            g[1][0] = 9; print((g, old, row)); f(&mut g); print((g, old));
            let mut m = ["a": [1, 2]]; let was = m;
            m["a"][1] = 5; m["b"] = [0]; print((m, was));
            let mut t = (1, [2, 3]); let first = t; t.1[0] += 10; t.0 = 4; print((t, first));
            let mut z = [1]; z[0] = { z = [5, 6]; 3 }; print(z);"#;
        let expected = r#"[7, 8, 0]
([[1, 2], [9, 4]], [[1, 2], [3, 4]], [3, 4])
([[1, 6], [0]], [[1, 2], [3, 4]])
(["a": [1, 5], "b": [0]], ["a": [1, 2]])
((4, [12, 3]), (1, [2, 3]))
[3, 6]
"#;
        assert_eq!(output(input), expected);
    }

    #[test]
    fn map_places_need_the_key() {
        assert_eq!(
            error("let mut m = [1: 2]; m[5] += 3;"),
            "1:22: key not found: 5"
        );
        assert_eq!(
            error("let mut m = [1: [2]]; m[2].push(4);"),
            "1:28: key not found: 2"
        );
        assert_eq!(
            error("let mut m = [1: 2]; let r = &mut m[7]; *r = 1;"),
            "1:29: key not found: 7"
        );
    }

    #[test]
    fn map_keys_stay_in_order() {
        let input = r#"enum E { B(int), A }
            struct P { x: int, y: str }
            print([3: 0, -1: 0, 2: 0]); print([2.5: 0, -1e3: 0, 0.0: 0]);
            print(["b": 0, "ab": 0, "": 0, "a": 0]); print([true: 0, false: 0]);
            print([(1, 'b'): 0, (1, 'a'): 0, (0, 'z'): 0]); print([[2]: 0, [1, 5]: 0, [1]: 0]);
            print([E::A: 0, E::B(2): 0, E::B(1): 0]);
            print([P { x: 1, y: "b" }: 0, P { x: 1, y: "a" }: 0].keys());
            let mut m: Map<int, int> = [:];
            for i in 0..1000 { m[i * 379 % 1000] = i; }
            for i in 0..1000 { if i % 250 != 7 { m.remove(i); } }
            let old = m; m.remove(5); m.remove(7); m[600] = 0; m[257] += 1;
            print((m, old)); print(m == [600: 0, 757: 783, 507: 33, 257: 284]);"#;
        let expected = r#"[-1: 0, 2: 0, 3: 0]
[-1000.0: 0, 0.0: 0, 2.5: 0]
["": 0, "a": 0, "ab": 0, "b": 0]
[false: 0, true: 0]
[(0, 'z'): 0, (1, 'a'): 0, (1, 'b'): 0]
[[1]: 0, [1, 5]: 0, [2]: 0]
[B(1): 0, B(2): 0, A: 0]
[P { x: 1, y: "a" }, P { x: 1, y: "b" }]
([257: 284, 507: 33, 600: 0, 757: 783], [7: 533, 257: 283, 507: 33, 757: 783])
true
"#;
        assert_eq!(output(input), expected);
    }

    #[test]
    fn maps_are_copied() {
        let input = "let mut m = [1: 1]; let n = m; m.insert(2, 2); \
            fn f(mut m: Map<int, int>) -> int { m.remove(1); m.len() } \
            print((f(m), m.len(), n));";
        assert_eq!(output(input), "(1, 2, [1: 1])\n");
        let input = "fn add(m: &mut Map<int, int>) { m.insert(5, 5); } \
            let mut a = [[1: 1]]; add(&mut a[0]); a[0].insert(6, 6); print(a);";
        assert_eq!(output(input), "[[1: 1, 5: 5, 6: 6]]\n");
    }

    #[test]
    fn index_assignment() {
        assert_eq!(
            output("let mut a = [[1, 2], [3]]; a[0][1] = 5; a[1] = [6, 7]; print(a);"),
            "[[1, 5], [6, 7]]\n"
        );
    }

    #[test]
    fn index_assignment_leaves_copies_unchanged() {
        assert_eq!(
            vm("let mut a = [1]; let b = a; a[0] = 2; b[0] * 10 + a[0]"),
            Ok(Value::Int(12))
        );
        assert_eq!(
            vm("let mut a = [[0]]; let inner = a[0]; a[0][0] = 1; inner[0] * 10 + a[0][0]"),
            Ok(Value::Int(1))
        );
        assert_eq!(
            vm("fn f(mut xs: [int]) -> int { xs[0] = 9; xs[0] } let a = [1]; f(a) * 10 + a[0]"),
            Ok(Value::Int(91))
        );
    }

    #[test]
    fn push() {
        assert_eq!(
            output("let mut a: [[int]] = []; a.push([]); a[0].push(1); a.push([2]); print(a);"),
            "[[1], [2]]\n"
        );
        assert_eq!(
            vm("let mut a = [1]; let b = a; a.push(2); a.len() * 10 + b.len()"),
            Ok(Value::Int(21))
        );
    }

    #[test]
    fn slices() {
        assert_eq!(vm(r#""hello"[1..3]"#), Ok(Value::str("el")));
        assert_eq!(vm(r#""hello"[..2] + "hello"[3..]"#), Ok(Value::str("helo")));
        assert_eq!(vm(r#""hello"[5..]"#), Ok(Value::str("")));
        assert_eq!(vm(r#""привет"[2..6]"#), Ok(Value::str("ри")));
        assert_eq!(
            output("let a = [1, 2, 3, 4]; print(a[1..3]); print(a[..0]); print(a[..]);"),
            "[2, 3]\n[]\n[1, 2, 3, 4]\n"
        );
        assert_eq!(vm("[[1, 2], [3]][..1][0][1..][0]"), Ok(Value::Int(2)));
    }

    #[test]
    fn slice_is_a_copy() {
        assert_eq!(
            vm("let mut a = [1, 2]; let b = a[..1]; a[0] = 5; b[0] * 10 + a[0]"),
            Ok(Value::Int(15))
        );
    }

    #[test]
    fn for_loops() {
        assert_eq!(output("for i in 0..3 { print(i); }"), "0\n1\n2\n");
        assert_eq!(output("for i in -2..0 { print(i); }"), "-2\n-1\n");
        assert_eq!(
            vm("let mut n = 0; for _ in 5..5 { n = n + 1; } for _ in 3..1 { n = n + 1; } n"),
            Ok(Value::Int(0))
        );
        assert_eq!(
            vm("let mut sum = 0; for i in 1..4 { for j in 0..i { sum = sum + j; } } sum"),
            Ok(Value::Int(4))
        );
    }

    #[test]
    fn for_bounds_are_evaluated_once() {
        assert_eq!(
            output("fn f(n: int) -> int { print(n); n } for _ in f(0)..f(2) {}"),
            "0\n2\n"
        );
        assert_eq!(
            vm(
                "let mut n = 3; let mut count = 0; for _ in 0..n { n = n - 1; count = count + 1; } count"
            ),
            Ok(Value::Int(3))
        );
    }

    #[test]
    fn break_and_continue_in_for() {
        assert_eq!(
            vm("let mut sum = 0;
                 for i in 0..10 { if i == 4 { break; } if i == 1 { continue; } sum = sum + i; }
                 sum"),
            Ok(Value::Int(5))
        );
        assert_eq!(vm("while true { for _ in 0..break {} }"), Ok(Value::Unit));
        assert_eq!(
            vm("for i in 0..3 { let a = i; continue; } { let c = 3; c }"),
            Ok(Value::Int(3))
        );
    }

    #[test]
    fn for_does_not_overflow_at_the_end() {
        assert_eq!(
            output("let max = 9223372036854775807; for i in max - 2..max { print(i); }"),
            "9223372036854775805\n9223372036854775806\n"
        );
    }

    #[test]
    fn inclusive_for_does_not_overflow_at_the_end() {
        assert_eq!(
            output("let max = 9223372036854775807; for i in max - 1..=max { print(i); }"),
            "9223372036854775806\n9223372036854775807\n"
        );
    }

    #[test]
    fn session_after_for() {
        assert_eq!(
            session(&[
                "for i in 0..2 { i; }",
                "for i in 0..2 { 1 / i; }",
                "let x = 5;",
                "x"
            ]),
            [
                Ok(Value::Unit),
                Err("1:19: division by zero".to_string()),
                Ok(Value::Unit),
                Ok(Value::Int(5)),
            ]
        );
    }

    #[test]
    fn for_over_arrays() {
        assert_eq!(
            output(r#"for w in ["a", "b"] { print(w); } for row in [[1], [2, 3]] { print(row); }"#),
            "a\nb\n[1]\n[2, 3]\n"
        );
        assert_eq!(
            output(r#"for b in "hi".bytes() { print(b); }"#),
            "104\n105\n"
        );
        assert_eq!(
            vm("let a: [int] = []; let mut n = 0; for _ in a { n = n + 1; } n"),
            Ok(Value::Int(0))
        );
        assert_eq!(
            vm("let mut sum = 0;
                 for x in [1, 2, 3, 4, 5] { if x == 4 { break; } if x == 2 { continue; } sum = sum + x; }
                 sum"),
            Ok(Value::Int(4))
        );
        assert_eq!(
            vm("for x in [1, 2] { let a = x; continue; } { let c = 3; c }"),
            Ok(Value::Int(3))
        );
    }

    #[test]
    fn for_iterates_over_a_copy() {
        assert_eq!(
            output(
                "let mut a = [1, 2]; for x in a { a.push(x * 10); a[0] = 0; print(x); } print(a);"
            ),
            "1\n2\n[0, 2, 10, 20]\n"
        );
    }

    #[test]
    fn remainder() {
        assert_eq!(vm("7 % 3"), Ok(Value::Int(1)));
        assert_eq!(vm("-7 % 3"), Ok(Value::Int(-1)));
        assert_eq!(vm("7 % -3"), Ok(Value::Int(1)));
        assert_eq!(vm("-7 % -3"), Ok(Value::Int(-1)));
        assert_eq!(vm("100 % 7 % 3"), Ok(Value::Int(2)));
        assert_eq!(
            vm("let a = -7; let b = 3; a / b * b + a % b == a"),
            Ok(Value::Bool(true))
        );
        assert_eq!(vm("-9223372036854775808 % -1"), Ok(Value::Int(0)));
    }

    #[test]
    fn remainder_by_zero() {
        assert_eq!(error("1 % 0"), "1:3: division by zero");
    }

    #[test]
    fn compound_assignment() {
        assert_eq!(
            vm("let mut x = 10; x += 5; x -= 3; x *= 2; x /= 5; x %= 3; x"),
            Ok(Value::Int(1))
        );
        assert_eq!(
            vm(r#"let mut s = "ab"; s += "c"; s == "abc""#),
            Ok(Value::Bool(true))
        );
        assert_eq!(
            vm("let mut a = [[1, 2], [3, 4]]; a[1][0] -= a[0][1]; a[1][0]"),
            Ok(Value::Int(1))
        );
    }

    #[test]
    fn bitwise_operators() {
        assert_eq!(
            output(
                "print([6 & 3, 6 | 3, 6 ^ 3, ~5, ~~5]);
                 print([1 << 10, 1 << 63, 3 << 63, 5 << 0, -8 >> 1, -1 >> 63, 255 >> 4]);
                 const RW: int = 1 | 1 << 1; print(RW & 2 != 0 && RW & 4 == 0);
                 let mut a = [6]; a[0] &= 3; a[0] |= 8; a[0] ^= 1; a[0] <<= 4; a[0] >>= 1; print(a);
                 fn set(n: &mut int) { if *n > 0 { } *n |= 1; } let mut n = 4; set(&mut n); print(n);
                 fn last(a: &[int]) -> &int { if a.len() > 9 { print(0); } &a[a.len() - 1] }
                 print(last(&a));
                 let f = |x: int| x | 1; print(f(2));
                 match 3 { 1 | 3 => print(\"y\"), _ => {} }
                 let o: Option<Option<int>> = Some(None); print(o);"
            ),
            "[2, 7, 5, -6, 5]\n[1024, -9223372036854775808, -9223372036854775808, 5, -4, -1, 15]\n\
             true\n[88]\n5\n88\n3\ny\nSome(None)\n"
        );
        for (code, text) in [
            ("1 << 64", "1:3: cannot shift by 64, only by 0 to 63"),
            ("1 >> -1", "1:3: cannot shift by -1, only by 0 to 63"),
            (
                "1 << 4294967296",
                "1:3: cannot shift by 4294967296, only by 0 to 63",
            ),
        ] {
            assert_eq!(error(code), text);
        }
    }

    #[test]
    fn compound_assignment_reads_before_value() {
        assert_eq!(vm("let mut x = 1; x += { x = 5; 1 }; x"), Ok(Value::Int(2)));
        assert_eq!(
            output(
                "fn i() -> int { print(0); 1 } let mut a = [1, 2]; \
                 a[i()] += { print(1); 10 }; print(a);"
            ),
            "0\n1\n[1, 12]\n"
        );
    }

    #[test]
    fn loop_control_in_compound_assignment() {
        assert_eq!(
            vm("let mut a = [1]; while true { a[0] += break; } let z = 9; z"),
            Ok(Value::Int(9))
        );
        assert_eq!(
            output(
                "let mut a = [5]; for i in 0..3 { a[{ if i == 1 { continue; } 0 }] += i; } \
                 let z = 9; print(z); print(a);"
            ),
            "9\n[7]\n"
        );
    }

    #[test]
    fn compound_assignment_errors() {
        assert_eq!(error("let mut x = 1; x /= 0; x"), "1:18: division by zero");
        assert_eq!(
            error("let mut a = [1]; a[0] %= 0; a"),
            "1:23: division by zero"
        );
        assert_eq!(
            error("let mut a = [1]; a[1] += 1; a"),
            "1:19: index 1 out of bounds for length 1"
        );
    }

    #[test]
    fn session_after_compound_assignment_error() {
        assert_eq!(
            session(&[
                "let mut a = [1];",
                "a[0] /= 0;",
                "a[0] += 1;",
                "let x = 5;",
                "x + a[0]"
            ]),
            [
                Ok(Value::Unit),
                Err("1:6: division by zero".to_string()),
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Int(7)),
            ]
        );
    }

    #[test]
    fn structs() {
        assert_eq!(
            output(
                r#"struct P { x: int, y: int } struct S { name: str, points: [P], tag: E }
                   struct E {}
                   print(S { points: [P { y: 2, x: 1 }], tag: E {}, name: "a, b" });"#
            ),
            "S { name: \"a, b\", points: [P { x: 1, y: 2 }], tag: E {} }\n"
        );
        assert_eq!(
            vm(r#"struct P { x: int, s: [str] } P { x: 1, s: ["a"] } == P { s: ["a"], x: 1 }"#),
            Ok(Value::Bool(true))
        );
        assert_eq!(
            vm(
                "struct P { x: int } fn f(p: P) -> [P] { [p, p] } f(P { x: 1 }) == [P { x: 1 }, P { x: 2 }]"
            ),
            Ok(Value::Bool(false))
        );
        assert_eq!(
            output("struct P { x: int } for p in [P { x: 1 }, P { x: 2 }] { print(p); }"),
            "P { x: 1 }\nP { x: 2 }\n"
        );
    }

    #[test]
    fn struct_shorthand_and_update() {
        assert_eq!(
            output(
                r#"struct P { x: int, y: int, name: str }
                 let x = 1;
                 let y = 2;
                 let p = P { x, y, name: "p" };
                 let q = P { y: 5, ..p };
                 print([p, q]);
                 print(P { name: "r", ..P { x: 9, ..q } });
                 struct Pair<A, B> { a: A, b: B }
                 let s = Pair { a: 1, b: "s" };
                 print(Pair { a: 2, ..s });
                 // A literal makes a new value, which `p` does not see.
                 let mut t = P { ..p };
                 t.x = 100;
                 print([p.x, t.x]);"#
            ),
            concat!(
                "[P { x: 1, y: 2, name: \"p\" }, P { x: 1, y: 5, name: \"p\" }]\n",
                "P { x: 9, y: 5, name: \"r\" }\n",
                "Pair { a: 2, b: \"s\" }\n",
                "[1, 100]\n"
            )
        );
    }

    #[test]
    fn struct_fields_are_evaluated_in_written_order() {
        assert_eq!(
            output(
                "struct P { x: int, y: int } print(P { y: { print(1); 1 }, x: { print(2); 2 } });"
            ),
            "1\n2\nP { x: 2, y: 1 }\n"
        );
    }

    #[test]
    fn session_keeps_structs() {
        assert_eq!(
            session(&[
                "struct P { x: int }",
                "let p = P { x: 1 };",
                "struct P { y: int }",
                "fn f(q: P) -> P { q }",
                "f(p) == P { x: 1 }"
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Err("1:8: duplicate type: P".to_string()),
                Ok(Value::Unit),
                Ok(Value::Bool(true)),
            ]
        );
    }

    #[test]
    fn fields() {
        assert_eq!(
            output(
                r#"struct P { x: int, y: int } struct Path { name: str, points: [P] }
                   fn norm(p: P) -> int { p.x * p.x + p.y * p.y }
                   let path = Path { name: "zigzag", points: [P { x: 1, y: 2 }, P { x: 3, y: 4 }] };
                   print(path.points[1].x); print(norm(path.points[0]));
                   print(path.name[..3]); print(-path.points[0].y);"#
            ),
            "3\n5\nzig\n-2\n"
        );
    }

    #[test]
    fn session_reads_fields() {
        assert_eq!(
            session(&[
                "struct P { x: int, y: int }",
                "let p = P { y: 2, x: 1 };",
                "fn f(p: P) -> int { p.y }",
                "p.x * 10 + f(p)"
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Int(12)),
            ]
        );
    }

    #[test]
    fn field_assignment() {
        assert_eq!(
            output(
                "struct P { x: int, kids: [P] }
                 let mut p = P { x: 1, kids: [] };
                 let q = p;
                 p.x = 2; p.x *= 10;
                 p.kids.push(q); p.kids[0].x += 5; p.kids[0].kids.push(q);
                 print(p); print(q);"
            ),
            "P { x: 20, kids: [P { x: 6, kids: [P { x: 1, kids: [] }] }] }\nP { x: 1, kids: [] }\n"
        );
        assert_eq!(
            vm(
                "struct P { x: int } fn f(mut p: P) -> P { p.x = 5; p } let p = P { x: 1 }; [f(p).x, p.x]"
            ),
            Ok(Value::Array(Rc::new(vec![Value::Int(5), Value::Int(1)])))
        );
    }

    #[test]
    fn methods() {
        assert_eq!(
            output(
                "struct P { x: int, y: int }
                 impl P {
                     fn len2(self) -> int { self.x * self.x + self.y * self.y }
                     fn shifted(self, dx: int) -> P { P { x: self.x + dx, y: self.y } }
                     fn grow(mut self) -> int { self.x += 1; self.x }
                 }
                 let p = P { x: 3, y: 4 };
                 print(p.len2()); print(p.shifted(1).shifted(-7).len2());
                 print(p.grow()); print(p.x);
                 print([p.shifted(2)][0].x);"
            ),
            "25\n25\n4\n3\n5\n"
        );
        assert_eq!(
            output(
                "struct P {} impl P { fn f(self, n: int) -> P { print(n); self } }
                 fn p(n: int) -> P { print(n); P {} }
                 p(1).f(2).f(3);"
            ),
            "1\n2\n3\n"
        );
    }

    #[test]
    fn session_keeps_methods() {
        assert_eq!(
            session(&[
                "struct P { x: int } impl P { fn get(self) -> int { self.x } }",
                "let p = P { x: 1 };",
                "impl P { fn twice(self) -> int { self.get() * 2 } }",
                "impl P { fn get(self) -> int { 0 } }",
                "p.twice()"
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Unit),
                Err("1:13: duplicate function: P::get".to_string()),
                Ok(Value::Int(2)),
            ]
        );
    }

    #[test]
    fn session_keeps_default_methods() {
        assert_eq!(
            session(&[
                "trait N { fn n(&self) -> int { 1 } }",
                "struct P {} impl N for P {}",
                "fn g<T: N>(x: T) -> int { x.n() + 1 }",
                "impl P { fn n(&self) -> int { 2 } }",
                "impl N for int {} 1 / 0",
                "impl N for int { fn n(&self) -> int { 7 } }",
                "(P {}.n(), g(P {}), 5.n(), g(5))"
            ])[3..],
            [
                Err("1:13: duplicate function: P::n".to_string()),
                Err("1:21: division by zero".to_string()),
                Ok(Value::Unit),
                Ok(Value::Tuple(Rc::new([1, 2, 7, 8].map(Value::Int).to_vec()))),
            ]
        );
    }

    #[test]
    fn builtin_and_declared_methods() {
        assert_eq!(
            output(
                "struct S { items: [int] }
                 impl S { fn len(self) -> int { self.items.len() + 100 } }
                 let mut s = S { items: [] };
                 s.items.push(1); s.items.push(s.items.len());
                 print(s.len()); print(s.items);"
            ),
            "102\n[1, 1]\n"
        );
    }

    #[test]
    fn functions_in_impl() {
        assert_eq!(
            output(
                "struct Point { x: int, y: int }
                 impl Point {
                     fn new(x: int, y: int) -> Point { Point { x: x, y: y } }
                     fn origin() -> Point { Point::new(0, 0) }
                     fn len2(self) -> int { self.x * self.x + self.y * self.y }
                 }
                 let p = Point::new(3, 4);
                 print(p.len2()); print(Point::len2(p)); print(Point::origin().len2());
                 let f = Point::new; print(f(1, 2));"
            ),
            "25\n25\n0\nPoint { x: 1, y: 2 }\n"
        );
        assert_eq!(
            session(&[
                "struct P {} impl P { fn new() -> P { P {} } fn f(self) -> int { 1 } }",
                "P::new().f()",
                "P::new().new()"
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Int(1)),
                Err("1:10: no method new on P".to_string()),
            ]
        );
    }

    #[test]
    fn references() {
        assert_eq!(
            output(
                "struct Counter { n: int }
                 fn inc(c: &mut Counter) { c.n += 1; }
                 fn twice(c: &mut Counter) { inc(c); inc(c); }
                 fn set(x: &mut int, v: int) { *x = v; }
                 fn add(v: &mut [int], x: int) { v.push(x); v[0] = v.len(); }
                 let mut c = Counter { n: 0 };
                 inc(&mut c); twice(&mut c); set(&mut c.n, c.n + 10);
                 let mut a = [1, 2]; let b = a;
                 set(&mut a[1], 7); add(&mut a, 3);
                 print(c.n); print(a); print(b); print((&mut c).n + *&mut a[0]);"
            ),
            "13\n[3, 7, 3]\n[1, 2]\n16\n"
        );
    }

    #[test]
    fn references_in_fields() {
        assert_eq!(
            output(
                "struct Cursor { items: &mut [int], at: int }
                 struct Counter { n: &mut int }
                 fn bump(n: &mut int) { *n += 1; }
                 let mut a = [3, 1, 2];
                 let c = Cursor { items: &mut a, at: 1 };
                 c.items.push(4); c.items[0] = 10; c.items[c.at] += 5; c.items.sort();
                 print(c.items.len()); print(c.items[3]);
                 let mut n = 0;
                 let k = Counter { n: &mut n };
                 *k.n = 5; *k.n += 1; bump(k.n); bump(&mut *k.n);
                 let r = &*k.n;
                 print(*r); print(n); print(a);"
            ),
            "4\n10\n8\n8\n[2, 4, 6, 10]\n"
        );
        // `(*r).x` reads through `r` first, `*w.r` last.
        assert_eq!(
            output(
                "struct S { x: int }
                 fn f(r: &mut S) { let p = &mut (*r).x; *p += 4; let q = &(*r).x; print(*q); }
                 let mut s = S { x: 1 }; f(&mut s); print(s.x);"
            ),
            "5\n5\n"
        );
    }

    #[test]
    fn struct_with_references_passed_on() {
        assert_eq!(
            output(
                "struct Cursor { items: &mut [int], at: int }
                 impl Cursor {
                     fn add(self, x: int) { self.items.push(x + self.at); }
                     fn items(self) -> &mut [int] { self.items }
                 }
                 fn make(items: &mut [int]) -> Cursor { Cursor { items: items, at: 0 } }
                 let mut a = [[1], [2]];
                 let c = Cursor { items: &mut a[1], at: 2 };
                 c.add(5); c.items().push(0);
                 let d = c; let r = d.items; r.push(9); *d.items = [d.items.len()];
                 make(&mut a[0]).items.push(4); make(&mut a[0]).items[0] += 1;
                 print(a[0]); *make(&mut a[0]).items = [9];
                 print(a);"
            ),
            "[2, 4]\n[[9], [4]]\n"
        );
    }

    #[test]
    fn ref_self() {
        assert_eq!(
            output(
                "struct Counter { n: int }
                 impl Counter {
                     fn inc(&mut self) { self.n += 1; }
                     fn add(&mut self, k: int) { for _ in 0..k { self.inc(); } }
                     fn reset(&mut self) { *self = Counter { n: 0 }; }
                 }
                 fn twice(c: &mut Counter) { c.inc(); c.inc(); }
                 let mut c = Counter { n: 0 };
                 c.inc(); c.add(3); twice(&mut c); print(c.n);
                 let mut cs = [Counter { n: 10 }];
                 cs[0].inc(); Counter::inc(&mut cs[0]); print(cs[0].n);
                 let f = Counter::add; f(&mut c, 100); print(c.n);
                 c.reset(); print(c);"
            ),
            "6\n12\n106\nCounter { n: 0 }\n"
        );
        assert_eq!(
            session(&[
                "struct C { n: int } impl C { fn inc(&mut self) { self.n += 1; } }",
                "let mut c = C { n: 0 };",
                "c.inc(); c.inc(); c.n",
            ]),
            [Ok(Value::Unit), Ok(Value::Unit), Ok(Value::Int(2))]
        );
    }

    #[test]
    fn shared_references() {
        assert_eq!(
            output(
                "struct Point { x: int, y: int }
                 impl Point {
                     fn len2(&self) -> int { self.x * self.x + self.y * self.y }
                     fn grow(&mut self) { self.x += 1; print(self.len2()); }
                 }
                 fn sum(a: &[int]) -> int { let mut s = 0; for x in *a { s += x; } s }
                 fn swap(x: &mut int, y: &mut int) { let t = *x; *x = *y; *y = t; }
                 fn total(v: &mut [int]) -> int { v.push(4); sum(v) }
                 let a = [1, 2, 3]; print(sum(&a));
                 let mut p = Point { x: 1, y: 2 };
                 swap(&mut p.x, &mut p.y); print(p); p.grow();
                 let ps = [Point { x: 3, y: 4 }]; print(ps[0].len2());
                 let mut b = [1]; print(total(&mut b)); print(sum(&mut b));"
            ),
            "6\nPoint { x: 2, y: 1 }\n10\n25\n5\n5\n"
        );
    }

    #[test]
    fn local_references() {
        assert_eq!(
            output(
                "struct Point { x: int, y: int }
                 impl Point { fn grow(&mut self) { self.x += 1; } }
                 fn sum(a: &[int]) -> int { let mut s = 0; for x in *a { s += x; } s }
                 let mut ps = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }];
                 let p = &mut ps[1];
                 p.x += 10; p.grow();
                 print(ps[1].x);
                 let a = [1, 2, 3];
                 let r = &a;
                 print(sum(r) + r[0]);
                 let mut q = Point { x: 0, y: 0 };
                 { let x = &mut q.x; let y = &mut q.y; *x = 5; *y = 6; }
                 print(q);
                 fn f(v: &mut [int]) { let r = &mut v[0]; *r = 7; v.push(1); }
                 let mut z = [0]; f(&mut z); print(z);"
            ),
            "14\n7\nPoint { x: 5, y: 6 }\n[7, 1]\n"
        );
        assert_eq!(
            session(&[
                "let mut a = [1];",
                "let r = &mut a; r.push(2);",
                "a.len()",
                "let r = 0; a.len()"
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Err("1:1: cannot use a because it is borrowed as mutable".to_string()),
                Ok(Value::Int(2))
            ]
        );
    }

    #[test]
    fn items_are_read_before_their_index_changes_them() {
        let start = "struct S { xs: [int] }
            impl S {
                fn bump(&mut self) -> int { self.xs = [7, 8]; 0 }
                fn len(&mut self) -> int { self.xs = [7, 8]; 1 }
            }
            struct R { a: &mut [int], n: int }
            fn clear(a: &mut [int]) -> int { *a = [9]; 0 }
            let mut a = [1, 2];
            let mut s = S { xs: [1, 2] };
            let mut i = 0;
            ";
        for (input, expected) in [
            ("print(a[clear(&mut a)]); print(a);", "1\n[9]\n"),
            ("print(a[{ a = [5]; 0 }]); print(a);", "1\n[5]\n"),
            ("print(s.xs[s.bump()]); print(s.xs);", "1\n[7, 8]\n"),
            ("print(s.xs[s.len()]); print(s.xs);", "2\n[7, 8]\n"),
            ("a[clear(&mut a)] += 1; print(a);", "[10]\n"),
            ("a[i] += { i = 1; 5 }; print(a);", "[6, 2]\n"),
            ("s.xs[1] += s.xs[0]; print(s.xs);", "[1, 3]\n"),
            (
                "let w = R { a: &mut a, n: 1 }; w.a[1] += 3; print(w.a[w.n]);",
                "5\n",
            ),
        ] {
            assert_eq!(output(&format!("{start}{input}")), expected, "{input}");
        }
    }

    #[test]
    fn errors_of_items() {
        let start = "let a = [1, 2]; let g = [[1, 2], [3]]; let m = [(1, 'a'): 5]; let i = 0;\n";
        for (input, expected) in [
            ("a[a.len()]", "2:2: index 2 out of bounds for length 2"),
            ("a[-1]", "2:2: index -1 out of bounds for length 2"),
            ("a[1 / i]", "2:5: division by zero"),
            ("g[1][1]", "2:5: index 1 out of bounds for length 1"),
            ("g[2][a[9]]", "2:2: index 2 out of bounds for length 2"),
            ("m[(2, 'a')]", "2:2: key not found: (2, 'a')"),
            (
                "let mut t = (0, a); t.1[2] += 1;",
                "2:24: index 2 out of bounds for length 2",
            ),
        ] {
            assert_eq!(error(&format!("{start}{input}")), expected, "{input}");
        }
    }

    #[test]
    fn references_through_many_places() {
        let input = "struct In { n: int }
            impl In { fn inc(&mut self) { self.n += 1; } }
            struct Out { a: In, xs: [In], m: Map<str, In> }
            impl Out {
                fn all(&mut self) {
                    self.a.inc();
                    self.xs[1].inc();
                    self.m[\"k\"].inc();
                }
                fn twice(&mut self) { self.all(); self.all(); }
            }
            fn last(outs: &mut [Out]) { outs[1].twice(); outs[1].xs[0].inc(); }
            fn put(m: &mut Map<str, int>, k: str) { m[k] = 5; }
            let zero = In { n: 0 };
            let out = Out { a: zero, xs: [zero, zero], m: [\"k\": zero] };
            let mut outs = [out, out];
            last(&mut outs);
            let mut maps = [[\"a\": 1], [\"a\": 1]];
            put(&mut maps[1], \"b\");
            let show = |o: Out| print((o.a.n, o.xs[0].n, o.xs[1].n, o.m[\"k\"].n));
            show(outs[0]); show(outs[1]); show(out);
            print(maps);";
        assert_eq!(
            output(input),
            "(0, 0, 0, 0)\n(2, 1, 2, 2)\n(0, 0, 0, 0)\n[[\"a\": 1], [\"a\": 1, \"b\": 5]]\n"
        );
    }

    #[test]
    fn references_to_missing_places() {
        let start = "struct P { xs: [int], m: Map<str, int> }
            fn inc(n: &mut int) { *n += 1; }
            fn read(n: &int) { print(*n); }
            fn f(p: &mut P) {
                ";
        let end = "
            }
            let mut p = P { xs: [1], m: [\"a\": 1] };
            f(&mut p);";
        for (call, expected) in [
            (
                "inc(&mut p.xs[1]);",
                "5:21: index 1 out of bounds for length 1",
            ),
            (
                "read(&p.xs[-1]);",
                "5:22: index -1 out of bounds for length 1",
            ),
            ("inc(&mut p.m[\"b\"]);", "5:21: key not found: \"b\""),
            ("read(&p.m[\"b\"]);", "5:22: key not found: \"b\""),
        ] {
            assert_eq!(error(&format!("{start}{call}{end}")), expected, "{call}");
        }
    }

    // A returned reference is passed on into a variable or an argument and
    // read through elsewhere.
    #[test]
    fn returned_references() {
        assert_eq!(
            output(
                "struct P { x: int, y: int }
                 impl P { fn x(&mut self) -> &mut int { &mut self.x } fn y(&self) -> &int { &self.y } }
                 fn first(a: &mut [int]) -> &mut int { let r = &mut a[0]; r }
                 fn second(a: &mut [int]) -> &mut int { return &mut a[1]; }
                 fn inc(x: &mut int) { *x += 1; }
                 let mut a = [1, 2];
                 let r = first(&mut a);
                 *r = 5;
                 inc(second(&mut a));
                 print(a);
                 print(*first(&mut a) + 1);
                 let mut p = P { x: 1, y: 2 };
                 let x = p.x();
                 *x += 10;
                 inc(p.x());
                 print(p);
                 let y = p.y();
                 print(*y + 1);
                 print(p.y().to_char());"
            ),
            "[5, 3]\n6\nP { x: 12, y: 2 }\n3\nSome('\\u{2}')\n"
        );
    }

    // `*f(a) = v`, `push` and `&mut self` methods change the place behind
    // the reference that a call returns, also through another such call.
    #[test]
    fn changing_through_returned_references() {
        assert_eq!(
            output(
                "struct C { n: int }
                 impl C { fn inc(&mut self) { self.n += 1; } }
                 struct B { c: C, xs: [int] }
                 impl B {
                     fn c(&mut self) -> &mut C { &mut self.c }
                     fn xs(&mut self) -> &mut [int] { &mut self.xs }
                 }
                 fn first(a: &mut [int]) -> &mut int { &mut a[0] }
                 fn row(g: &mut [[int]], i: int) -> &mut [int] { &mut g[i] }
                 let mut a = [1, 2];
                 *first(&mut a) = 7;
                 *first(&mut a) += 3;
                 print(a);
                 let mut g = [[2, 1], [3]];
                 row(&mut g, 1).push(5);
                 row(&mut g, 0).sort();
                 print(row(&mut g, 1).pop());
                 print(g);
                 let mut b = B { c: C { n: 0 }, xs: [3] };
                 b.c().inc();
                 b.xs().push(4);
                 *first(b.xs()) += 100;
                 print(b.c.n);
                 print(b.xs);"
            ),
            "[10, 2]\nSome(5)\n[[1, 2], [3]]\n1\n[103, 4]\n"
        );
    }

    // Fields and indexes after a call lead into the place behind the
    // reference that it returns. `+=` evaluates the index once.
    #[test]
    fn assignment_after_a_call() {
        assert_eq!(
            output(
                "struct P { x: int, ys: [int] }
                 impl P { fn me(&mut self) -> &mut P { self } }
                 fn pick(a: &mut P, b: &mut P, first: bool) -> &mut P {
                     if first { return a; }
                     b
                 }
                 fn row(g: &mut [[int]], i: int) -> &mut [int] { &mut g[i] }
                 let mut a = P { x: 1, ys: [1, 2] };
                 let mut b = P { x: 2, ys: [3, 4] };
                 pick(&mut a, &mut b, true).x = 10;
                 pick(&mut a, &mut b, false).ys[1] += 5;
                 a.me().me().x -= 4;
                 a.me().ys[0] = 7;
                 print(a);
                 print(b);
                 let mut g = [[1, 2], [3, 4]];
                 let mut i = 0;
                 row(&mut g, 1)[{ i += 1; i }] *= 10;
                 row(&mut g, 0)[0] = 9;
                 print(g);
                 print(i);"
            ),
            "P { x: 6, ys: [7, 2] }\nP { x: 2, ys: [3, 9] }\n[[9, 2], [3, 40]]\n1\n"
        );
    }

    #[test]
    fn enums() {
        assert_eq!(
            output(
                r#"enum Shape { Circle(int), Rect(int, int), Empty }
                 impl Shape {
                     fn area(self) -> int {
                         if self == Shape::Empty { 0 } else { 1 }
                     }
                 }
                 let shapes = [Shape::Circle(2), Shape::Rect(3, 4), Shape::Empty];
                 for s in shapes { print(s.area()); }
                 print(shapes);
                 let f = Shape::Circle; print(f(5) == Shape::Circle(5));
                 enum Name { Full(str, str) }
                 struct P { n: Name }
                 print(P { n: Name::Full("a", "b") });"#
            ),
            "1\n1\n0\n[Circle(2), Rect(3, 4), Empty]\ntrue\nP { n: Full(\"a\", \"b\") }\n"
        );
        assert_eq!(
            session(&[
                "enum E { A, B(int) }",
                "let e = E::B(1);",
                "enum E { C }",
                "e == E::B(1) && e != E::A"
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Err("1:6: duplicate type: E".to_string()),
                Ok(Value::Bool(true))
            ]
        );
    }

    #[test]
    fn match_expressions() {
        assert_eq!(
            output(
                r#"enum Shape { Circle(int), Rect(int, int), Empty }
                 fn area(s: Shape) -> int {
                     match s {
                         Shape::Circle(r) => 3 * r * r,
                         Shape::Rect(w, h) => w * h,
                         Shape::Empty => 0,
                     }
                 }
                 let mut total = 0;
                 for s in [Shape::Circle(2), Shape::Rect(3, 4), Shape::Empty, Shape::Circle(1)] {
                     total += match s { Shape::Empty => break, other => area(other) };
                 }
                 print(total);
                 fn name(n: int) -> str {
                     match n { 0 => "zero", -1 => "minus one", _ => "other" }
                 }
                 print(name(0) + " " + name(-1) + " " + name(7));
                 let word = "hi";
                 match word == "hi" { true => print("yes"), false => {} }
                 match word { "hi" => { let n = word.len(); print(n); } w => print(w) }
                 print(1 + match total { 24 => 10, _ => 0 } * 2);"#
            ),
            "24\nzero minus one other\nyes\n2\n21\n"
        );
        assert_eq!(
            session(&[
                "enum E { A, B(int) }",
                "let e = E::B(3);",
                "match e { E::A => 0 }",
                "match e { E::B(n) => n * 2, E::A => 0 }"
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Err("1:1: match is not exhaustive: E::B(_) is not covered".to_string()),
                Ok(Value::Int(6))
            ]
        );
    }

    #[test]
    fn nested_patterns_and_guards() {
        assert_eq!(
            output(
                r#"enum Shape { Circle(int), Rect(int, int), Empty }
                 enum Opt { Some(Shape), None }
                 fn describe(o: Opt) -> str {
                     match o {
                         Opt::Some(Shape::Circle(0)) | Opt::None => "nothing",
                         Opt::Some(Shape::Rect(w, h)) if w == h => "square",
                         Opt::Some(Shape::Rect(_, _)) => "rect",
                         Opt::Some(Shape::Circle(_)) | Opt::Some(Shape::Empty) => "round",
                     }
                 }
                 for o in [Opt::None, Opt::Some(Shape::Circle(0)), Opt::Some(Shape::Rect(2, 2)),
                           Opt::Some(Shape::Rect(2, 3)), Opt::Some(Shape::Empty)] {
                     print(describe(o));
                 }
                 enum Pair { P(int, int) }
                 fn f(p: Pair) -> int {
                     match p {
                         Pair::P(x, 0) | Pair::P(0, x) => x,
                         Pair::P(a, b) if a > b => a - b,
                         Pair::P(_, b) => b * 10,
                     }
                 }
                 print(f(Pair::P(7, 0)) + f(Pair::P(0, 5)) + f(Pair::P(9, 1)) + f(Pair::P(1, 3)));"#
            ),
            "nothing\nnothing\nsquare\nrect\nround\n50\n"
        );
        assert_eq!(
            session(&[
                "enum E { A(int), B }",
                "match E::B { E::A(1 | 2) => 0 }",
                "match E::A(3) { E::A(1 | 2) | E::B => 0, E::A(n) if n > 5 => n, _ => 7 }"
            ]),
            [
                Ok(Value::Unit),
                Err(
                    "1:1: match is not exhaustive: E::A(..=0), E::A(3..), E::B are not covered"
                        .to_string()
                ),
                Ok(Value::Int(7))
            ]
        );
    }

    #[test]
    fn if_let() {
        assert_eq!(
            output(
                r#"enum Shape { Circle(int), Rect(int, int), Empty }
                 enum Opt { Some(Shape), None }
                 fn area(o: Opt) -> int {
                     if let Opt::Some(Shape::Rect(w, h)) = o {
                         w * h
                     } else if let Opt::Some(Shape::Circle(r) | Shape::Rect(r, _)) = o {
                         3 * r * r
                     } else {
                         0
                     }
                 }
                 print(area(Opt::Some(Shape::Rect(2, 3))));
                 print(area(Opt::Some(Shape::Circle(1))) + area(Opt::None));
                 let mut n = 0;
                 for s in [Shape::Empty, Shape::Circle(4), Shape::Rect(1, 1), Shape::Circle(5)] {
                     if let Shape::Empty | Shape::Rect(_, _) = s { continue; }
                     if let Shape::Circle(r) = s { n += r; }
                 }
                 print(n);"#
            ),
            "6\n3\n9\n"
        );
    }

    #[test]
    fn while_let() {
        assert_eq!(
            output(
                r#"enum List { Cons(int, [List]), Nil }
                 fn sum(l: List) -> int {
                     let mut total = 0;
                     let mut rest = l;
                     while let List::Cons(n, tail) = rest {
                         total += n;
                         rest = tail[0];
                     }
                     total
                 }
                 print(sum(List::Cons(1, [List::Cons(2, [List::Cons(3, [List::Nil])])])));
                 let mut i = 0;
                 let mut s = 0;
                 while let 0 | 1 | 2 | 3 | 4 | 5 = i {
                     i += 1;
                     if i == 2 { continue; }
                     if i == 5 { break; }
                     s += match i { n if n > 2 => n * 10, n => n };
                 }
                 print(s);
                 print(i);"#
            ),
            "6\n71\n5\n"
        );
    }

    #[test]
    fn ranges() {
        assert_eq!(
            output(
                r#"fn size(n: int) -> str {
                     match n {
                         ..=-1 => "negative",
                         0 => "zero",
                         1..10 => "small",
                         10..=99 | 1000.. => "big",
                         _ => "hundreds",
                     }
                 }
                 for n in [-5, 0, 9, 10, 500, 5000] { print(size(n)); }
                 let mut s = 0;
                 for i in 1..=10 {
                     if i == 2 { continue; }
                     if i == 5 { break; }
                     s += i;
                 }
                 print(s);
                 for i in 3..=2 { print(i); }"#
            ),
            "negative\nzero\nsmall\nbig\nhundreds\nbig\n8\n"
        );
    }

    #[test]
    fn generics() {
        assert_eq!(
            output(
                r#"struct Stack<T> { items: [T] }
                 impl<T> Stack<T> {
                     fn push(&mut self, x: T) { self.items.push(x); }
                     fn top(&self) -> Option<T> {
                         let n = self.items.len();
                         if n == 0 { Option::None } else { Option::Some(self.items[n - 1]) }
                     }
                 }
                 fn or<T>(o: Option<T>, d: T) -> T {
                     match o { Option::Some(x) => x, Option::None => d }
                 }
                 fn div(a: int, b: int) -> Result<int, str> {
                     if b == 0 { Result::Err("division by zero") } else { Result::Ok(a / b) }
                 }
                 let mut s: Stack<str> = Stack { items: [] };
                 print(s.top());
                 s.push("a");
                 s.push("b");
                 print(or(s.top(), "none"));
                 print(div(7, 2));
                 print(div(7, 0));"#
            ),
            "None\nb\nOk(3)\nErr(\"division by zero\")\n"
        );
    }

    #[test]
    fn bounded_types() {
        assert_eq!(
            output(
                r#"struct Counter<K: Ord> { counts: Map<K, int> }
                 impl<K: Ord> Counter<K> {
                     fn add(&mut self, k: K) {
                         if self.counts.contains(k) { self.counts[k] += 1; } else { self.counts[k] = 1; }
                     }
                 }
                 enum Best<T: Ord> { None, Max(T) }
                 fn best<T: Ord>(a: [T]) -> Best<T> {
                     let mut b: Best<T> = Best::None;
                     for x in a {
                         b = match b { Best::Max(y) if y > x => Best::Max(y), _ => Best::Max(x) };
                     }
                     b
                 }
                 let mut c: Counter<str> = Counter { counts: [:] };
                 for w in "b a b".split(" ") { c.add(w); }
                 print(c);
                 print(best([3, 9, 4]));"#
            ),
            "Counter { counts: [\"a\": 1, \"b\": 2] }\nMax(9)\n"
        );
    }

    #[test]
    fn option_and_result_are_built_in() {
        assert_eq!(
            output(
                r#"fn div(a: int, b: int) -> Result<int, str> {
                     if b == 0 { Result::Err("division by zero") } else { Result::Ok(a / b) }
                 }
                 struct Stack<T> { items: [T] }
                 impl<T> Stack<T> {
                     fn pop(&mut self) -> Option<T> { self.items.pop() }
                 }
                 let mut a = [[1], [2, 3]];
                 print(a[1].pop());
                 let mut n = 0;
                 while let Option::Some(x) = a.pop() { n += x.len(); }
                 print(n);
                 print(a.pop());
                 let mut s = Stack { items: ["a"] };
                 print(s.pop());
                 print(s.pop());
                 print(div(7, 2));
                 print(div(7, 0));"#
            ),
            "Some(3)\n2\nNone\nSome(\"a\")\nNone\nOk(3)\nErr(\"division by zero\")\n"
        );
    }

    #[test]
    fn match_through_reference() {
        assert_eq!(
            output(
                "enum S { A(int), B }
                 impl S {
                     fn get(&self) -> int { match self { S::A(n) => n, S::B => 0 } }
                     fn bump(&mut self) { if let S::A(n) = self { *self = S::A(n + 1); } }
                 }
                 fn count(r: &mut int) { while let 0..=2 = r { *r += 1; } }
                 let mut s = S::A(4);
                 s.bump();
                 print(s.get());
                 let mut x = 0;
                 count(&mut x);
                 print(x);"
            ),
            "5\n3\n"
        );
    }

    #[test]
    fn assignment_expressions() {
        assert_eq!(
            output(
                "let mut total = 0;
                 for n in [1, 2, 3] {
                     match n { 1 => total += 10, _ => total += n }
                 }
                 print(total);
                 let mut x = 0;
                 if total > 10 { x = 1 } else { x = 2 }
                 print(x);
                 let mut a = [[1, 2]];
                 let i = 0;
                 print(a[i][1] *= 3);
                 print(a);"
            ),
            "15\n1\n()\n[[1, 6]]\n"
        );
    }

    #[test]
    fn tuples() {
        assert_eq!(
            output(
                r#"let mut p = (1, (true, [2, 3]));
                 p.1.1[0] = 9;
                 p.0 += 5;
                 print(p);
                 print(p == (6, (true, [9, 3])));
                 let (a, (b, _)) = p;
                 print(a);
                 print(b);
                 fn swap<A, B>(t: (A, B)) -> (B, A) { (t.1, t.0) }
                 print(swap((1, "a")));
                 fn sign(t: (int, bool)) -> str {
                     match t {
                         (0, _) => "zero",
                         (n, true) if n > 0 => "plus",
                         (_, true) => "minus",
                         (_, false) => "off",
                     }
                 }
                 for (i, t) in enumerate([(0, true), (5, true), (-5, true), (5, false)]) {
                     print(i);
                     print(sign(t));
                 }"#
            ),
            "(6, (true, [9, 3]))\ntrue\n6\ntrue\n(\"a\", 1)\n0\nzero\n1\nplus\n2\nminus\n3\noff\n"
        );
    }

    #[test]
    fn type_param_bounds() {
        assert_eq!(
            output(
                r#"fn index_of<T: Eq>(a: [T], x: T) -> Option<int> {
                     for (i, y) in enumerate(a) { if y == x { return Option::Some(i); } }
                     Option::None
                 }
                 print(index_of([3, 5, 7], 7));
                 print(index_of(["a"], "b"));
                 print(index_of([(1, [true]), (1, [false])], (1, [false])));
                 struct Pair<T> { a: T, b: T }
                 impl<T: Eq> Pair<T> { fn same(&self) -> bool { self.a == self.b } }
                 let p = Pair { a: Option::Some(1), b: Option::Some(1) };
                 print(p.same());
                 let q = Pair { a: "x", b: "y" };
                 print(q.same());
                 fn max<T: Ord>(a: [T], first: T) -> T {
                     let mut best = first;
                     for x in a { if x > best { best = x; } }
                     best
                 }
                 print(max([3, 9, 2], 0));
                 print(max(["b", "c", "a"], ""));"#
            ),
            "Some(2)\nNone\nSome(1)\ntrue\nfalse\n9\nc\n"
        );
    }

    #[test]
    fn ordering() {
        assert_eq!(
            output(
                r#"print(false < true);
                 print([1, 2] < [1, 2, 0]);
                 print([2] > [1, 9]);
                 print((1, "b") <= (1, "a"));
                 let e: [int] = [];
                 print(e < [0]);
                 fn max<T: Ord>(a: [T]) -> T {
                     let mut best = a[0];
                     for x in a { if x > best { best = x; } }
                     best
                 }
                 print(max([(1, [true]), (2, []), (2, [false])]));
                 struct P { x: int, y: str }
                 print(P { x: 1, y: "b" } < P { x: 1, y: "c" });
                 enum Size { Small, Big(int) }
                 print(max([Size::Big(1), Size::Small, Size::Big(3), Size::Big(2)]));
                 print(Option::None < Option::Some(0));
                 print(max([Option::Some(1), Option::None]));
                 print(Result::Err(0) > Result::Ok(9));"#
            ),
            "true\ntrue\ntrue\nfalse\ntrue\n(2, [false])\ntrue\nBig(3)\ntrue\nSome(1)\ntrue\n"
        );
    }

    #[test]
    fn one_item_tuples() {
        assert_eq!(
            output(
                r#"let t = (1,);
                 print(t);
                 print(t.0);
                 let (a,) = t;
                 print(a);
                 let u: ((str,),) = (("x",),);
                 print(u);
                 print((1,) < (2,));
                 match t { (1,) => print("one"), _ => print("other") }
                 for (w,) in [("p",)] { print(w); }"#
            ),
            "(1,)\n1\n1\n((\"x\",),)\ntrue\none\np\n"
        );
    }

    #[test]
    fn mut_patterns() {
        assert_eq!(
            output(
                r#"let (mut a, b) = (1, 2);
                 a += b;
                 print(a);
                 for (i, mut w) in enumerate(["x", "y"]) {
                     w += "!";
                     print(w);
                 }
                 match Option::Some(5) {
                     Option::Some(mut n) => {
                         n *= 2;
                         print(n);
                     }
                     Option::None => {}
                 }
                 let o = Option::Some(1);
                 if let Option::Some(mut n) = o { n += 1; print(n); }
                 print(o);"#
            ),
            "3\nx!\ny!\n10\n2\nSome(1)\n"
        );
    }

    #[test]
    fn at_patterns() {
        assert_eq!(
            output(
                r#"fn f(n: int) -> int {
                     match n { d @ 0..=9 => d * 10, m @ (10..=99 | 1000) => m + 1, _ => 0 }
                 }
                 print([f(7), f(42), f(1000), f(500)]);
                 let o = Option::Some((1, "a"));
                 match o {
                     all @ Option::Some((n @ 1, _)) => { print(all); print(n); }
                     _ => {}
                 }
                 if let mut m @ Option::Some(_) = o { m = Option::None; print(m); }
                 let (t @ (a, b), mut c @ _) = ((1, 2), 3);
                 c += a + b;
                 print(t);
                 print(c);"#
            ),
            "[70, 43, 1001, 0]\nSome((1, \"a\"))\n1\nNone\n(1, 2)\n6\n"
        );
    }

    #[test]
    fn self_type() {
        assert_eq!(
            output(
                r#"struct Point<T> { x: T, y: T }
                 impl<T: Ord> Point<T> {
                     fn new(x: T, y: T) -> Self { Self { x: x, y: y } }
                     fn swap(self) -> Self { Self::new(self.y, self.x) }
                     fn max(&self) -> T { if self.x > self.y { self.x } else { self.y } }
                 }
                 enum Shape { Circle(int), Empty }
                 impl Shape {
                     fn all() -> [Self] { [Self::Circle(1), Self::Empty] }
                     fn area(&self) -> int {
                         match self { Self::Circle(r) => 3 * r * r, Self::Empty => 0 }
                     }
                 }
                 let p = Point::new(1, 5);
                 print(p.swap());
                 print(p.max());
                 for s in Shape::all() { print(s.area()); }"#
            ),
            "Point { x: 5, y: 1 }\n5\n3\n0\n"
        );
    }

    #[test]
    fn call_of_any_expression() {
        assert_eq!(
            output(
                r#"fn double(x: int) -> int { x * 2 }
                 fn inc(x: int) -> int { x + 1 }
                 fn pick(up: bool) -> fn(int) -> int { if up { inc } else { double } }
                 struct Op { f: fn(int) -> int }
                 impl Op { fn get(&self) -> fn(int) -> int { self.f } }
                 let fs = [double, inc];
                 print(fs[1](fs[0](5)));
                 print(pick(true)(10));
                 let op = Op { f: double };
                 print((op.f)(1));
                 print(op.get()(2));
                 let t = (inc, 3);
                 print((t.0)(t.1));
                 print((if false { inc } else { double })(4));"#
            ),
            "11\n11\n2\n4\n4\n8\n"
        );
    }

    #[test]
    fn closures() {
        assert_eq!(
            output(
                r#"fn map(a: [int], f: fn(int) -> int) -> [int] {
                     let mut out: [int] = [];
                     for x in a { out.push(f(x)); }
                     out
                 }
                 fn adder(n: int) -> fn(int) -> int { |x: int| x + n }
                 let k = 10;
                 print(map([1, 2, 3], |x: int| x * k));
                 let fs = [adder(1), |x: int| x * x];
                 print(fs[1](fs[0](2)));
                 let sign = |n: int| -> str {
                     if n < 0 { return "minus"; }
                     if n == 0 { "zero" } else { "plus" }
                 };
                 print([sign(-3), sign(0), sign(7)]);
                 let mut total = 0;
                 let get = || total;
                 total += 5;
                 print([get(), total]);
                 print((|a: int| |b: int| a * 100 + b)(1)(2));
                 print(get);"#
            ),
            "[10, 20, 30]\n9\n[\"minus\", \"zero\", \"plus\"]\n[0, 5]\n102\n<closure>\n"
        );
    }

    #[test]
    fn map_and_filter() {
        assert_eq!(
            output(
                r#"let k = 3;
                 print(map([1, 2, 3], |x| x * k));
                 print(filter(["a", "bb", "ccc"], |s| s.len() > 1));
                 print(map(filter([1, 2, 3, 4], |n| n % 2 == 0), |n| (n, n > 2)));
                 let empty: [int] = [];
                 print(map(empty, |x| x));"#
            ),
            "[3, 6, 9]\n[\"bb\", \"ccc\"]\n[(2, false), (4, true)]\n[]\n"
        );
    }

    // Each closure has its own copy, also of a variable that it never reads.
    #[test]
    fn closures_that_only_assign() {
        assert_eq!(
            output(
                r#"let mut n = 1; let mut s = "a"; let (mut a, mut b) = (1, 2);
                 let mut set = || { n = 5; };
                 let mut add = || { n += 1; s += "b"; };
                 let mut swap = || { let mut inner = || { (a, b) = (3, 4); }; inner(); };
                 set(); add(); add(); swap();
                 print((n, s, a, b));"#
            ),
            "(1, \"a\", 1, 2)\n"
        );
    }

    #[test]
    fn closures_returned() {
        assert_eq!(
            output(
                r#"fn adder(n: int) -> fn(int) -> int { |x| x + n }
                 fn curry() -> fn(int) -> fn(int) -> int { |a| |b| a * 10 + b }
                 fn op(c: str) -> fn(int, int) -> int {
                     match c { "+" => |a, b| a + b, _ => |a, b| a * b }
                 }
                 let f: fn(int) -> int = if true { |x| -x } else { adder(1) };
                 print([adder(2)(3), curry()(1)(2), op("*")(3, 4), f(5)]);"#
            ),
            "[5, 12, 12, -5]\n"
        );
    }

    #[test]
    fn generic_functions_as_values() {
        assert_eq!(
            output(
                r#"fn id<T>(x: T) -> T { x }
                 fn same<T: Eq>(a: T, b: T) -> bool { a == b }
                 fn ap(f: fn(int, int) -> bool) -> bool { f(1, 1) }
                 print(map([1, 2], Option::Some));
                 let r: [Result<int, str>] = map([1], Result::Ok);
                 print(r);
                 let fs: [fn(int) -> int] = [id, |x| x + 1];
                 let t: (fn(str) -> Option<str>, bool) = (Option::Some, ap(same));
                 print([fs[0](3), fs[1](3)]);
                 print([(t.0)("a")]);
                 print(t.1);"#
            ),
            "[Some(1), Some(2)]\n[Ok(1)]\n[3, 4]\n[Some(\"a\")]\ntrue\n"
        );
    }

    #[test]
    fn mutable_closures() {
        assert_eq!(
            output(
                r#"fn counter() -> fn mut() -> int {
                     let mut n = 0;
                     || { n += 1; n }
                 }
                 let mut next = counter();
                 print([next(), next(), next()]);
                 // A copy has its own count, as the copy of an array has its
                 // own items.
                 let mut other = next;
                 print([other(), other(), next()]);
                 fn tick(f: &mut fn mut() -> int) -> int { f() }
                 print([tick(&mut next), next()]);
                 struct P { f: fn mut() -> int }
                 let mut p = P { f: counter() };
                 let mut fs = [counter()];
                 print([(p.f)(), (p.f)(), fs[0](), fs[0]()]);
                 // The closure changes its copy of `i`, not `i`.
                 let mut i = 0;
                 print(map(["a", "b"], |s| { i += 1; (i, s) }));
                 print([i, counter()(), counter()()]);"#
            ),
            "[1, 2, 3]\n[4, 5, 4]\n[5, 6]\n[1, 2, 1, 2]\n[(1, \"a\"), (2, \"b\")]\n[0, 1, 1]\n"
        );
    }

    #[test]
    fn array_get() {
        assert_eq!(
            output(
                r#"let mut a = [[1], [2, 3]];
                 print([a.get(0), a.get(1), a.get(2), a.get(-1)]);
                 print([a.get(9223372036854775807), a.get(-9223372036854775807 - 1)]);
                 // A change of the copy does not reach the array.
                 let Some(mut b) = a.get(0) else { panic("none") };
                 b.push(5);
                 print((a, b));
                 fn second(q: &[[int]]) -> Option<int> { q.get(1)?.get(1) }
                 print(second(&a));
                 struct S { a: [str] }
                 let s = S { a: ["x"] };
                 print((s.a.get(0), s.a.get(1).unwrap_or("-")));
                 let none: [int] = [];
                 print((none.get(0), none.get(none.len() - 1)));
                 fn at<T>(a: [T], i: int) -> Option<T> { a.get(i) }
                 print((at([1.5], 0), at("ab".chars(), 1), at([true], 1)));
                 let mut i = 0;
                 while let Some(c) = ['1', '2', 'x'].get(i) && c.is_digit() { i += 1; }
                 print(i);"#
            ),
            "[Some([1]), Some([2, 3]), None, None]\n[None, None]\n\
             ([[1], [2, 3]], [1, 5])\nSome(3)\n(Some(\"x\"), \"-\")\n(None, None)\n\
             (Some(1.5), Some('b'), None)\n2\n"
        );
    }

    #[test]
    fn raw_strings() {
        assert_eq!(
            output(
                r#"let x = 1;
                 print(`{x} "\n"`);
                 print([`{x}\`, "a {`}"` + "`"} b"]);
                 print(`{}`.len());
                 match "\{}" { `{}` => print("same"), _ => print("other") }"#
            ),
            "{x} \"\\n\"\n[\"\\{x}\\\\\", \"a }\\\"` b\"]\n2\nsame\n"
        );
    }

    #[test]
    fn printed_escapes_are_literals() {
        for array in [
            r"['\r', '\0', '\u{1b}', '\u{200b}']",
            r#"["a\r\n\0\u{7f}", "\\u"]"#,
            r#"["\{x}", "\\\{\{}\u{1b}"]"#,
            "['{', '}']",
        ] {
            assert_eq!(output(&format!("print({array});")), format!("{array}\n"));
        }
        assert_eq!(output(r#"let x = 65; print("\\u{x}\u{41}");"#), "\\u65A\n");
    }

    #[test]
    fn chars() {
        assert_eq!(
            output(
                r#"print(['a', '\'', 'ж']);
                 print('a');
                 print(['a' < 'b', 'я' > 'z', 'a' == 'a']);
                 print("héllo".chars());
                 let mut out = "";
                 for c in "héllo" {
                     if c != 'l' { out.push(c); }
                 }
                 print(out);
                 fn kind(c: char) -> str {
                     match c { ' ' | '\t' => "space", '0' => "zero", _ => "other" }
                 }
                 print(map(" 0x".chars(), kind));"#
            ),
            "['a', '\\'', 'ж']\na\n[true, true, true]\n['h', 'é', 'l', 'l', 'o']\nhéo\n[\"space\", \"zero\", \"other\"]\n"
        );
        // `push` changes a copy, as with arrays.
        assert_eq!(
            output(r#"let mut s = "a"; let t = s; s.push('b'); print([s, t]);"#),
            "[\"ab\", \"a\"]\n"
        );
    }

    #[test]
    fn struct_patterns() {
        assert_eq!(
            output(
                r#"struct P { x: int, y: int }
                 struct Pair<A, B> { a: A, b: B }
                 let p = P { x: 1, y: 2 };
                 let P { x, y } = p;
                 let P { y: mut b, .. } = p;
                 b += 10;
                 print([x, y, b, p.y]);
                 fn quadrant(p: P) -> str {
                     match p {
                         P { x: 0, y: 0 } => "origin",
                         P { x: 0, .. } | P { y: 0, .. } => "axis",
                         P { x, y } if x > 0 && y > 0 => "first",
                         _ => "other",
                     }
                 }
                 let ps = [P { x: 0, y: 0 }, P { x: 0, y: 5 }, P { x: 1, y: 1 }, P { x: -1, y: 1 }];
                 print(map(ps, quadrant));
                 for Pair { a, b: (c, d) } in [Pair { a: "s", b: (1, true) }] {
                     print((a, c, d));
                 }
                 if let Pair { a: Option::Some(n), .. } = (Pair { a: Option::Some(3), b: 0 }) {
                     print(n);
                 }
                 impl P {
                     fn sum(self) -> int {
                         let Self { x, y } = self;
                         x + y
                     }
                 }
                 print(p.sum());"#
            ),
            "[1, 2, 12, 2]\n[\"origin\", \"axis\", \"first\", \"other\"]\n(\"s\", 1, true)\n3\n3\n"
        );
    }

    #[test]
    fn named_variant_fields() {
        assert_eq!(
            output(
                r#"enum Shape { Circle(int), Rect { w: int, h: int }, Empty }
                 let r = Shape::Rect { h: 2, w: 3 };
                 print([Shape::Circle(1), r, Shape::Empty]);
                 fn area(s: Shape) -> int {
                     match s {
                         Shape::Circle(r) => 3 * r * r,
                         Shape::Rect { h: 0, .. } => 0,
                         Shape::Rect { w, h } => w * h,
                         Shape::Empty => 0,
                     }
                 }
                 print(map([Shape::Circle(1), r, Shape::Rect { w: 5, h: 0 }, Shape::Empty], area));
                 if let Shape::Rect { w, .. } = r { print(w); }
                 let w = 7;
                 let s = Shape::Rect { w, h: 1 };
                 print([s == Shape::Rect { w: 7, h: 1 }, r < s]);
                 enum Tree<T> { Leaf, Node { left: [Tree<T>], value: T } }
                 print(Tree::Node { left: [Tree::Leaf], value: "x" });
                 impl Shape {
                     fn square(n: int) -> Self { Self::Rect { w: n, h: n } }
                     fn wide(self) -> bool {
                         match self { Self::Rect { w, h } => w > h, _ => false }
                     }
                 }
                 print([Shape::square(2).wide(), r.wide()]);"#
            ),
            "[Circle(1), Rect { w: 3, h: 2 }, Empty]\n[3, 6, 0, 0]\n3\n[true, true]\nNode { left: [Leaf], value: \"x\" }\n[false, true]\n"
        );
    }

    #[test]
    fn irrefutable_let_patterns() {
        assert_eq!(
            output(
                "enum Wrap { Only(int) }
                 enum Shape { Rect { w: int, h: int } }
                 let Wrap::Only(n) = Wrap::Only(5);
                 let Shape::Rect { w, h } = Shape::Rect { w: 2, h: 3 };
                 let pair @ (a, b) = (1, true);
                 let (x, 0..) | (x, ..0) = (7, -1);
                 print([n, w * h, a, x]);
                 print((pair, b));
                 for Wrap::Only(m) in [Wrap::Only(1), Wrap::Only(2)] {
                     print(m);
                 }"
            ),
            "[5, 6, 1, 7]\n((1, true), true)\n1\n2\n"
        );
    }

    #[test]
    fn char_methods() {
        assert_eq!(
            output(
                r#"fn number(s: str) -> int {
                     let mut n = 0;
                     for c in s {
                         if c.is_digit() { n = n * 10 + c.to_int() - '0'.to_int(); }
                     }
                     n
                 }
                 print(number("a12b3"));
                 print(map("a1 ж\t".chars(), |c| (c.is_digit(), c.is_alpha(), c.is_space())));
                 print(['A'.to_int(), 'ж'.to_int()]);
                 print([65.to_char(), (-1).to_char(), 55296.to_char(), 1046.to_char()]);"#
            ),
            "123\n\
             [(false, true, false), (true, false, false), (false, false, true), \
             (false, true, false), (false, false, true)]\n\
             [65, 1078]\n\
             [Some('A'), None, None, Some('Ж')]\n"
        );
    }

    #[test]
    fn ints_in_other_bases() {
        assert_eq!(
            output(
                "const M: int = 0b11;
                 print([1_000, 0xff, 0o17, M, -0x8000000000000000]);
                 print(\"{0xff}\" + 0x1f.to_str());
                 match 0x41 { M => print(1), 0x00..=0x7f => print(2), _ => print(3) }
                 match -5 { -0x5 => print(4), _ => print(5) }"
            ),
            "[1000, 255, 15, 3, -9223372036854775808]\n25531\n2\n4\n"
        );
    }

    #[test]
    fn floats() {
        let input = r#"print([7.0 / 2.0, 3.0, 0.1 + 0.2, 1.0 - 3.0, 2.0 * 1.5, -5.5 % 2.0]);
            print([100000000000000000000.0, 0.0000001]);
            let t = ((1, 2.5), 3); print(t.0.1);
            let mut a = [2.5, -1.0, 0.5]; a.sort(); print(a);
            let mut m = [0.0: "a", 0.5: "b"]; m[-0.0] = "z"; print(m);
            let mut x = 9.0; x *= 2.0; x /= 4.0; print("{x} {-0.0 == 0.0} {1.5 < 2.5}");"#;
        assert_eq!(
            output(input),
            "[3.5, 3.0, 0.30000000000000004, -2.0, 3.0, -1.5]\n\
             [100000000000000000000.0, 0.0000001]\n\
             2.5\n[-1.0, 0.5, 2.5]\n[0.0: \"z\", 0.5: \"b\"]\n4.5 true true\n"
        );
    }

    #[test]
    fn float_conversions() {
        let input = r#"print([2.7.to_int(), (-2.7).to_int(), (-0.5).to_int()]);
            print([1.to_float(), 9007199254740993.to_float()]);
            print(3.0.to_str() + "|" + (-0.1).to_str());
            print((-9223372036854775808.0).to_int());
            for s in ["1.5", "-2", "+0.5", "007.0"] { print(s.to_float()); }
            for s in ["1.5e3", "-1E+2", "25e-1", "1e-400"] { print(s.to_float()); }"#;
        assert_eq!(
            output(input),
            "[2, -2, 0]\n[1.0, 9007199254740992.0]\n3.0|-0.1\n-9223372036854775808\n\
             Some(1.5)\nSome(-2.0)\nSome(0.5)\nSome(7.0)\n\
             Some(1500.0)\nSome(-100.0)\nSome(2.5)\nSome(0.0)\n"
        );
        let huge = "9".repeat(400);
        for s in [
            "", "-", ".", "1.", ".5", "1e", "e5", "1.e5", "1e+-5", "1e5.0", "1e5e5", "1 e5",
            "1e400", "nan", "inf", " 1.5", "1.5.0", "--1", "1.-5", &huge,
        ] {
            assert_eq!(
                output(&format!("print(\"{s}\".to_float());")),
                "None\n",
                "{s}"
            );
        }
        for x in ["9223372036854775808.0", "(-9223372036854777856.0)"] {
            let message = error(&format!("{x}.to_int()"));
            assert!(message.ends_with(": integer overflow"), "{x}: {message}");
        }
    }

    #[test]
    fn float_math() {
        let input = r#"for x in [2.5, -2.5, 2.4, 3.0] {
                print([x.floor(), x.ceil(), x.round(), x.abs()]);
            }
            print([2.0.sqrt(), 9.0.sqrt(), 0.0.sqrt(), (-0.0).sqrt()]);
            print([(-7).abs(), 7.abs(), 0.abs(), 9223372036854775807.abs()]);
            print([-2.5.floor(), (-0.0).abs()]);"#;
        assert_eq!(
            output(input),
            "[2.0, 3.0, 3.0, 2.5]\n[-3.0, -2.0, -3.0, 2.5]\n[2.0, 3.0, 2.0, 2.4]\n\
             [3.0, 3.0, 3.0, 3.0]\n[1.4142135623730951, 3.0, 0.0, -0.0]\n\
             [7, 7, 0, 9223372036854775807]\n[-2.0, 0.0]\n"
        );
        assert_eq!(
            error("(-1.0).sqrt()"),
            "1:8: square root of a negative number"
        );
        assert_eq!(
            error("(-9223372036854775808).abs()"),
            "1:24: integer overflow"
        );
    }

    // The last digit of these results is not the same on every system.
    #[test]
    fn math_functions() {
        let input = r#"let pi = 3.141592653589793;
            let show = |a: [float]| for x in a { print("{x:.9}"); };
            show([(pi / 6.0).sin(), (pi / 3.0).cos(), (pi / 4.0).tan()]);
            show([1.0.asin() - pi / 2.0, (-1.0).acos() - pi, 1.0.atan() - pi / 4.0]);
            show([1.0.exp(), 0.0.exp(), 1.0.exp().ln(), (-1000.0).exp()]);
            show([1024.0.log2(), 1000.0.log10(), 0.001.log10()]);
            show([1.0.atan2(-1.0) / pi, (-1.0).atan2(-1.0) / pi, 0.0.atan2(0.0)]);
            show([2.0.pow(0.5), 2.0.pow(-1.0), (-2.0).pow(3.0), -2.0.pow(2.0), 0.0.pow(0.0)]);"#;
        assert_eq!(
            output(input).lines().collect::<Vec<_>>(),
            [
                "0.500000000",
                "0.500000000",
                "1.000000000",
                "0.000000000",
                "0.000000000",
                "0.000000000",
                "2.718281828",
                "1.000000000",
                "1.000000000",
                "0.000000000",
                "10.000000000",
                "3.000000000",
                "-3.000000000",
                "0.750000000",
                "-0.750000000",
                "0.000000000",
                "1.414213562",
                "0.500000000",
                "-8.000000000",
                "-4.000000000",
                "1.000000000",
            ]
        );
    }

    #[test]
    fn math_errors() {
        let logarithm = "logarithm of a number that is not positive";
        for (input, message) in [
            ("0.0.ln()", logarithm),
            ("(-0.0).log2()", logarithm),
            ("(-1.0).log10()", logarithm),
            ("2.0.asin()", "asin needs a number from -1 to 1, got 2.0"),
            (
                "(-1.5).acos()",
                "acos needs a number from -1 to 1, got -1.5",
            ),
            ("1000.0.exp()", "float overflow"),
            ("10.0.pow(400.0)", "float overflow"),
            ("(-8.0).pow(0.5)", "fractional power of a negative number"),
            ("0.0.pow(-1.0)", "division by zero"),
        ] {
            let found = error(input);
            let (_, found) = found.split_once(": ").unwrap();
            assert_eq!(found, message, "{input}");
        }
        assert_eq!(
            error("1.0 + 2.0.asin()"),
            "1:11: asin needs a number from -1 to 1, got 2.0"
        );
    }

    #[test]
    fn float_errors() {
        assert_eq!(error("1.0 / 0.0"), "1:5: division by zero");
        assert_eq!(error("0.0 % -0.0"), "1:5: division by zero");
        let grow = "let mut x = 10.0; while true { x *= x; }";
        assert_eq!(error(grow), "1:34: float overflow");
        let shrink = "let mut x = -10.0; while true { x = x * 10.0; }";
        assert_eq!(error(shrink), "1:39: float overflow");
    }

    #[test]
    fn option_and_result_methods() {
        let vars = "let some = Option::Some(4); let none: Option<int> = Option::None;
            let ok: Result<int, str> = Result::Ok(4);
            let err: Result<int, str> = Result::Err(\"bad\");";
        for code in [
            "some.is_some() && !none.is_some() && none.is_none() && !some.is_none()",
            "some.unwrap() == 4 && some.expect(\"a\") == 4",
            "some.unwrap_or(1) == 4 && none.unwrap_or(1) == 1",
            "some.map(|x| \"{x}\") == Option::Some(\"4\")",
            "none.map(|x| x + 1) == Option::None",
            "some.and_then(|x| Option::Some(x > 3)) == Option::Some(true)",
            "some.and_then(|_| none) == none && none.and_then(|_| some) == none",
            "some.ok_or(\"bad\") == ok && none.ok_or(\"bad\") == err",
            "ok.is_ok() && !err.is_ok() && err.is_err() && !ok.is_err()",
            "ok.unwrap() == 4 && ok.expect(\"a\") == 4",
            "ok.unwrap_or(1) == 4 && err.unwrap_or(1) == 1",
            "ok.map(|x| x > 3) == Result::Ok(true) && err.map(|x| x + 1) == err",
            "ok.and_then(|x| Result::Ok(x + 1)) == Result::Ok(5)",
            "ok.and_then(|_| err) == err && err.and_then(|_| ok) == err",
            "ok.map_err(|e| e.len()) == Result::Ok(4)",
            "err.map_err(|e| e.len()) == Result::Err(3)",
            "ok.ok() == some && err.ok() == none",
        ] {
            assert_eq!(
                output(&format!("{vars} print({code});")),
                "true\n",
                "{code}"
            );
        }
        for (code, message) in [
            ("none.unwrap();", "4:6: unwrap of None"),
            ("none.expect(\"no {some}\");", "4:6: no Some(4)"),
            ("err.unwrap();", "4:5: unwrap of Err: bad"),
            ("err.expect(\"config\");", "4:5: config: bad"),
            ("some.map(|x| x / 0);", "4:16: division by zero"),
            (
                "fn f(o: Option<int>) -> int { 1 + o.unwrap() } f(none);",
                "4:37: unwrap of None",
            ),
        ] {
            assert_eq!(error(&format!("{vars}\n{code}")), message, "{code}");
        }
        let twice = "fn twice(s: str) -> Result<int, str> {
                 let n = s.to_int().ok_or(\"bad number: {s}\")?;
                 Result::Ok(n * 2)
             }
             print((twice(\"4\"), twice(\"x\")));";
        assert_eq!(output(twice), "(Ok(8), Err(\"bad number: x\"))\n");
    }

    #[test]
    fn panic_stops_the_program() {
        for (input, message) in [
            ("let x = 5; panic(\"bad {x}\"); print(1);", "1:12: bad 5"),
            ("fn f() -> int { panic(\"a\") } 1 + f()", "1:17: a"),
            ("panic(panic(\"a\"))", "1:7: a"),
            (
                "for x in [1, 2] { if x == 2 { panic(\"{x}\"); } }",
                "1:31: 2",
            ),
        ] {
            assert_eq!(error(input), message, "{input}");
        }
        let hidden = "fn panic(n: int) -> int { n } print(panic(3));";
        assert_eq!(output(hidden), "3\n");
    }

    #[test]
    fn exit_stops_the_program() {
        for (input, kind) in [
            ("exit(0); print(1);", RuntimeErrorKind::Exit(0)),
            (
                "fn f() -> int { loop { exit(255); } } print(1 + f());",
                RuntimeErrorKind::Exit(255),
            ),
            ("exit(256);", RuntimeErrorKind::BadExitCode(256)),
            ("exit(-1);", RuntimeErrorKind::BadExitCode(-1)),
        ] {
            let (result, out) = run(input);
            assert_eq!(result.unwrap_err().kind, kind, "{input}");
            assert_eq!(out, "", "{input}");
        }
        let hidden = "fn exit(n: int) -> int { n } print(exit(3));";
        assert_eq!(output(hidden), "3\n");
    }

    #[derive(Clone, Default)]
    struct Shared(Rc<std::cell::RefCell<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn eprint_writes_to_the_error_stream() {
        let source = r#"print(1); eprint([1, 2]); eprint("a"); print(2);"#;
        let program = Parser::new(tokenize(source).unwrap()).parse().unwrap();
        let mut out = Vec::new();
        let errors = Shared::default();
        let mut vm = Vm::new(&mut out);
        vm.errors = Box::new(errors.clone());
        let (env, scope) = prelude::load(&mut vm);
        let checked = check(&program, &env);
        vm.run(&compile(&program, &checked.resolved, &scope))
            .unwrap();
        assert_eq!(out, b"1\n2\n");
        assert_eq!(*errors.0.borrow(), b"[1, 2]\na\n");
    }

    #[test]
    fn program_args() {
        let source = r#"let mut a = args(); a.push("c"); print(a); print(args().len());"#;
        let program = Parser::new(tokenize(source).unwrap()).parse().unwrap();
        let mut out = Vec::new();
        let mut vm = Vm::new(&mut out).args(&["a".to_string(), "b c".to_string()]);
        let (env, scope) = prelude::load(&mut vm);
        let checked = check(&program, &env);
        assert_eq!(checked.errors, []);
        let result = vm.run(&compile(&program, &checked.resolved, &scope));
        assert_eq!(result, Ok(Value::Unit));
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "[\"a\", \"b c\", \"c\"]\n2\n"
        );
        assert_eq!(output("print(args());"), "[]\n");
    }

    #[test]
    fn read_line() {
        let input = r#"let mut n = 0;
            while let Option::Some(line) = read_line() { n += 1; print("{n} [{line}]"); }
            print(read_line());"#;
        let (result, out) = run_reading(input, "a\r\n\nb c\nd".as_bytes());
        assert_eq!(result, Ok(Value::Unit));
        assert_eq!(out, "1 [a]\n2 []\n3 [b c]\n4 [d]\nNone\n");
        assert_eq!(output("print(read_line());"), "None\n");
        let (result, out) = run_reading("print(1); read_line()", &b"\xff\n"[..]);
        assert_eq!(
            result.map_err(|e| e.to_string()),
            Err("1:11: cannot read input: invalid data".to_string())
        );
        assert_eq!(out, "1\n");
    }

    #[test]
    fn break_in_an_argument_of_a_file_function() {
        for name in ["write_file", "append_file", "rename"] {
            let value = "if true { break 5 } else { \"\" }";
            let input = format!("print(1 + loop {{ let _ = {name}(\"a\", {value}); }});");
            assert_eq!(output(&input), "6\n", "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_to_folders() {
        let dir = std::env::temp_dir().join(format!("rock-links-{}", std::process::id()));
        fs::create_dir_all(dir.join("real")).unwrap();
        fs::write(dir.join("real/kept"), "").unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        let input = r#"let link = "{dir}/link";
            print((is_dir(link), list_dir(link)));
            print((remove_dir(link).is_err(), is_dir(link)));
            print((rename(link, "{dir}/l"), rename("{dir}/l", link), exists("{dir}/real")));
            print((rename("{dir}/real", "{dir}/r"), exists(link), rename("{dir}/r", "{dir}/real")));
            print((remove_file(link), is_dir(link), list_dir("{dir}/real")));"#;
        let shown = dir.display().to_string();
        assert_eq!(
            output(&input.replace("{dir}", &shown)),
            "(true, Ok([\"kept\"]))\n(true, true)\n(Ok(()), Ok(()), true)\n\
             (Ok(()), false, Ok(()))\n(Ok(()), false, Ok([\"kept\"]))\n"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn files() {
        let dir = std::env::temp_dir().join(format!("rock-files-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("bad"), b"\xff").unwrap();
        let shown = dir.display();
        let program = |code: &str| format!("let dir = \"{shown}\";\n{code}");
        fs::write(dir.join("a"), "x\r\n\u{e9}\n").unwrap();
        let input = r#"let a = "{dir}/a";
            print(read_file(a).unwrap().bytes());
            print(write_file(a, "y\n"));
            print(read_file(a));
            fn copy(from: str, to: str) -> Result<(), str> { write_file(to, read_file(from)?) }
            print(copy(a, "{dir}/b"));
            print(copy("{dir}/no", a).is_err());
            write_file(a, "").unwrap();
            print(read_file(a));
            print(read_file("{dir}/b"));"#;
        assert_eq!(
            output(&program(input)),
            r#"[120, 13, 10, 195, 169, 10]
Ok(())
Ok("y\n")
Ok(())
true
Ok("")
Ok("y\n")
"#
        );
        fs::create_dir_all(dir.join("sub/deep")).unwrap();
        let input = r#"let log = "{dir}/sub/log";
            for i in 1..3 { append_file(log, "{i}\n").unwrap(); }
            print(read_file(log));
            append_file(log, "").unwrap();
            write_file(log, "x").unwrap();
            append_file(log, "y").unwrap();
            print(read_file(log));
            write_file("{dir}/sub/B", "").unwrap();
            write_file("{dir}/sub/.a", "").unwrap();
            print(list_dir("{dir}/sub"));
            print(list_dir("{dir}/sub/deep"));
            print((is_dir(dir), is_dir("{dir}/sub/"), is_dir(log), is_dir("{dir}/no"), is_dir("")));"#;
        assert_eq!(
            output(&program(input)),
            "Ok(\"1\\n2\\n\")\nOk(\"xy\")\n\
             Ok([\".a\", \"B\", \"deep\", \"log\"])\nOk([])\n\
             (true, true, false, false, false)\n"
        );
        let input = r#"let made = "{dir}/new/in";
            print((make_dir(made), make_dir(made), is_dir(made)));
            write_file("{made}/f", "").unwrap();
            print((remove_dir(made).is_err(), list_dir(made)));
            print((remove_file("{made}/f"), list_dir(made)));
            print((remove_dir(made), list_dir("{dir}/new")));"#;
        assert_eq!(
            output(&program(input)),
            "(Ok(()), Ok(()), true)\n(true, Ok([\"f\"]))\n\
             (Ok(()), Ok([]))\n(Ok(()), Ok([]))\n"
        );
        let input = r#"let (old, new) = ("{dir}/new/old", "{dir}/new/new");
            write_file(old, "1").unwrap();
            write_file(new, "2").unwrap();
            print((exists(old), rename(old, new), exists(old), read_file(new)));
            make_dir("{dir}/moved/in").unwrap();
            print((rename(new, "{dir}/moved/in/f"), rename("{dir}/moved", new)));
            print((read_file("{new}/in/f"), exists(new), exists("{dir}/moved"), exists("")));
            print((remove_file("{new}/in/f"), remove_dir("{new}/in"), remove_dir(new)));"#;
        assert_eq!(
            output(&program(input)),
            "(true, Ok(()), false, Ok(\"1\"))\n(Ok(()), Ok(()))\n\
             (Ok(\"1\"), true, false, false)\n(Ok(()), Ok(()), Ok(()))\n"
        );
        // What follows the path comes from the system.
        for (code, start) in [
            ("read_file(\"{dir}/no\")", "cannot read '{dir}/no': "),
            ("read_file(dir)", "cannot read '{dir}': "),
            ("read_file(\"{dir}/bad\")", "cannot read '{dir}/bad': "),
            (
                "write_file(\"{dir}/no/a\", \"\")",
                "cannot write '{dir}/no/a': ",
            ),
            ("write_file(dir, \"\")", "cannot write '{dir}': "),
            ("append_file(dir, \"\")", "cannot write '{dir}': "),
            (
                "append_file(\"{dir}/no/a\", \"\")",
                "cannot write '{dir}/no/a': ",
            ),
            (
                "rename(\"{dir}/no\", \"{dir}/b\")",
                "cannot rename '{dir}/no' to '{dir}/b': ",
            ),
            (
                "rename(\"{dir}/a\", \"{dir}/no/b\")",
                "cannot rename '{dir}/a' to '{dir}/no/b': ",
            ),
            (
                "rename(\"{dir}/a\", \"{dir}/new\")",
                "cannot rename '{dir}/a' to '{dir}/new': ",
            ),
            ("make_dir(\"{dir}/a\")", "cannot make '{dir}/a': "),
            ("make_dir(\"{dir}/a/b\")", "cannot make '{dir}/a/b': "),
            ("remove_file(\"{dir}/no\")", "cannot remove '{dir}/no': "),
            ("remove_file(\"{dir}/new\")", "cannot remove '{dir}/new': "),
            ("remove_dir(\"{dir}/no\")", "cannot remove '{dir}/no': "),
            ("remove_dir(\"{dir}/a\")", "cannot remove '{dir}/a': "),
            ("list_dir(\"{dir}/no\")", "cannot list '{dir}/no': "),
            ("list_dir(\"{dir}/a\")", "cannot list '{dir}/a': "),
        ] {
            let start = start.replace("{dir}", &shown.to_string());
            let check = format!("match {code} {{ Result::Ok(_) => \"\", Result::Err(e) => e }}");
            let message = output(&program(&format!("print({check});")));
            assert!(message.starts_with(&start), "{code}: {message}");
            let error = error(&program(&format!("{code}.unwrap();")));
            let at = format!("2:{}: unwrap of Err: {start}", code.len() + 2);
            assert!(error.starts_with(&at), "{code}: {error}");
        }
        let hidden = "fn read_file(n: int) -> int { n } fn is_dir() -> int { 4 }
            let list_dir = |n| n; print((read_file(3), is_dir(), list_dir(5)));";
        assert_eq!(output(hidden), "(3, 4, 5)\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn try_operator() {
        let input = r#"fn sum(a: str, b: str) -> Option<int> { Option::Some(a.to_int()? + b.to_int()?) }
            fn first(m: Map<str, [str]>, k: str) -> Option<int> { Option::Some(m.get(k)?[0].len()) }
            fn parse(s: str) -> Result<int, str> {
                match s.to_int() { Option::Some(n) => Result::Ok(n), Option::None => Result::Err("bad " + s) }
            }
            fn all(xs: [str]) -> Result<int, str> {
                let mut t = 0;
                for x in xs { t += parse(x)?; }
                Result::Ok(-parse("1")? + t)
            }
            let c = |s: str| Option::Some(s.to_int()? * 2);
            print([sum("1", "2"), sum("1", "x"), sum("y", "z"), c("4"), c("")]);
            print([first(["a": ["xyz"]], "a"), first(["a": ["xyz"]], "b")]);
            print([all(["1", "2"]), all(["1", "x", "y"]), all([])]);"#;
        assert_eq!(
            output(input),
            "[Some(3), None, None, Some(8), None]\n[Some(3), None]\n[Ok(2), Err(\"bad x\"), Ok(-1)]\n"
        );
    }

    #[test]
    fn formats() {
        for (code, text) in [
            ("3.14159:.2", "3.14"),
            ("2.0:.3", "2.000"),
            ("7:3", "  7"),
            ("7:<3", "7  "),
            ("7:03", "007"),
            ("-5:04", "-005"),
            ("-1.5:07.2", "-001.50"),
            ("1234:2", "1234"),
            ("1.5:6", "   1.5"),
            ("\"ab\":4", "ab  "),
            ("\"ab\":>4", "  ab"),
            ("'c':2", "c "),
            ("true:5", "true "),
            ("255:x", "ff"),
            ("255:X", "FF"),
            ("8:o", "10"),
            ("5:b", "101"),
            ("0:b", "0"),
            ("255:4x", "  ff"),
            ("255:<4X", "FF  "),
            ("5 & 0b111:08b", "00000101"),
            ("-255:x", "-ff"),
            ("-255:06x", "-000ff"),
            ("-9223372036854775808:x", "-8000000000000000"),
            ("[1, 2]:>8", "  [1, 2]"),
            ("Some(1):8", "Some(1) "),
            ("\"\u{436}\u{436}\":>3", " \u{436}\u{436}"),
            // A half goes away from zero, but only a half.
            ("0.5:.0", "1"),
            ("2.5:.0", "3"),
            ("-2.5:.0", "-3"),
            ("0.125:.2", "0.13"),
            ("0.375:.2", "0.38"),
            ("0.625:.2", "0.63"),
            ("1.005:.2", "1.00"),
            ("0.49999999999999994:.0", "0"),
            ("1.5:.0", "2"),
            ("9.5:.0", "10"),
            ("-0.25:.1", "-0.3"),
            ("2251799813685248.5:.0", "2251799813685249"),
            ("1125899906842624.25:.1", "1125899906842624.3"),
            ("-140737488355328.125:.2", "-140737488355328.13"),
            ("4503599627370497.5:.0", "4503599627370498"),
            ("9007199254740993.0:.1", "9007199254740992.0"),
            ("-0.001:.2", "0.00"),
            ("-0.001:06.2", "000.00"),
            ("0.1:.20", "0.10000000000000000555"),
            ("6.022e23:e", "6.022e23"),
            ("1000.0:e", "1e3"),
            ("-0.0015:e", "-1.5e-3"),
            ("0.0:e", "0e0"),
            ("5e-324:e", "5e-324"),
            ("6.022e23:12e", "    6.022e23"),
            ("6.022e23:<12e", "6.022e23    "),
            ("-0.0015:010.2e", "-001.50e-3"),
            ("0.0:.2e", "0.00e0"),
            ("-0.0:.1e", "0.0e0"),
            ("9.996:.2e", "1.00e1"),
            ("1.25:.1e", "1.3e0"),
            ("-1.25:.1e", "-1.3e0"),
            ("1.75:.1e", "1.8e0"),
            ("2.5:.0e", "3e0"),
            ("9.5:.0e", "1e1"),
            ("1.35:.1e", "1.4e0"),
            ("1.005:.2e", "1.00e0"),
            ("1125899906842624.25:.16e", "1.1258999068426243e15"),
        ] {
            let input = format!("print(\"{{{code}}}|\");");
            assert_eq!(output(&input), format!("{text}|\n"), "{code}");
        }
        assert_eq!(
            output(
                "fn show<T>(t: T) -> str { \"{t:4}|\" } print(show(1) + show(\"a\"));
                 fn half(x: &float) -> str { \"{*x / 2.0:.1}{*x:5}\" } let x = 3.0; print(half(&x));
                 for i in 0..2 { print(\"{if i == 1 { break } else { i }:3}\"); } print(\"{1:2}{2:2}\");"
            ),
            "   1|a   |\n1.5  3.0\n  0\n 1 2\n"
        );
    }

    #[test]
    fn interpolation_writes_as_print() {
        let input = r#"let s = "hi"; let m = ["a": 1, "b": 22];
            for (k, v) in m { print("{k}={v}"); }
            print("{s} {[s]} {(1, 'c', "x")} {m} {m["a"] + 1} {true} {'z'} {"{s}!"}");
            print("\{s} } {s.len()}");"#;
        assert_eq!(
            output(input),
            "a=1\nb=22\nhi [\"hi\"] (1, 'c', \"x\") [\"a\": 1, \"b\": 22] 2 true z hi!\n{s} } 2\n"
        );
        let x = r#"let x = [Option::Some(1)]; print("{x}"); print(x);"#;
        let [a, b] = output(x)
            .lines()
            .map(String::from)
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn to_str() {
        assert_eq!(
            output(
                r#"print((-12).to_str() + "|" + 'ж'.to_str() + "|" + 0.to_str()); print(['\n'.to_str()]); print(true.to_str() + (1 > 2).to_str());"#
            ),
            "-12|ж|0\n[\"\\n\"]\ntruefalse\n"
        );
        let input = r#"let mut out = ""; for (k, v) in ["a": 1, "b": 22] { out = out + k + "=" + v.to_str() + ";"; } out"#;
        assert_eq!(vm(input), Ok(Value::str("a=1;b=22;")));
    }

    #[test]
    fn range_values() {
        assert_eq!(
            output(
                r#"let r = 1..4;
                 print([r, 0..=2, 5..1]);
                 for i in r { print(i); }
                 print([r.len(), (0..=3).len(), (5..1).len()]);
                 print([r.contains(1), r.contains(4), (1..=4).contains(4)]);
                 let a = [10, 20, 30, 40];
                 print([a[r], a[1..=2]]);
                 print("héllo"[0..3]);
                 fn sum(r: Range) -> int {
                     let mut t = 0;
                     for i in r { t += i; }
                     t
                 }
                 print(sum(1..=10));
                 print([r == (1..4), r == (1..=4)]);
                 print(map([1, 2], |k| 0..k));"#
            ),
            "[1..4, 0..=2, 5..1]\n1\n2\n3\n[3, 4, 0]\n[true, false, true]\n\
             [[20, 30, 40], [20, 30]]\nhé\n55\n[true, false]\n[0..1, 0..2]\n"
        );
        // The counter stops at the greatest int, and an end at the least
        // one leaves nothing.
        assert_eq!(
            output(
                "let n = 9223372036854775807;
                 let mut c = 0;
                 for _ in n - 2..=n { c += 1; }
                 for _ in 0..-n - 1 { c += 10; }
                 print(c);"
            ),
            "3\n"
        );
    }

    #[test]
    fn array_methods() {
        assert_eq!(
            output(
                r#"let mut a = [3, 1, 2];
                 a.sort();
                 print(a);
                 a.reverse();
                 print(a);
                 print([a.contains(2), a.contains(5), [[1, 2], [1]].contains([1])]);
                 let mut w = ["b", "a", "c"];
                 w.sort();
                 let e: [str] = [];
                 print([w.join(", "), e.join(","), ["x"].join(",")]);
                 let mut ps = [(2, "x"), (1, "y"), (2, "a")];
                 ps.sort();
                 print(ps);
                 struct P { a: [int] }
                 let mut p = P { a: [2, 1] };
                 p.a.sort();
                 print(p.a);"#
            ),
            "[1, 2, 3]\n[3, 2, 1]\n[true, false, true]\n[\"a, b, c\", \"\", \"x\"]\n\
             [(1, \"y\"), (2, \"a\"), (2, \"x\")]\n[1, 2]\n"
        );
    }

    #[test]
    fn strings_to_ints_in_other_bases() {
        for (code, text) in [
            ("\"ff\".to_int(16)", "Some(255)"),
            ("\"Ff\".to_int(16)", "Some(255)"),
            ("\"-101\".to_int(2)", "Some(-5)"),
            ("\"+zz\".to_int(36)", "Some(1295)"),
            ("\"12\".to_int(10)", "Some(12)"),
            (
                "\"-8000000000000000\".to_int(16)",
                "Some(-9223372036854775808)",
            ),
            ("\"8000000000000000\".to_int(16)", "None"),
            ("\"2\".to_int(2)", "None"),
            ("\"0xff\".to_int(16)", "None"),
            ("\"f_f\".to_int(16)", "None"),
            ("\" f\".to_int(16)", "None"),
            ("\"\".to_int(16)", "None"),
            ("\"-\".to_int(16)", "None"),
            ("\"{-7:b}\".to_int(2)", "Some(-7)"),
        ] {
            assert_eq!(
                output(&format!("print({code});")),
                format!("{text}\n"),
                "{code}"
            );
        }
        assert_eq!(
            output(
                "let mut a = [\"7\", \"11\"]; let r = &a; let b = 8;
                 print((r[1].to_int(b + 1), { let k = 3; a[1].to_int(k) }));"
            ),
            "(Some(10), Some(4))\n"
        );
        for base in ["1", "37", "-16", "4294967312"] {
            assert_eq!(
                error(&format!("\"1\".to_int({base});")),
                format!("1:5: to_int needs a base from 2 to 36, got {base}")
            );
        }
    }

    #[test]
    fn string_methods() {
        assert_eq!(
            output(
                r#"let line = "  12, -3 ,x,+7  ";
                 print(line.trim());
                 print(line.split(","));
                 print(map(line.split(","), |p| p.trim().to_int()));
                 print(["abc".contains("bc"), "abc".contains("d"), "abc".contains("")]);
                 print(["a--b--".split("--"), "".split(",")]);
                 print(["9223372036854775808".to_int(), "".to_int(), " 1".to_int()]);"#
            ),
            "12, -3 ,x,+7\n[\"  12\", \" -3 \", \"x\", \"+7  \"]\n\
             [Some(12), Some(-3), None, Some(7)]\n[true, false, true]\n\
             [[\"a\", \"b\", \"\"], [\"\"]]\n[None, None, None]\n"
        );
    }

    #[test]
    fn upper_and_lower_case() {
        assert_eq!(
            output(
                r#"let s = "Straße, ёж 1";
                 print([s.to_upper(), s.to_lower(), s, "".to_upper()]);
                 print("ΟΔΟΣ".to_lower());
                 print(['ж'.to_upper(), 'Ж'.to_lower(), '1'.to_upper(), 'a'.to_lower()]);
                 print(['ß'.to_upper(), 'İ'.to_lower(), 'Σ'.to_lower()]);
                 let r = &s;
                 print(r.to_upper());"#
            ),
            "[\"STRASSE, ЁЖ 1\", \"straße, ёж 1\", \"Straße, ёж 1\", \"\"]\n\
             οδος\n\
             ['Ж', 'ж', '1', 'a']\n\
             ['ß', 'İ', 'σ']\n\
             STRASSE, ЁЖ 1\n"
        );
    }

    #[test]
    fn nested_declarations() {
        assert_eq!(
            output(
                "fn area(w: int, h: int) -> int {
                     struct Rect { w: int, h: int }
                     impl Rect { fn area(&self) -> int { self.w * self.h } }
                     let r = Rect { w, h };
                     print(r);
                     r.area()
                 }
                 fn kind(n: int) -> str {
                     enum Kind { Small, Big }
                     let k = if n < 10 { Kind::Small } else { Kind::Big };
                     match k { Kind::Small => \"small\", Kind::Big => \"big\" }
                 }
                 let f = { fn twice(x: int) -> int { x * 2 } twice };
                 print([area(2, 3), f(4)]);
                 print(f);
                 print([kind(1), kind(12)]);"
            ),
            "Rect { w: 2, h: 3 }\n[6, 8]\n<fn twice>\n[\"small\", \"big\"]\n"
        );
        assert_eq!(
            session(&[
                "let a = { fn h() -> int { 1 } h };",
                "let b = { fn h() -> int { 2 } h };",
                "a() * 10 + b()",
            ])[2],
            Ok(Value::Int(12))
        );
    }

    #[test]
    fn written_references() {
        assert_eq!(
            output(
                "struct P { x: int } struct W { r: &P }
                 impl P { fn show(&self) -> str { \"{self}\" } }
                 fn first(a: &[int]) -> &int { &a[0] }
                 fn show<T>(t: &T) { print(t); print(\"{t:4}|\"); }
                 let a = [7, 8]; let r = &a; print(r); print(\"{r} {r[0]:2} {first(&a):03} {&a}\");
                 let x = 1.5; let y = &x; print(\"{y:.2} {y:5} {*y}\");
                 let p = P { x: 1 }; let w = W { r: &p }; print(w.r); print(\"{w.r} {p.show()}\");
                 show(&\"ab\"); show(&12);
                 let c = |v| print(\"{v}\"); c(&3);
                 let mut n = 1; let m = &mut n; print(m); *m = 2; print(\"{m}\"); print(n);"
            ),
            "[7, 8]\n[7, 8]  7 007 [7, 8]\n1.50   1.5 1.5\nP { x: 1 }\nP { x: 1 } P { x: 1 }\n\
             ab\nab  |\n12\n  12|\n3\n1\n2\n2\n"
        );
    }

    #[test]
    fn loops_over_references() {
        assert_eq!(
            output(
                "struct W { r: &[int] }
                 fn grow(a: &mut [int]) { for x in a { a.push(x * 10); } }
                 fn tail(a: &[[int]]) -> &[int] { &a[1] }
                 let mut a = [1, 2]; grow(&mut a); let r = &a; for x in r { print(x); }
                 let m = [\"a\": 1]; let q = &m; for (k, v) in q { print(\"{k}{v}\"); }
                 let s = \"hi\"; let t = &s; for c in t { print(c); }
                 let n = 0..=1; let u = &n; for i in u { print(i); }
                 let w = W { r: &a }; for x in w.r { if x > 1 { break; } print(x); }
                 let g = [[1], [5]]; for x in tail(&g) { print(x); }
                 let f = |v| { for x in v { print(x); } }; f(&[6]);"
            ),
            "1\n2\n10\n20\na1\nh\ni\n0\n1\n1\n5\n6\n"
        );
    }

    #[test]
    fn closure_parameters_that_hold_references() {
        assert_eq!(
            output(
                "let add = |x| *x + 1; print(add(&4));
                 let abs = |x| x.abs(); print(abs(&-4));
                 let is_four = |x| match x { 4 => true, _ => false }; print(is_four(&4));
                 let copy = |x| { let y = x; *y }; print(copy(&5));
                 let k = 10; let mut a = 1;
                 let inc = |n, x| { *x += n + k; }; inc(2, &mut a); print(a);
                 fn with(f: fn(&[int]) -> int) -> int { f(&[7, 8]) }
                 print(with(|v| v.len() + v[1]));
                 print(with(|v| { let g = |w| w.len(); g(v) }));"
            ),
            "5\n4\ntrue\n5\n13\n10\n2\n"
        );
    }

    #[test]
    fn closure_parameters_from_first_use() {
        assert_eq!(
            output(
                "let base = 10;
                 let add = |x| x + base;
                 let base = \"s\";
                 let mut n = 0;
                 let mut inc = |by| { n += by; n };
                 inc(2);
                 let wrap = |v| [v];
                 let call = || wrap(base);
                 print([add(5), inc(3)]);
                 print(call());"
            ),
            "[15, 5]\n[\"s\"]\n"
        );
    }

    #[test]
    fn borrowing_temporaries() {
        assert_eq!(
            output(
                "struct P { x: int }
                 impl P { fn get(&self) -> int { self.x } }
                 fn make(x: int) -> P { P { x } }
                 fn sum(a: &[int]) -> int { let mut s = 0; for x in *a { s += x; } s }
                 let mut a = [5, 6, 7];
                 let s = &a[1..];
                 a.push(8);
                 let r = &make(4);
                 print([make(3).get(), sum(&[1, 2]), sum(s), r.get(), (&make(9)).x]);
                 for i in 1..3 { print(sum(&[i, i]) + make(i).get()); }
                 print(a);"
            ),
            "[3, 3, 13, 4, 9]\n3\n6\n[5, 6, 7, 8]\n"
        );
    }

    #[test]
    fn built_in_variants_print_without_their_enum() {
        assert_eq!(
            output(
                "print(Some);
                 { enum Option { Some(int) } print(Option::Some); }"
            ),
            "<fn Some>\n<fn Option::Some>\n"
        );
    }

    #[test]
    fn constants() {
        assert_eq!(
            output(
                "print(area());
                 fn area() -> int { let c = |x: int| x * SIDE; c(SIDE) }
                 const DAYS: [str] = [\"mon\", \"day {SIDE}\"];
                 const SIDE: int = 3 + 1;
                 let mut days = DAYS;
                 days.push(\"new\");
                 fn count(a: &[str]) -> int { a.len() }
                 print([days.len(), DAYS.len(), count(&DAYS)]);
                 print(DAYS[1]);
                 struct P { x: int }
                 impl P { fn get(&self) -> int { self.x } }
                 const P1: P = P { x: SIDE };
                 print(P1.get() + P1.x);
                 match 4 { n if n == SIDE => print(\"side\"), _ => {} }"
            ),
            "16\n[3, 2, 2]\nday 4\n8\nside\n"
        );
        let result = run("print(1); const A: int = 1 / 0;");
        assert_eq!(result.0.unwrap_err().to_string(), "1:28: division by zero");
        assert_eq!(result.1, "");
    }

    #[test]
    fn char_range_patterns() {
        assert_eq!(
            output(
                r#"const LAST: char = 'f';
                 fn kind(c: char) -> int {
                     match c {
                         '0'..='9' => 0,
                         'a'..=LAST | '_' => 1,
                         'g'..'z' => 2,
                         ..' ' => 3,
                         '\u{400}'.. => 4,
                         _ => 5,
                     }
                 }
                 print(map("/09:`af_gyz\n\0 \u{3ff}\u{400}\u{10ffff}".chars(), kind));
                 if let Some(c @ 'a'..='z') = Some('q') { print(c); }
                 print(match '\u{e000}' { ..='\u{d7ff}' => 1, '\u{e000}'.. => 2 });"#
            ),
            "[5, 0, 0, 5, 5, 1, 1, 1, 2, 2, 5, 3, 3, 5, 5, 4, 4]\nq\n2\n"
        );
    }

    #[test]
    fn constants_in_patterns() {
        assert_eq!(
            output(
                "const WIDTH: int = 80; const HALF: int = WIDTH / 2;
                 const MIN: int = -9223372036854775807 - 1;
                 const QUIT: str = \"quit\"; const X: char = 'x'; const ON: bool = true;
                 fn place(n: int) -> str {
                     match n {
                         MIN..0 => \"before\",
                         w @ (HALF | WIDTH) => \"at {w}\",
                         0..WIDTH => \"inside\",
                         WIDTH..=90 => \"near\",
                         WIDTH..0 => \"never\",
                         _ => \"after\",
                     }
                 }
                 for n in [-1, 0, 40, 79, 80, 90, 91] { print(place(n)); }
                 struct P { x: int, s: str }
                 let p = (P { x: 80, s: \"quit\" }, 'x', true);
                 print(match p { (P { x: WIDTH, s: QUIT }, X, ON) => 1, _ => 0 });
                 if let Some(QUIT) = Some(\"go\") { print(\"wrong\"); }
                 let mut i = 0;
                 while let 0..HALF = i { i += 15; }
                 print(i);
                 let f = |n: int| { let (WIDTH.., m) = (n, 1) else { return 0; }; m };
                 print([f(79), f(80)]);
                 { fn WIDTH() {} print(match 3 { WIDTH => WIDTH }); }"
            ),
            "before\ninside\nat 40\ninside\nat 80\nnear\nafter\n1\n45\n[0, 1]\n3\n"
        );
    }

    #[test]
    fn conditions_with_let() {
        assert_eq!(
            output(
                "fn f(x: Option<int>, ready: bool) -> str {
                     if ready && let Some(n) = x && n > 3 && let 0..10 = n { \"yes {n}\" }
                     else if let Some(n) = x && let Some(m) = Some(n + 1) && m == 3 { \"m {m}\" }
                     else { \"no\" }
                 }
                 print([f(Some(5), true), f(Some(5), false), f(Some(2), true)]);
                 print([f(None, true), f(Some(50), true)]);
                 fn show(s: str) -> bool { print(s); false }
                 if let Some(1) = Some(1) && show(\"one\") && show(\"two\") { print(1); }
                 let mut stack = [1, 0, 2, 3];
                 let mut sum = 0;
                 while let Some(x) = stack.pop() && x != 0 {
                     if x == 2 { continue; }
                     sum += x;
                 }
                 print((sum, stack));
                 let mut i = 0;
                 while i < 10 && let Some(n) = Some(i) {
                     i += 1;
                     if n > 2 && let 5 = n { break; }
                 }
                 let after = 9;
                 print([i, after]);
                 let last = loop { if let Some(n) = Some(i) && n > 3 { break n * 2; } };
                 print(last);
                 struct P { x: int }
                 if let P { x } = (P { x: 3 }) && x == 3 { let c = || x + i; print(c()); }
                 if (true || false) && let true = (false || true) { print(\"or\"); }"
            ),
            "[\"yes 5\", \"no\", \"m 3\"]\n[\"no\", \"no\"]\none\n(3, [1])\n[6, 9]\n12\n9\nor\n"
        );
    }

    #[test]
    fn assignments_of_parts() {
        assert_eq!(
            output(
                "let mut a = 1; let mut b = 2;
                 (a, b) = (b, a); print([a, b]);
                 let mut xs = [1, 2, 3];
                 (xs[0], xs[2]) = (xs[2], xs[0]); print(xs);
                 let mut i = 0;
                 (i, xs[i]) = (1, 50); print(xs);
                 struct P { x: int, q: [int] }
                 let mut p = P { x: 1, q: [1] };
                 (p.x, (_, p.q[0])) = (7, (8, 9)); print(p);
                 let mut o = Some(1); (o, xs) = (None, []); print((o, xs));
                 fn swap(x: &mut int, y: &mut int) { (*x, *y) = (*y, *x); }
                 swap(&mut a, &mut b); print([a, b]);
                 fn first(v: &mut [int]) -> &mut int { &mut v[0] }
                 (*first(&mut p.q), a) = (6, 10); print((p.q, a));
                 let mut turn = || { (a, b) = (b, a); a };
                 print([turn(), turn()]);
                 let mut m = [\"k\": 1]; (m[\"k\"], m[\"z\"]) = (2, 3); print(m);
                 (a, a) = (1, 2); print(a);
                 print([1, { (a, b) = (4, 5); a }, b]);
                 let mut n = [[1], [2]]; (n[0], n[1]) = (n[1], n[0]);
                 n[0].push(3); print(n);
                 let k = 1; let mut c = [0, 0];
                 (c[(|| k)()], c[0]) = (7, 8); print(c);
                 for i in 0..3 { (a, c[if i == 1 { break } else { i }]) = (i, 9); }
                 let z = 5; print((a, c, z));
                 fn g(o: Option<int>) -> Option<int> {
                     let mut v = [0]; let mut w = 0; (w, v[o?]) = (3, 4); Some(w + v[0])
                 }
                 print([g(None), g(Some(0))]);"
            ),
            "[2, 1]\n[3, 2, 1]\n[3, 50, 1]\nP { x: 7, q: [9] }\n(None, [])\n[1, 2]\n([6], 10)\n\
             [2, 10]\n[\"k\": 2, \"z\": 3]\n2\n[1, 4, 5]\n[[2, 3], [1]]\n[8, 7]\n(1, [9, 7], 5)\n[None, Some(7)]\n"
        );
        let result = run("let mut a = [1]; let mut b = 0; (b, a[5]) = (1, 2);");
        assert_eq!(
            result.0.unwrap_err().to_string(),
            "1:37: index 5 out of bounds for length 1"
        );
    }

    #[test]
    fn loop_with_values() {
        assert_eq!(
            output(
                "let mut i = 0;
                 let x = 100 + (10 * loop {
                     let a = i;
                     let b = a * 2;
                     i += 1;
                     if b > 6 { print([1 + loop { break b; }, 7 + break a + b]); }
                 });
                 print(x);
                 print([1, loop { let z = 5; print(z + break z + 1); }, 9]);
                 fn fact(n: int) -> int { 1 * loop { if n < 2 { break 1; } break n * fact(n - 1); } }
                 print(fact(5));
                 let mut out = [0];
                 loop {
                     for k in 0..10 { if k == 2 { break; } out.push(k); }
                     while true { break; }
                     if out.len() < 5 { continue; }
                     break;
                 }
                 print(out);
                 let c = |n: int| loop { if n > 2 { break n; } return 0; };
                 print([c(1), c(5)]);
                 fn kind(n: int) -> str { match n { 1 => return \"one\", _ => {} } \"other\" }
                 print(kind(1) + kind(2));"
            ),
            "220\n[1, 6, 9]\n120\n[0, 0, 1, 0, 1]\n[0, 5]\noneother\n"
        );
    }

    #[test]
    fn let_else() {
        assert_eq!(
            output(
                "enum E { A(int), B(int), C }
                 fn f(e: E) -> int {
                     let k = 100;
                     let E::A(n) | E::B(n) = e else { let z = 7; return z + k; };
                     let m = 1;
                     n + m + k
                 }
                 print([f(E::A(1)), f(E::B(2)), f(E::C)]);
                 fn g(o: &Option<int>) -> int { let Some(n) = o else { return 0; }; n }
                 print([g(&Some(3)), g(&None)]);
                 fn h(c: bool) -> int {
                     let Some(mut n) = if c { Some(1) } else { None } else {
                         let Some(k) = \"7\".to_int() else { return 1; };
                         return k;
                     };
                     n += 1;
                     n
                 }
                 print([h(true), h(false)]);
                 let d = 5;
                 let c = |s: str| { let Some(n) = s.to_int() else { return d; }; n };
                 print([c(\"4\"), c(\"q\")]);"
            ),
            "[102, 103, 107]\n[3, 0]\n[2, 7]\n[4, 5]\n"
        );
        // What is on the stack and in the block is dropped on the way out.
        assert_eq!(
            output(
                "for s in [\"1\", \"x\", \"2\"] {
                     print([5, { let Some(n) = s.to_int() else { let _y = 8; continue; }; n }]);
                 }
                 let mut a = [1, 2];
                 while true {
                     let x = 9;
                     let Some(n) = a.pop() else { break; };
                     print((n, x));
                 }
                 let last = 3;
                 print(last);"
            ),
            "[5, 1]\n[5, 2]\n(2, 9)\n(1, 9)\n3\n"
        );
    }

    #[test]
    fn built_in_variants_without_their_enum() {
        assert_eq!(
            output(
                "fn parse(s: str) -> Result<int, str> {
                     match s.to_int() {
                         Some(n) if n > 0 => Ok(n),
                         Some(_) => Err(\"negative\"),
                         None => Err(\"not a number\"),
                     }
                 }
                 print([parse(\"5\"), parse(\"-1\"), parse(\"x\")]);
                 let mut a = [1, 2];
                 while let Some(x) = a.pop() { print(\"{Some(x)} {None == Some(x)}\"); }
                 print((Option::Some(1) == Some(1), map([1], Some), None.unwrap_or(4)));
                 match Some(Ok(1)) { Some(Ok(n) | Err(n)) => print(n), None => {} }"
            ),
            "[Ok(5), Err(\"negative\"), Err(\"not a number\")]
Some(2) false\nSome(1) false\n(true, [Some(1)], 4)\n1\n"
        );
        // Types, their variants, fields and methods can have these names.
        assert_eq!(
            output(
                "enum Mine { Some(int), None }
                 struct Ok { None: int }
                 impl Ok { fn Some(&self) -> int { self.None } }
                 let Ok { None: x } = Ok { None: 5 };
                 print((Mine::Some(1), Mine::None, x, Ok { None: 6 }.Some()));
                 { enum Option { None } let a = Option::None; let b: int = None.unwrap_or(7); print((a, b)); }"
            ),
            "(Some(1), None, 5, 6)\n(None, 7)\n"
        );
    }

    #[test]
    fn methods_of_variants_without_fields() {
        assert_eq!(
            output(
                "trait T { fn t(&self) -> int; }
                 enum E { A, B }
                 impl E { fn n(&self) -> int { match self { Self::A => 1, Self::B => 2 } } }
                 impl T for E { fn t(&self) -> int { self.n() * 10 } }
                 fn f() -> int { let x = 5; x + E::B.n() }
                 let g = || E::A.n();
                 print([E::A.n(), E::B.t(), f(), g(), E::A.n() + E::B.n()]);
                 let none: bool = Option::None.is_none();
                 print(none);"
            ),
            "[1, 20, 7, 1, 3]\ntrue\n"
        );
    }

    #[test]
    fn copying_and_repointing_references() {
        assert_eq!(
            output(
                "fn f(x: &mut [int]) { x.push(1); }
                 fn g(r: &mut [int]) { f(&mut *r); let s = r; s.push(2); }
                 let mut a = [0];
                 let mut b = [10];
                 g(&mut a);
                 let mut r = &mut a;
                 r.push(3);
                 r = &mut b;
                 r.push(11);
                 let s = r;
                 s.push(12);
                 print([a, b]);
                 let mut c = 1;
                 let t = &mut c;
                 for i in 0..2 { let u = t; *u += i; }
                 print(c);"
            ),
            "[[0, 1, 2, 3], [10, 11, 12]]\n2\n"
        );
    }

    #[test]
    fn functions_shadow_print() {
        assert_eq!(output("fn print(x: int) -> int { x } print(1);"), "");
    }

    #[test]
    fn session_keeps_variables_and_functions() {
        assert_eq!(
            session(&[
                "let mut x = 1;",
                "fn inc(n: int) -> int { n + 1 }",
                "x = inc(x);",
                "inc(x)"
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Int(3))
            ]
        );
    }

    #[test]
    fn session_redefines_functions() {
        assert_eq!(
            session(&[
                "fn f() -> int { 1 }",
                "fn g() -> int { f() }",
                "fn f() -> int { 2 }",
                "f() * 10 + g()"
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Int(21))
            ]
        );
    }

    #[test]
    fn session_keeps_types() {
        assert_eq!(
            session(&[
                "fn f() -> int { 1 }",
                "fn g() -> int { f() }",
                "let x = f() == 1;",
                "fn f() -> bool { true }",
                "g() + 1",
                "x + 1",
                "f() + 1",
            ]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Unit),
                Ok(Value::Int(2)),
                Err("1:1: expected int, found bool".to_string()),
                Err("1:1: expected int, found bool".to_string()),
            ]
        );
    }

    #[test]
    fn session_keeps_mutability() {
        assert_eq!(
            session(&["let x = 1;", "let mut y = 2;", "x = 3;", "y = 4;", "y"]),
            [
                Ok(Value::Unit),
                Ok(Value::Unit),
                Err("1:1: cannot assign to immutable variable: x".to_string()),
                Ok(Value::Unit),
                Ok(Value::Int(4)),
            ]
        );
    }

    #[test]
    fn errors() {
        assert_eq!(error("10 / (2 - 2)"), "1:4: division by zero");
        assert_eq!(error("9223372036854775807 + 1"), "1:21: integer overflow");
        assert_eq!(error("{ 1 / 0; 2 }"), "1:5: division by zero");
        assert_eq!(
            error("fn f() -> int {\n  1 / 0\n}\nf()"),
            "2:5: division by zero"
        );
    }

    #[test]
    fn integer_overflow() {
        assert_eq!(
            error("0 - 9223372036854775807 - 2"),
            "1:25: integer overflow"
        );
        assert_eq!(error("9223372036854775807 * 2"), "1:21: integer overflow");
        assert_eq!(
            error("-(-9223372036854775807 - 1)"),
            "1:1: integer overflow"
        );
        assert_eq!(error("--9223372036854775808"), "1:1: integer overflow");
        assert_eq!(error("-9223372036854775808 / -1"), "1:22: integer overflow");
    }

    #[test]
    fn output_before_error_is_kept() {
        let (result, out) = run("print(1); print(1 / 0);");
        assert_eq!(result.unwrap_err().to_string(), "1:19: division by zero");
        assert_eq!(out, "1\n");
    }

    #[test]
    fn stack_overflow() {
        assert_eq!(
            vm("fn f() { f() } f()").unwrap_err().to_string(),
            "1:10: stack overflow: more than 1000 nested calls"
        );
        assert_eq!(
            vm("fn f() {\n  f()\n}\nf()").unwrap_err().to_string(),
            "2:3: stack overflow: more than 1000 nested calls"
        );
        assert_eq!(
            vm("fn down(n: int) -> int { if n == 1 { return 1; } down(n - 1) } down(1001)")
                .unwrap_err()
                .to_string(),
            "1:50: stack overflow: more than 1000 nested calls"
        );
    }

    #[test]
    fn session_rolls_back_failed_lines() {
        assert_eq!(
            session(&[
                "let x = 1;",
                "let y = 2; 1 / 0",
                "y",
                "let z = 3; w",
                "z",
                "fn f() { f() } f()",
                "f",
                "let v = 5;",
                "v + x",
            ]),
            [
                Ok(Value::Unit),
                Err("1:14: division by zero".to_string()),
                Err("1:1: undefined variable: y".to_string()),
                Err("1:12: undefined variable: w".to_string()),
                Err("1:1: undefined variable: z".to_string()),
                Err("1:10: stack overflow: more than 1000 nested calls".to_string()),
                Err("1:1: undefined variable: f".to_string()),
                Ok(Value::Unit),
                Ok(Value::Int(6)),
            ]
        );
    }

    #[test]
    fn index_out_of_bounds() {
        assert_eq!(
            error("[1, 2, 3][3]"),
            "1:10: index 3 out of bounds for length 3"
        );
        assert_eq!(
            error("let a = [1];\na[0 - 1]"),
            "2:2: index -1 out of bounds for length 1"
        );
    }

    #[test]
    fn index_assignment_out_of_bounds() {
        assert_eq!(
            error("let mut a = [1];\na[1] = 2;"),
            "2:1: index 1 out of bounds for length 1"
        );
        assert_eq!(
            error("let mut a = [[1]];\na[0][0 - 1] = 2;"),
            "2:1: index -1 out of bounds for length 1"
        );
    }

    #[test]
    fn field_assignment_out_of_bounds() {
        assert_eq!(
            error("struct P { a: [int] } let mut p = P { a: [] };\np.a[0] += 1;"),
            "2:4: index 0 out of bounds for length 0"
        );
    }

    #[test]
    fn push_out_of_bounds() {
        assert_eq!(
            error("let mut a = [[1]];\na[1].push(2);"),
            "2:6: index 1 out of bounds for length 1"
        );
    }

    #[test]
    fn pop_out_of_bounds() {
        assert_eq!(
            error("let mut a = [[1]];\na[1].pop();"),
            "2:6: index 1 out of bounds for length 1"
        );
    }

    #[test]
    fn slice_out_of_bounds() {
        assert_eq!(
            error("[1, 2][1..3]"),
            "1:7: slice index 3 out of bounds for length 2"
        );
        assert_eq!(
            error("let s = \"ab\";\ns[0 - 1..]"),
            "2:2: slice index -1 out of bounds for length 2"
        );
        assert_eq!(
            error("[1, 2][2..1]"),
            "1:7: slice starts at 2 but ends at 1"
        );
        assert_eq!(
            error("let r = 0..=2; [1, 2][r]"),
            "1:22: slice index 3 out of bounds for length 2"
        );
        assert_eq!(
            error("[1][0..=9223372036854775807]"),
            "1:4: slice index 9223372036854775807 out of bounds for length 1"
        );
    }

    #[test]
    fn range_len_overflow() {
        assert_eq!(
            error("(-1..9223372036854775807).len()"),
            "1:27: integer overflow"
        );
    }

    #[test]
    fn slice_inside_char() {
        assert_eq!(
            error(r#""привет"[1..]"#),
            "1:9: byte index 1 is not a char boundary"
        );
        assert_eq!(
            error(r#""aж"[..2]"#),
            "1:5: byte index 2 is not a char boundary"
        );
    }

    #[test]
    fn traits() {
        let input = "trait Shape { fn area(&self) -> int; fn grow(&mut self, k: int); }
            struct Rect { w: int, h: int }
            enum Figure { Square(int), Empty }
            impl Shape for Rect {
                fn area(&self) -> int { self.w * self.h }
                fn grow(&mut self, k: int) { self.w *= k; self.h *= k; }
            }
            impl Shape for Figure {
                fn area(&self) -> int {
                    match *self { Figure::Square(a) => a * a, Figure::Empty => 0 }
                }
                fn grow(&mut self, k: int) {
                    if let Figure::Square(a) = *self { *self = Figure::Square(a * k); }
                }
            }
            fn total<T: Shape>(shapes: [T]) -> int {
                let mut sum = 0;
                for s in shapes { sum += s.area(); }
                sum
            }
            fn double<T: Shape>(a: &mut [T]) { for i in 0..a.len() { a[i].grow(2); } }
            let mut a = [Rect { w: 1, h: 2 }, Rect { w: 3, h: 4 }];
            let mut b = [Figure::Square(3), Figure::Empty];
            print((total(a), total(b)));
            double(&mut a); double(&mut b);
            print((a, b, a[0].area()));";
        assert_eq!(
            output(input),
            "(14, 9)\n([Rect { w: 2, h: 4 }, Rect { w: 6, h: 8 }], [Square(6), Empty], 8)\n"
        );
    }

    #[test]
    fn bounds_of_traits() {
        let input = "trait Show { fn show(&self) -> str { \"?\" } }
            trait Shape: Ord + Show {
                fn best(self, o: Self) -> Self { if self > o { self } else { o } }
                fn twice(&self) -> str { self.show() + self.show() }
            }
            struct P { x: int }
            impl Shape for P {} impl Show for P {}
            impl Shape for int {} impl Show for int { fn show(&self) -> str { self.to_str() } }
            fn f<T: Shape>(x: T, y: T) { print(x.best(y).twice() + y.show()); }
            f(P { x: 1 }, P { x: 2 }); f(4, 3);
            print(P { x: 1 }.best(P { x: 2 }));";
        assert_eq!(output(input), "???\n443\nP { x: 2 }\n");
    }

    #[test]
    fn default_methods() {
        let input = "trait Shape {
                fn area(&self) -> int;
                fn name(&self) -> str { \"shape\" }
                fn describe(&self) -> str { self.name() + \" \" + self.area().to_str() }
            }
            struct Rect { w: int, h: int }
            impl Shape for Rect {
                fn area(&self) -> int { self.w * self.h }
                fn name(&self) -> str { \"rect\" }
            }
            impl Shape for int { fn area(&self) -> int { *self } }
            fn show<T: Shape>(x: T) { print(x.describe()); }
            let r = Rect { w: 2, h: 3 };
            show(r); show(5); print(r.describe()); print(5.describe());
            print(Rect::describe(&r));
            trait Count {
                fn n(&mut self) -> &mut int;
                fn inc(&mut self) { *self.n() += 1; }
                fn twice(&mut self) -> &mut int { self.inc(); self.inc(); self.n() }
            }
            impl Count for int { fn n(&mut self) -> &mut int { self } }
            let mut a = [1, 2]; a[1].inc(); *a[0].twice() += 10; print(a);";
        assert_eq!(
            output(input),
            "rect 6\nshape 5\nrect 6\nshape 5\nrect 6\n[13, 3]\n"
        );
    }

    #[test]
    fn traits_of_builtin_types() {
        let kinds = [
            ("int", "1"),
            ("float", "1.5"),
            ("bool", "true"),
            ("char", "'a'"),
            ("str", "\"a\""),
            ("Range", "1..2"),
            ("[int]", "[]"),
            ("Map<int, int>", "[:]"),
        ];
        let mut input = "trait Kind { fn kind(&self) -> str; }
            fn f<T: Kind>(x: T) { print(x.kind() + \" \" + (x).kind()); }"
            .to_string();
        let mut expected = String::new();
        for (ty, value) in kinds {
            input += &format!("impl Kind for {ty} {{ fn kind(&self) -> str {{ \"{ty}\" }} }}");
            input += &format!("f({value}); print(({value}).kind());");
            expected += &format!("{ty} {ty}\n{ty}\n");
        }
        assert_eq!(output(&input), expected);

        let input = "trait Inc { fn inc(&mut self, by: int); }
            impl Inc for int { fn inc(&mut self, by: int) { *self += by; } }
            impl<T: Inc> Inc for [T] {
                fn inc(&mut self, by: int) { for i in 0..self.len() { self[i].inc(by); } }
            }
            impl<K: Ord, V: Inc> Inc for Map<K, V> {
                fn inc(&mut self, by: int) { for k in self.keys() { self[k].inc(by); } }
            }
            fn twice<T: Inc>(x: &mut T) { x.inc(1); x.inc(10); }
            let mut n = 1; n.inc(1); twice(&mut n);
            let mut a = [[1], [], [2, 3]]; a[0].inc(100); twice(&mut a);
            let mut m = [\"a\": 1, \"b\": 2]; twice(&mut m);
            print((n, a, m));";
        assert_eq!(
            output(input),
            "(13, [[112], [], [13, 14]], [\"a\": 12, \"b\": 13])\n"
        );
    }

    #[test]
    fn trait_methods_take_and_return_self() {
        let input =
            "trait Best { fn best(self, other: Self) -> Self; fn n(&mut self) -> &mut int; }
            struct P { x: int }
            struct Two<T> { a: T, b: T }
            impl Best for P {
                fn best(self, other: Self) -> Self { if self.x > other.x { self } else { other } }
                fn n(&mut self) -> &mut int { &mut self.x }
            }
            impl<T: Best> Best for Two<T> {
                fn best(self, o: Self) -> Self { Two { a: self.a.best(o.a), b: self.b.best(o.b) } }
                fn n(&mut self) -> &mut int { self.a.n() }
            }
            fn top<T: Best>(a: [T]) -> T {
                let mut best = a[0];
                let pick = |x: T, y: T| x.best(y);
                for x in a { best = pick(best, x); }
                let r = best.n();
                *r += 100;
                *best.n() += 10;
                best
            }
            fn two(a: int, b: int) -> Two<P> { Two { a: P { x: a }, b: P { x: b } } }
            print(top([P { x: 1 }, P { x: 5 }, P { x: 2 }]));
            print(top([two(1, 9), two(4, 3)]));";
        assert_eq!(
            output(input),
            "P { x: 115 }\nTwo { a: P { x: 114 }, b: P { x: 9 } }\n"
        );
    }

    #[test]
    fn traits_in_blocks() {
        let input = "struct P {}
            fn one() -> int {
                trait A { fn a(self) -> int; }
                struct P {}
                impl A for P { fn a(self) -> int { 1 } }
                fn f<T: A>(x: T) -> int { x.a() }
                f(P {})
            }
            trait A { fn a(self) -> int; }
            impl A for P { fn a(self) -> int { 2 } }
            fn f<T: A>(x: T) -> int { x.a() }
            print((one(), f(P {})));";
        assert_eq!(output(input), "(1, 2)\n");
    }

    #[test]
    fn traits_in_the_repl() {
        let results = session(&[
            "trait A { fn a(&self) -> int; }",
            "fn f<T: A>(x: T) -> int { x.a() }",
            "struct P { x: int }",
            // The functions of a line that fails are dropped.
            "impl A for P { fn a(&self) -> int { 0 } } 1 / 0",
            "impl A for P { fn a(&self) -> int { self.x } }",
            "f(P { x: 4 })",
        ]);
        assert!(results[3].is_err());
        assert_eq!(results[5], Ok(Value::Int(4)));
    }

    #[test]
    fn assignment_through_a_reference_after_a_block() {
        let input =
            "fn f(r: &mut int) { for i in 0..2 { print(i); } *r = 1; match *r { _ => 2 } *r += 4; }
            fn g(c: bool) -> int { if c { 3 } else { 4 } * 2 }
            let mut a = 0; f(&mut a); print((a, g(true)));";
        assert_eq!(output(input), "0\n1\n(5, 6)\n");
    }

    #[test]
    fn assertions() {
        assert_eq!(vm("assert(1 < 2)"), Ok(Value::Unit));
        for (condition, expected) in [
            ("1 + 1 == 3", ": 2 == 3"),
            ("2 != 2", ": 2 != 2"),
            ("1.5 >= 2.0", ": 1.5 >= 2.0"),
            ("\"1\" == \"a\"", ": \"1\" == \"a\""),
            ("'b' < 'a'", ": 'b' < 'a'"),
            ("Some([1]) == None", ": Some([1]) == None"),
            ("(1 > 2)", ": 1 > 2"),
            ("!true", ""),
            ("true && 1 > 2", ""),
        ] {
            let expected = format!("1:1: assertion failed{expected}");
            assert_eq!(error(&format!("assert({condition})")), expected);
        }
        assert_eq!(error("assert(1 / 0 == 1)"), "1:10: division by zero");
        let input = "let mut s = 0;
            for i in 0..3 { s += { assert(i + { if i > 5 { break; } 0 } < 9); i }; } s";
        assert_eq!(vm(input), Ok(Value::Int(3)));
    }
}
