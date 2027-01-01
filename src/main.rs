mod ast;
mod checker;
mod chunk;
mod compiler;
mod coverage;
mod lexer;
mod modules;
mod parser;
mod prelude;
mod runtime;
mod testing;
mod value;
mod vm;

use std::env;
use std::fs;
use std::io::{self, BufRead, Write};
use std::panic;
use std::path::Path;
use std::process::ExitCode;
use std::thread;

use ast::Program;
use checker::{CheckError, Env, Resolved, Warning};
use compiler::Scope;
use modules::{Files, Session};
use value::Value;
use vm::Vm;

// The parser limits nesting, but at that limit a debug build needs about 5 MB
// of stack, too close to the 8 MB main thread.
const STACK_SIZE: usize = 64 * 1024 * 1024;

fn main() -> ExitCode {
    thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(cli)
        .expect("cli thread should start")
        .join()
        .unwrap_or_else(|payload| panic::resume_unwind(payload))
}

fn cli() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    match args.as_slice() {
        [_] => {
            repl();
            ExitCode::SUCCESS
        }
        [_, cmd, path, args @ ..] if cmd == "run" => report(run_file(path, args)),
        [_, cmd, path] if cmd == "check" => {
            report(check_file(path, &prelude::env()).map(|_| Value::Unit))
        }
        [_, cmd, path] if cmd == "test" => match test_file(path) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(errors) => report(Err(errors)),
        },
        _ => {
            eprintln!("usage: rock [run <file> [<arg>...] | check <file> | test <file>]");
            ExitCode::from(2)
        }
    }
}

fn repl() {
    let stdin = io::stdin();
    let mut line = String::new();
    let mut vm = Vm::new(io::stdout()).input(|line| io::stdin().read_line(line));
    let (mut env, mut scope) = prelude::load(&mut vm);
    let mut session = Session::default();
    loop {
        print!("> ");
        io::stdout().flush().expect("stdout should be writable");

        line.clear();
        let bytes = stdin
            .lock()
            .read_line(&mut line)
            .expect("stdin should be readable");
        if bytes == 0 {
            println!();
            break;
        }

        if line.trim().is_empty() {
            continue;
        }

        let _ = report(run(&mut vm, &mut env, &mut scope, &mut session, &line));
    }
}

fn run_file(path: &str, args: &[String]) -> Result<Value, Errors> {
    let mut vm = Vm::new(io::stdout())
        .input(|line| io::stdin().read_line(line))
        .args(args);
    let (env, scope) = prelude::load(&mut vm);
    let (program, resolved, files) = check_file(path, &env)?;
    let bytecode = compiler::compile(&program, &resolved, &scope);
    let value = (vm.run(&bytecode)).map_err(|e| files.located(e.pos, e))?;
    Ok(value)
}

// Whether all the tests in the file pass.
fn test_file(path: &str) -> Result<bool, Errors> {
    let mut vm = Vm::new(io::stdout()).input(|line| io::stdin().read_line(line));
    let (env, scope) = prelude::load(&mut vm);
    let (program, resolved, files) = check_file(path, &env)?;
    let (setup, tests) = compiler::compile_tests(program, &resolved, &scope);
    vm.run(&setup).map_err(|e| files.located(e.pos, e))?;
    if tests.is_empty() {
        println!("no tests");
        return Ok(true);
    }
    let mut failed = 0;
    for test in &tests {
        let name = &test.name;
        let Some((pos, message)) = test.problem(vm.run(&test.bytecode).err()) else {
            println!("ok      {name}");
            continue;
        };
        failed += 1;
        let message = format!("{pos}: {message}").replace('\n', "\n        ");
        let message = match pos.file {
            0 => format!("{path}:{message}"),
            _ => files.located(pos, message),
        };
        println!("FAILED  {name}\n        {message}");
    }
    println!("{} passed, {failed} failed", tests.len() - failed);
    Ok(failed == 0)
}

// The whole file is known, so top-level variables get their warnings too.
fn check_file(path: &str, env: &Env) -> Result<(Program, Resolved, Files), Errors> {
    let source = fs::read_to_string(path).map_err(|e| modules::cannot_read(Path::new(path), &e))?;
    let earlier = Session::default();
    let (program, Session { files, .. }, mut warnings) =
        modules::load(path, source, env.next_id(), &earlier, modules::read)?;
    let checked = checker::check(&program, env);
    warnings.extend(checked.warnings);
    warnings.extend(checker::finish(&checked.env));
    diagnose(checked.errors, warnings, &files)?;
    Ok((program, checked.resolved, files))
}

struct Errors(Vec<String>);

impl From<String> for Errors {
    fn from(message: String) -> Self {
        Errors(vec![message])
    }
}

impl<E: ToString> From<Vec<E>> for Errors {
    fn from(errors: Vec<E>) -> Self {
        Errors(errors.iter().map(ToString::to_string).collect())
    }
}

fn report(result: Result<Value, Errors>) -> ExitCode {
    match result {
        Ok(Value::Unit) => ExitCode::SUCCESS,
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(Errors(messages)) => {
            for message in messages {
                eprintln!("error: {message}");
            }
            ExitCode::FAILURE
        }
    }
}

fn diagnose(errors: Vec<CheckError>, warnings: Vec<Warning>, files: &Files) -> Result<(), Errors> {
    warn(warnings, files);
    if errors.is_empty() {
        Ok(())
    } else {
        let located = errors.iter().map(|e| files.located(e.pos, e));
        Err(Errors(located.collect()))
    }
}

fn warn(mut warnings: Vec<Warning>, files: &Files) {
    warnings.sort_by_key(|w| w.pos);
    for warning in warnings {
        eprintln!("warning: {}", files.located(warning.pos, warning));
    }
}

fn run(
    vm: &mut Vm<io::Stdout>,
    env: &mut Env,
    scope: &mut Scope,
    session: &mut Session,
    line: &str,
) -> Result<Value, Errors> {
    let (program, next, _) =
        modules::load("", line.to_string(), env.next_id(), session, modules::read)?;
    let mut tests = program.tests().map(|test| test.function.pos);
    if let Some(pos) = tests.find(|pos| pos.file == 0) {
        return Err(format!("{pos}: tests can only be in a file").into());
    }
    let checked = checker::check(&program, env);
    diagnose(checked.errors, checked.warnings, &next.files)?;
    let bytecode = compiler::compile(&program, &checked.resolved, scope);
    let value = (vm.run(&bytecode)).map_err(|e| next.files.located(e.pos, e))?;
    *env = checked.env;
    *scope = bytecode.scope;
    *session = next;
    Ok(value)
}
