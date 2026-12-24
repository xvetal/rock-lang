use std::io::{self, Write};

use crate::checker::{self, Env};
use crate::compiler::{self, Scope};
use crate::lexer::{self, LIBRARY};
use crate::parser::Parser;
use crate::vm::Vm;

pub const OPTION: &str = "Option";
pub const RESULT: &str = "Result";
// The built-in functions, which a declaration of the same name hides.
// `print` takes an argument of any type, which a function type cannot
// express, so it is not a value and is checked on its own, as the others
// are too.
pub const PRINT: &str = "print";
pub const READ_LINE: &str = "read_line";
pub const ARGS: &str = "args";
pub const PANIC: &str = "panic";

// The declarations that every program starts with, as if an earlier line of
// the REPL had made them. `None` comes first so that it is less than any
// `Some`, and `pop` and `to_char` rely on `None` and `Some` being the first
// and the second variant.
const SOURCE: &str = "
enum Option<T> { None, Some(T) }
enum Result<T, E> { Ok(T), Err(E) }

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
";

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
