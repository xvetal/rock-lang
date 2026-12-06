use std::io::{self, Write};

use crate::checker::{self, Env};
use crate::compiler::{self, Scope};
use crate::lexer;
use crate::parser::Parser;
use crate::vm::Vm;

pub const OPTION: &str = "Option";

// The declarations that every program starts with, as if an earlier line of
// the REPL had made them. `None` comes first so that it is less than any
// `Some`, and `pop` relies on `None` and `Some` being the first and the
// second variant.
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
";

// Runs the prelude in `vm` and gives the environment and the scope that a
// program then starts from.
pub fn load<W: Write>(vm: &mut Vm<W>) -> (Env, Scope) {
    let tokens = lexer::tokenize(SOURCE).expect("the prelude is valid");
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
