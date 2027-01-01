use std::io::{self, Write};

use crate::checker::{self, Env};
use crate::compiler::{self, Scope};
use crate::lexer::{self, LIBRARY};
use crate::parser::Parser;
use crate::vm::Vm;

pub const OPTION: &str = "Option";
pub const RESULT: &str = "Result";
// The variants that programs also write without the name of their enum.
const SHORT: [(&str, &str); 4] = [
    ("Some", "Option::Some"),
    ("None", "Option::None"),
    ("Ok", "Result::Ok"),
    ("Err", "Result::Err"),
];
// The built-in functions, which a declaration of the same name hides.
// `print` and `eprint` take an argument of any type, which a function type
// cannot express, so they are not values and are checked on their own, as the
// others are too.
pub const PRINT: &str = "print";
pub const EPRINT: &str = "eprint";
pub const READ_LINE: &str = "read_line";
pub const ARGS: &str = "args";
pub const PANIC: &str = "panic";
pub const EXIT: &str = "exit";
pub const ASSERT: &str = "assert";
pub const READ_FILE: &str = "read_file";
pub const WRITE_FILE: &str = "write_file";
pub const APPEND_FILE: &str = "append_file";
pub const LIST_DIR: &str = "list_dir";
pub const IS_DIR: &str = "is_dir";
pub const MAKE_DIR: &str = "make_dir";
pub const REMOVE_FILE: &str = "remove_file";
pub const REMOVE_DIR: &str = "remove_dir";
pub const RENAME: &str = "rename";
pub const EXISTS: &str = "exists";
pub const RANDOM_SEED: &str = "random_seed";
pub const NOW: &str = "now";
pub const CLOCK: &str = "clock";
pub const SLEEP: &str = "sleep";

// The declarations that every program starts with, as if an earlier line of
// the REPL had made them. `None` comes first so that it is less than any
// `Some`, and `pop` and `to_char` rely on `None` and `Some` being the first
// and the second variant, as `read_file` does on `Ok` and `Err`.
const SOURCE: &str = r#"
enum Option<T> { None, Some(T) }
enum Result<T, E> { Ok(T), Err(E) }

impl<T> Option<T> {
    pub fn is_some(&self) -> bool {
        match self { Some(_) => true, None => false }
    }
    pub fn is_none(&self) -> bool { !self.is_some() }
    pub fn unwrap(self) -> T { self.expect("unwrap of None") }
    pub fn expect(self, message: str) -> T {
        match self { Some(x) => x, None => panic(message) }
    }
    pub fn unwrap_or(self, other: T) -> T {
        match self { Some(x) => x, None => other }
    }
    pub fn map<U>(self, mut f: fn mut(T) -> U) -> Option<U> {
        match self { Some(x) => Some(f(x)), None => None }
    }
    pub fn and_then<U>(self, mut f: fn mut(T) -> Option<U>) -> Option<U> {
        match self { Some(x) => f(x), None => None }
    }
    pub fn ok_or<E>(self, error: E) -> Result<T, E> {
        match self { Some(x) => Ok(x), None => Err(error) }
    }
}

impl<T, E> Result<T, E> {
    pub fn is_ok(&self) -> bool {
        match self { Ok(_) => true, Err(_) => false }
    }
    pub fn is_err(&self) -> bool { !self.is_ok() }
    pub fn unwrap(self) -> T { self.expect("unwrap of Err") }
    pub fn expect(self, message: str) -> T {
        match self { Ok(x) => x, Err(e) => panic("{message}: {e}") }
    }
    pub fn unwrap_or(self, other: T) -> T {
        match self { Ok(x) => x, Err(_) => other }
    }
    pub fn map<U>(self, mut f: fn mut(T) -> U) -> Result<U, E> {
        match self { Ok(x) => Ok(f(x)), Err(e) => Err(e) }
    }
    pub fn and_then<U>(self, mut f: fn mut(T) -> Result<U, E>) -> Result<U, E> {
        match self { Ok(x) => f(x), Err(e) => Err(e) }
    }
    pub fn map_err<F>(self, mut f: fn mut(E) -> F) -> Result<T, F> {
        match self { Ok(x) => Ok(x), Err(e) => Err(f(e)) }
    }
    pub fn ok(self) -> Option<T> {
        match self { Ok(x) => Some(x), Err(_) => None }
    }
}

fn enumerate<T>(a: [T]) -> [(int, T)] {
    let mut pairs: [(int, T)] = [];
    for i in 0..a.len() {
        pairs.push((i, a[i]));
    }
    pairs
}

fn map<T, U>(a: [T], mut f: fn mut(T) -> U) -> [U] {
    let mut out: [U] = [];
    for x in a {
        out.push(f(x));
    }
    out
}

fn filter<T>(a: [T], mut keep: fn mut(T) -> bool) -> [T] {
    let mut out: [T] = [];
    for x in a {
        if keep(x) {
            out.push(x);
        }
    }
    out
}
"#;

// `Option::Some` for `Some`, or none if `name` is not such a variant.
pub fn long_name(name: &str) -> Option<&'static str> {
    let found = SHORT.iter().find(|(short, _)| *short == name);
    found.map(|(_, long)| *long)
}

// `Some` for `Option::Some`, and any other name as it is.
pub fn short_name(name: &str) -> &str {
    let found = SHORT.iter().find(|(_, long)| *long == name);
    found.map_or(name, |(short, _)| short)
}

// Runs the prelude in `vm` and gives the environment and the scope that a
// program then starts from.
pub fn load<W: Write>(vm: &mut Vm<W>) -> (Env, Scope) {
    let tokens = lexer::tokenize_file(SOURCE, LIBRARY).expect("the prelude is valid");
    let program = Parser::new(tokens).parse().expect("the prelude is valid");
    let checked = checker::check(&program, &Env::default());
    assert!(checked.errors.is_empty(), "the prelude is valid");
    let bytecode = compiler::compile(&program, &checked.resolved, &Scope::default());
    vm.run(&bytecode).expect("the prelude runs");
    (checked.env, bytecode.scope)
}

// The environment that a program is checked in when it does not run.
pub fn env() -> Env {
    load(&mut Vm::new(io::sink())).0
}
