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

use std::collections::HashSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, BufRead, ErrorKind, Write};
use std::panic;
use std::path::Path;
use std::process::{self, ExitCode};
use std::thread;

use ast::Program;
use checker::{CheckError, Env, Resolved, Warning};
use compiler::Scope;
use modules::{Files, Main, Session};
use runtime::{RuntimeError, RuntimeErrorKind};
use value::Value;
use vm::Vm;

// Values are dropped, compared and printed recursively, and a list of a million
// nodes, each inside the one before it, needs hundreds of MB. The system only
// gives the memory that is used.
const STACK_SIZE: usize = 1024 * 1024 * 1024;

// Unlike `println!` and `eprintln!`, these do not panic if nothing reads what
// they write, as after `rock test . | head -1`. Without the error stream, the
// exit code still tells of an error.
macro_rules! outln {
    ($($arg:tt)*) => { written(writeln!(io::stdout(), $($arg)*)) };
}
macro_rules! errln {
    ($($arg:tt)*) => {{ let _ = writeln!(io::stderr(), $($arg)*); }};
}

// Ends `rock` if its output could not be written.
fn written(result: io::Result<()>) {
    if let Err(e) = result {
        errln!("{ERROR}: {}", RuntimeErrorKind::Output(e.kind()));
        process::exit(1);
    }
}

fn main() -> ExitCode {
    thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(cli)
        .expect("cli thread should start")
        .join()
        .unwrap_or_else(|payload| panic::resume_unwind(payload))
}

fn cli() -> ExitCode {
    let args = env::args_os().map(OsString::into_string);
    let args: Vec<String> = match args.collect() {
        Ok(args) => args,
        Err(arg) => {
            errln!("{ERROR}: the argument '{}' is not text", arg.display());
            return ExitCode::from(2);
        }
    };
    match args.as_slice() {
        [_] => repl(),
        [_, cmd, path, args @ ..] if cmd == "run" => report(run_file(path, args)),
        [_, cmd, path] if cmd == "check" && Path::new(path).is_dir() => match check(path) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(errors) => report(Err(errors)),
        },
        [_, cmd, path] if cmd == "check" => {
            report(check_file(main_file(path), &prelude::env()).map(|_| End::Value(Value::Unit)))
        }
        [_, cmd, path, part @ ..] if cmd == "test" && part.len() < 2 => {
            match test(path, part.first().map_or("", String::as_str)) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::FAILURE,
                Err(errors) => report(Err(errors)),
            }
        }
        _ => {
            errln!(
                "usage: rock [run <file> [<arg>...] | check <file or folder> | test <file or folder> [<part of a name>]]"
            );
            ExitCode::from(2)
        }
    }
}

fn repl() -> ExitCode {
    let stdin = io::stdin();
    let mut line = String::new();
    let mut vm = Vm::new(io::stdout()).input(|line| io::stdin().read_line(line));
    let (mut env, mut scope) = prelude::load(&mut vm);
    let mut session = Session::default();
    loop {
        let mut stdout = io::stdout();
        written(write!(stdout, "> ").and_then(|()| stdout.flush()));

        line.clear();
        let bytes = match stdin.lock().read_line(&mut line) {
            Ok(bytes) => bytes,
            Err(e) => {
                errln!("{ERROR}: {}", RuntimeErrorKind::Input(e.kind()));
                // A line that is not text is read to its end all the same.
                if e.kind() == ErrorKind::InvalidData {
                    continue;
                }
                return ExitCode::FAILURE;
            }
        };
        if bytes == 0 {
            outln!();
            return ExitCode::SUCCESS;
        }

        if line.trim().is_empty() {
            continue;
        }

        let result = run(&mut vm, &mut env, &mut scope, &mut session, &line);
        let exit = matches!(result, Ok(End::Exit(_)));
        let code = report(result);
        if exit {
            return code;
        }
    }
}

fn run_file(path: &str, args: &[String]) -> Result<End, Errors> {
    let mut vm = Vm::new(io::stdout())
        .input(|line| io::stdin().read_line(line))
        .args(args);
    let (env, scope) = prelude::load(&mut vm);
    let (program, resolved, files) = check_file(main_file(path), &env)?;
    let bytecode = compiler::compile(&program, &resolved, &scope);
    end(vm.run(&bytecode), &files)
}

// Runs the tests with `part` in their names of a file, or of all files in a
// folder, and tells whether nothing is wrong.
fn test(path: &str, part: &str) -> Result<bool, Errors> {
    let (mut passed, mut failed, mut broken) = (0, 0, 0);
    if Path::new(path).is_dir() {
        for file in modules::files(Path::new(path))? {
            let source = fs::read_to_string(Path::new(path).join(&file));
            // That a file cannot be read is an error below.
            if source.is_ok_and(|source| !testing::has_test(&source, part)) {
                continue;
            }
            let file = file.to_string_lossy();
            let main = Main {
                dir: path,
                file: &file,
                shown: &file,
            };
            outln!("{file}");
            match test_file(main, part) {
                Ok((ok, bad)) => {
                    passed += ok;
                    failed += bad;
                }
                Err(errors) => {
                    let _ = report(Err(errors));
                    broken += 1;
                }
            }
            outln!();
        }
    } else {
        let main = Main {
            shown: path,
            ..main_file(path)
        };
        (passed, failed) = test_file(main, part)?;
    }
    if passed + failed + broken == 0 {
        if !part.is_empty() {
            return Err(format!("no tests with {part:?} in the name").into());
        }
        outln!("no tests");
        return Ok(true);
    }
    let broken_files = match broken {
        0 => String::new(),
        1 => ", 1 file with errors".to_string(),
        n => format!(", {n} files with errors"),
    };
    outln!("{passed} passed, {failed} failed{broken_files}");
    Ok(failed + broken == 0)
}

// How many tests pass and how many fail.
fn test_file(main: Main, part: &str) -> Result<(usize, usize), Errors> {
    let mut vm = Vm::new(io::stdout()).input(|line| io::stdin().read_line(line));
    let (env, scope) = prelude::load(&mut vm);
    let (program, resolved, files) = check_file(main, &env)?;
    let (setup, tests) = compiler::compile_tests(program, &resolved, &scope);
    vm.run(&setup).map_err(|e| files.located(e.pos, e))?;
    let (mut passed, mut failed) = (0, 0);
    for test in tests.iter().filter(|test| test.name.contains(part)) {
        let name = &test.name;
        let Some((pos, message)) = test.problem(vm.run(&test.bytecode).err()) else {
            outln!("ok      {name}");
            passed += 1;
            continue;
        };
        let message = files.located(pos, format!("{pos}: {message}"));
        outln!("FAILED  {name}");
        for line in message.lines() {
            outln!("        {line}");
        }
        failed += 1;
    }
    Ok((passed, failed))
}

// A file with the modules in its own folder.
fn main_file(path: &str) -> Main<'_> {
    let dir = Path::new(path).parent().and_then(Path::to_str);
    let file = Path::new(path).file_name().and_then(OsStr::to_str);
    Main {
        dir: dir.unwrap_or(""),
        file: file.unwrap_or(path),
        shown: "",
    }
}

// Checks the files in a folder and tells whether none has errors.
fn check(dir: &str) -> Result<bool, Errors> {
    let (files, messages) = check_folder(dir)?;
    if files == 0 {
        outln!("no files to check");
        return Ok(true);
    }
    for (kind, message) in &messages {
        errln!("{kind}: {message}");
    }
    let count = |n: usize, what: &str| match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    };
    let errors = messages.iter().filter(|(kind, _)| *kind == ERROR).count();
    outln!(
        "{} checked, {}, {}",
        count(files, "file"),
        count(errors, ERROR),
        count(messages.len() - errors, WARNING)
    );
    Ok(errors == 0)
}

const ERROR: &str = "error";
const WARNING: &str = "warning";

// `ERROR` or `WARNING`, and the text.
type Message = (&'static str, String);

// The number of files in the folder and the errors and warnings in them.
// Those of a module come up again with each file that uses it, but are here
// once.
fn check_folder(dir: &str) -> Result<(usize, Vec<Message>), String> {
    let env = prelude::env();
    let files = modules::files(Path::new(dir))?;
    let mut messages = Vec::new();
    let mut seen = HashSet::new();
    for file in &files {
        let file = file.to_string_lossy();
        let main = Main {
            dir,
            file: &file,
            shown: &file,
        };
        let (warnings, checked) = find_errors(main, &env);
        let errors = checked.err().map_or(Vec::new(), |Errors(errors)| errors);
        let warnings = warnings.into_iter().map(|message| (WARNING, message));
        let errors = errors.into_iter().map(|message| (ERROR, message));
        messages.extend(warnings.chain(errors).filter(|m| seen.insert(m.clone())));
    }
    Ok((files.len(), messages))
}

type Checked = Result<(Program, Resolved, Files), Errors>;

fn check_file(main: Main, env: &Env) -> Checked {
    let (warnings, checked) = find_errors(main, env);
    for warning in warnings {
        errln!("{WARNING}: {warning}");
    }
    checked
}

// The warnings of a file, and the program in it unless it has errors.
fn find_errors(main: Main, env: &Env) -> (Vec<String>, Checked) {
    let path = Path::new(main.dir).join(main.file);
    let loaded = fs::read_to_string(&path)
        .map_err(|e| Errors::from(modules::cannot_read(&path, &e)))
        .and_then(|source| {
            let earlier = Session::default();
            let loaded = modules::load(main, source, env.next_id(), &earlier, modules::read);
            loaded.map_err(Errors::from)
        });
    let (program, Session { files, .. }, mut warnings) = match loaded {
        Ok(loaded) => loaded,
        Err(errors) => return (Vec::new(), Err(errors)),
    };
    let checked = checker::check(&program, env);
    warnings.extend(checked.warnings);
    // The whole file is known, so top-level variables get their warnings too.
    warnings.extend(checker::finish(&checked.env));
    let result = no_errors(&checked.errors, &files);
    let result = result.map(|()| (program, checked.resolved, files.clone()));
    (located(warnings, &files), result)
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

// How a program ends without an error.
enum End {
    Value(Value),
    // By `exit`, with the code.
    Exit(u8),
}

fn end(result: Result<Value, RuntimeError>, files: &Files) -> Result<End, Errors> {
    match result {
        Ok(value) => Ok(End::Value(value)),
        Err(RuntimeError {
            kind: RuntimeErrorKind::Exit(code),
            ..
        }) => Ok(End::Exit(code)),
        Err(e) => Err(files.located(e.pos, e).into()),
    }
}

fn report(result: Result<End, Errors>) -> ExitCode {
    match result {
        Ok(End::Exit(code)) => ExitCode::from(code),
        Ok(End::Value(Value::Unit)) => ExitCode::SUCCESS,
        Ok(End::Value(value)) => {
            outln!("{value}");
            ExitCode::SUCCESS
        }
        Err(Errors(messages)) => {
            for message in messages {
                errln!("{ERROR}: {message}");
            }
            ExitCode::FAILURE
        }
    }
}

fn no_errors(errors: &[CheckError], files: &Files) -> Result<(), Errors> {
    if errors.is_empty() {
        return Ok(());
    }
    let located = errors.iter().map(|e| files.located(e.pos, e));
    Err(Errors(located.collect()))
}

fn located(mut warnings: Vec<Warning>, files: &Files) -> Vec<String> {
    warnings.sort_by_key(|w| w.pos);
    let located = warnings.iter().map(|w| files.located(w.pos, w));
    located.collect()
}

fn run(
    vm: &mut Vm<io::Stdout>,
    env: &mut Env,
    scope: &mut Scope,
    session: &mut Session,
    line: &str,
) -> Result<End, Errors> {
    let (program, next, _) = modules::load(
        Main::default(),
        line.to_string(),
        env.next_id(),
        session,
        modules::read,
    )?;
    let mut tests = program.tests().map(|test| test.function.pos);
    if let Some(pos) = tests.find(|pos| pos.file == 0) {
        return Err(format!("{pos}: tests can only be in a file").into());
    }
    let checked = checker::check(&program, env);
    for warning in located(checked.warnings, &next.files) {
        errln!("{WARNING}: {warning}");
    }
    no_errors(&checked.errors, &next.files)?;
    let bytecode = compiler::compile(&program, &checked.resolved, scope);
    let end = end(vm.run(&bytecode), &next.files)?;
    *env = checked.env;
    *scope = bytecode.scope;
    *session = next;
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_of_a_folder() {
        let dir = env::temp_dir().join(format!("rock-check-{}", std::process::id()));
        fs::create_dir_all(dir.join("shapes")).unwrap();
        for (file, source) in [
            ("a.rk", "use shapes::circle;\nlet q = circle::area(1);"),
            ("b.rk", "use shapes::circle;\nprint(circle::area(1));"),
            (
                "shapes/circle.rk",
                "pub fn area(r: int) -> int { let x = 1; r + true }",
            ),
            ("shapes/alone.rk", "use shapes::nope;"),
            ("z.rk", "print(1);"),
        ] {
            fs::write(dir.join(file), source).unwrap();
        }
        let found = check_folder(dir.to_str().unwrap());
        fs::remove_dir_all(&dir).unwrap();
        let (files, messages) = found.unwrap();
        let messages: Vec<String> = (messages.iter())
            .map(|(kind, message)| format!("{kind}: {message}"))
            .collect();
        assert_eq!(files, 5);
        let missing = dir.join("shapes/nope.rk");
        assert_eq!(
            messages,
            [
                "warning: a.rk:2:5: unused variable: q".to_string(),
                "warning: shapes/circle.rk:1:34: unused variable: x".to_string(),
                "error: shapes/circle.rk:1:45: expected int, found bool".to_string(),
                format!(
                    "error: shapes/alone.rk:1:5: cannot find '{}' or '{}'",
                    missing.display(),
                    dir.join("shapes.rk").display()
                ),
            ]
        );
    }
}
