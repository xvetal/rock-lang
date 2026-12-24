use std::collections::HashMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::ast::Program;
use crate::lexer::{self, Pos};
use crate::parser::{Declared, Parser, Use, UsePath};
use crate::prelude::{OPTION, RESULT};

// The names of the files of a program, by the `file` of a position. That of
// the first one, which is run, is empty.
#[derive(Debug, Default)]
pub struct Files(Vec<String>);

impl Files {
    // `message`, which starts with `pos`, with the name of its file.
    pub fn located(&self, pos: Pos, message: impl ToString) -> String {
        self.in_file(pos.file, message)
    }

    fn in_file(&self, file: usize, message: impl ToString) -> String {
        match self.0.get(file) {
            Some(name) if !name.is_empty() => format!("{name}:{}", message.to_string()),
            _ => message.to_string(),
        }
    }
}

struct File {
    module: String,
    parser: Parser,
    uses: Vec<Use>,
}

// Reads the modules that `source` of the file at `path` uses, directly or
// through each other, and makes one program of them. `read` gives the source
// of a module by the folder of the program and the path from there.
pub fn load(
    path: &str,
    source: String,
    first_id: usize,
    read: impl Fn(&Path, &Path) -> io::Result<String>,
) -> Result<(Program, Files), Vec<String>> {
    let path = Path::new(path);
    let dir = path.parent().unwrap_or(Path::new(""));
    // A module that uses the main file finds it, as any other, only once.
    let main = match path.extension() {
        Some(extension) if extension == EXTENSION => path.file_stem(),
        _ => None,
    };
    let main = main.map_or(String::new(), |name| name.to_string_lossy().into_owned());
    let mut sources = vec![(main, source)];
    let mut names = Files(vec![String::new()]);
    let mut files: Vec<File> = Vec::new();
    let mut errors = Vec::new();
    while files.len() < sources.len() {
        let index = files.len();
        let (module, source) = &sources[index];
        let module = module.clone();
        let tokens = lexer::tokenize_file(source, index).unwrap_or_else(|e| {
            errors.push(names.in_file(index, e));
            lexer::tokenize_file("", index).expect("no tokens")
        });
        let mut parser = Parser::file(tokens, index == 0);
        let paths = parser.uses().unwrap_or_else(|e| {
            errors.push(names.located(e.pos, e));
            Vec::new()
        });
        let mut uses = Vec::new();
        for path in &paths {
            match find(path, dir, &read) {
                Ok((used, source)) => {
                    if !sources.iter().any(|(name, _)| *name == used.module) {
                        names.0.push(file_of(&used.module).display().to_string());
                        sources.push((used.module.clone(), source));
                    }
                    uses.push(used);
                }
                Err((pos, message)) => {
                    errors.push(names.located(pos, format!("{pos}: {message}")));
                }
            }
        }
        files.push(File {
            module,
            parser,
            uses,
        });
    }
    // The names that a broken file declares are not known.
    if !errors.is_empty() {
        return Err(errors);
    }
    let program = link(files, first_id, &names)?;
    Ok((program, names))
}

// What `path` in a `use` stands for, with the source of its module:
// `shapes::circle` is the file `shapes/circle.rk` or a name in `shapes.rk`.
fn find(
    path: &UsePath,
    dir: &Path,
    read: impl Fn(&Path, &Path) -> io::Result<String>,
) -> Result<(Use, String), (Pos, String)> {
    let words: Vec<&str> = path.iter().map(|(_, word)| word.as_str()).collect();
    let (start, _) = path[0];
    let (pos, name) = path.last().expect("a path has a word");
    let open = |module: &str| match read(dir, &file_of(module)) {
        Ok(source) => Ok(Some(source)),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(e) => Err((start, cannot_read(&dir.join(file_of(module)), &e))),
    };
    let shown = |module: &str| format!("'{}'", dir.join(file_of(module)).display());
    let used = |module: String, whole| Use {
        module,
        name: name.clone(),
        pos: *pos,
        whole,
    };
    let module = words.join("::");
    let source = open(&module)?;
    let outer = words[..words.len() - 1].join("::");
    if outer.is_empty() {
        return match source {
            Some(source) => Ok((used(module, true), source)),
            None => Err((start, format!("cannot find {}", shown(&module)))),
        };
    }
    match (source, open(&outer)?) {
        // Otherwise a new file could change what an old `use` means.
        (Some(_), Some(source)) if declares(&source, name) => Err((
            *pos,
            format!("{name} is both a file and a name in module {outer}"),
        )),
        (Some(source), _) => Ok((used(module, true), source)),
        (None, Some(source)) => Ok((used(outer, false), source)),
        (None, None) => {
            let message = format!("cannot find {} or {}", shown(&module), shown(&outer));
            Err((start, message))
        }
    }
}

// A broken file is reported if the program uses it.
fn declares(source: &str, name: &str) -> bool {
    lexer::tokenize(source).is_ok_and(|tokens| {
        let declared = Parser::file(tokens, false).declared();
        declared.iter().any(|item| item.name == name)
    })
}

// The path of the module `shapes::circle` from the folder of the program.
fn file_of(module: &str) -> PathBuf {
    let path: PathBuf = module.split("::").collect();
    path.with_extension(EXTENSION)
}

// Reads `file` in `dir`. Where the file system ignores the case of names,
// `use shapes::Circle;` must still not find `shapes/circle.rk`.
pub fn read(dir: &Path, file: &Path) -> io::Result<String> {
    let mut path = dir.to_path_buf();
    for part in file {
        let folder = if path.as_os_str().is_empty() {
            Path::new(".")
        } else {
            &path
        };
        let mut found = false;
        for entry in fs::read_dir(folder)? {
            found |= entry?.file_name() == part;
        }
        if !found {
            return Err(ErrorKind::NotFound.into());
        }
        path.push(part);
    }
    fs::read_to_string(path)
}

const EXTENSION: &str = "rk";

pub fn cannot_read(path: &Path, error: &io::Error) -> String {
    format!("cannot read '{}': {error}", path.display())
}

fn link(files: Vec<File>, mut next_id: usize, names: &Files) -> Result<Program, Vec<String>> {
    // A program of one file keeps its names, as the REPL does.
    let several = files.len() > 1;
    let mut declared: Vec<Vec<Declared>> = Vec::new();
    for (i, file) in files.iter().enumerate() {
        let mut found = if several {
            file.parser.declared()
        } else {
            Vec::new()
        };
        for Declared { name, own, .. } in &mut found {
            // Every file has these, so its own ones are duplicates.
            if [OPTION, RESULT].contains(&name.as_str()) {
                continue;
            }
            *own = format!("{name}#{next_id}");
            if i > 0 {
                *own += &format!("@{}", file.module.replace("::", "/"));
            }
            next_id += 1;
        }
        declared.push(found);
    }
    let modules: HashMap<String, Vec<Declared>> = (files.iter())
        .map(|file| file.module.clone())
        .zip(declared.iter().cloned())
        .collect();
    let mut errors = Vec::new();
    let mut whole = Program::default();
    // From the last file, so that of two methods with one name the checker
    // reports the one in the file that uses the other.
    for (file, own) in files.into_iter().zip(&declared).rev() {
        let mut parser = file.parser.first_id(next_id);
        parser.link(own, &file.uses, &modules);
        let (program, id) = parser.parse_file();
        next_id = id;
        match program {
            Ok(program) => {
                whole.stmts.extend(program.stmts);
                whole.expr = whole.expr.or(program.expr);
                whole.type_names.extend(program.type_names);
                whole.trait_names.extend(program.trait_names);
            }
            Err(found) => errors.extend(found),
        }
    }
    if errors.is_empty() {
        Ok(whole)
    } else {
        errors.sort_by_key(|e| e.pos);
        let located = errors.iter().map(|e| names.located(e.pos, e));
        Err(located.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::checker;
    use crate::compiler::compile;
    use crate::prelude;
    use crate::vm::Vm;

    const GEO: (&str, &str) = (
        "geo.rk",
        "pub struct Point { pub x: int, pub y: int }
impl Point { pub fn new(x: int, y: int) -> Point { Point { x, y } } }
pub trait Shape { fn area(&self) -> int; }
pub enum Color { Red, Mix(int) }
pub fn total<T: Shape>(shapes: [T]) -> int {
    let mut sum = 0;
    for s in shapes { sum += s.area(); }
    sum
}
pub fn half(a: int, b: int) -> int { a / b }",
    );

    // What the program in `main.rk` prints, or its errors. Warnings go first.
    fn run(main: &str, modules: &[(&str, &str)]) -> Result<String, Vec<String>> {
        let mut out = Vec::new();
        let mut vm = Vm::new(&mut out);
        let (env, scope) = prelude::load(&mut vm);
        let read = |_: &Path, path: &Path| {
            let mut files = [&[("main.rk", main)], modules].concat().into_iter();
            let found = files.find(|(file, _)| Path::new(file) == path);
            (found.map(|(_, s)| s.to_string())).ok_or(ErrorKind::NotFound.into())
        };
        let (program, files) = load("dir/main.rk", main.to_string(), env.next_id(), read)?;
        let checked = checker::check(&program, &env);
        let mut messages: Vec<String> = (checked.warnings.iter())
            .map(|w| files.located(w.pos, w))
            .collect();
        messages.extend(checked.errors.iter().map(|e| files.located(e.pos, e)));
        if !messages.is_empty() {
            return Err(messages);
        }
        let bytecode = compile(&program, &checked.resolved, &scope);
        vm.run(&bytecode)
            .map_err(|e| vec![files.located(e.pos, e)])?;
        Ok(String::from_utf8(out).unwrap())
    }

    fn output(main: &str) -> String {
        run(main, &[GEO]).unwrap()
    }

    fn errors(main: &str) -> Vec<String> {
        run(main, &[GEO]).unwrap_err()
    }

    #[test]
    fn names_with_a_prefix() {
        assert_eq!(
            output(
                "use geo;
                 struct Sq { a: int }
                 impl geo::Shape for Sq { fn area(&self) -> int { self.a * self.a } }
                 fn area<T: geo::Shape>(s: T) -> int { s.area() }
                 fn code(c: geo::Color) -> int {
                     match c { geo::Color::Red => 0, geo::Color::Mix(n) => n }
                 }
                 let geo::Point { x, y } = geo::Point { x: 5, ..geo::Point::new(1, 2) };
                 print((x, y));
                 print(geo::total([Sq { a: 2 }, Sq { a: 3 }]));
                 print(area(Sq { a: 4 }));
                 print(code(geo::Color::Mix(7)));
                 let f = geo::half;
                 print(\"{f(8, 2)} {geo::Color::Red}\");"
            ),
            "(5, 2)\n13\n16\n7\n4 Red\n"
        );
    }

    #[test]
    fn names_without_a_prefix() {
        assert_eq!(
            output(
                "use geo::{Point, Color,};
                 use geo::half;
                 print(Point::new(1, 2) == Point { x: 1, y: 2 });
                 print(Color::Mix(half(6, 2)));"
            ),
            "true\nMix(3)\n"
        );
        assert_eq!(
            errors("use geo::Point;\nprint(half(1, 1));\nprint(geo::half(1, 1));"),
            [
                "2:7: undefined function: half",
                "3:7: unknown type or module: geo"
            ]
        );
        assert_eq!(
            errors("use geo;\nprint(half(1, 1));"),
            ["2:7: undefined function: half"]
        );
    }

    #[test]
    fn a_variable_can_have_the_name_of_a_module() {
        assert_eq!(
            output("use geo;\nlet geo = 1;\nprint(geo + geo::half(4, 2));"),
            "3\n"
        );
    }

    #[test]
    fn files_do_not_share_names() {
        let modules = [
            (
                "a.rk",
                "use b;\npub fn f() -> int { g() + b::f() }\nfn g() -> int { 1 }",
            ),
            ("b.rk", "pub fn f() -> int { g() }\nfn g() -> int { 10 }"),
        ];
        let main = "use a;\nfn g() -> int { 100 }\nprint(a::f() + g());";
        assert_eq!(run(main, &modules).unwrap(), "111\n");
        assert_eq!(
            run("use a;\nprint(b::f());", &modules).unwrap_err(),
            ["2:7: unknown type or module: b"]
        );
        assert_eq!(
            run("use a::b;", &modules).unwrap_err(),
            ["1:8: no b in module a"]
        );
    }

    #[test]
    fn files_can_use_each_other() {
        let modules = [
            (
                "a.rk",
                "use b;\nuse main;
                 pub fn f(n: int) -> int { if n == 0 { main::end() } else { b::f(n - 1) } }",
            ),
            ("b.rk", "use a;\npub fn f(n: int) -> int { a::f(n) + 1 }"),
        ];
        let main = "use a;\nuse b;\npub fn end() -> int { 5 }\nprint(a::f(3) + b::f(0));";
        assert_eq!(run(main, &modules).unwrap(), "14\n");
    }

    #[test]
    fn methods_work_in_every_file() {
        let modules = [
            (
                "a.rk",
                "use geo;\npub fn p() -> geo::Point { geo::Point::new(3, 4) }",
            ),
            GEO,
            (
                "b.rk",
                "use geo::Point;\nimpl Point { pub fn sum(&self) -> int { self.x + self.y } }",
            ),
        ];
        let main = "use a;\nuse b;\nprint(a::p().sum());";
        assert_eq!(run(main, &modules).unwrap(), "7\n");
    }

    #[test]
    fn missing_file() {
        assert_eq!(
            errors("use nope;\nuse geo;\nuse other::x;"),
            [
                "1:5: cannot find 'dir/nope.rk'",
                "3:5: cannot find 'dir/other/x.rk' or 'dir/other.rk'"
            ]
        );
        assert_eq!(
            run("use a;", &[("a.rk", "use nope;")]).unwrap_err(),
            ["a.rk:1:5: cannot find 'dir/nope.rk'"]
        );
    }

    const CIRCLE: (&str, &str) = (
        "shapes/circle.rk",
        "pub struct Circle { pub r: int }
pub fn area(c: Circle) -> int { 3 * c.r * c.r }
fn secret() {}
pub fn fail() -> int { 1 / 0 }",
    );

    #[test]
    fn folders() {
        let modules = [
            CIRCLE,
            ("shapes.rk", "pub fn count() -> int { 2 }"),
            (
                "shapes/square.rk",
                "use shapes::circle;\nuse shapes::count;
pub fn side() -> int { circle::area(circle::Circle { r: count() }) }",
            ),
            ("a/b/c.rk", "pub enum E { X }"),
        ];
        let main = "use shapes::{circle, square, count};
use shapes::circle::Circle;
use shapes::circle::{area, fail,};
use a::b::c;
use a::b::c::E;
use shapes;
print((circle::area(Circle { r: 1 }), area(Circle { r: 3 }), square::side()));
print((count(), shapes::count(), c::E::X == E::X));";
        assert_eq!(run(main, &modules).unwrap(), "(3, 27, 12)\n(2, 2, true)\n");
    }

    #[test]
    fn folder_errors() {
        let shapes = ("shapes.rk", "fn circle() {}\npub fn f() {}");
        let other = ("b/circle.rk", "");
        for (main, modules, errors) in [
            (
                "use shapes::circle;",
                &[] as &[_],
                &["1:5: cannot find 'dir/shapes/circle.rk' or 'dir/shapes.rk'"] as &[_],
            ),
            (
                "use shapes::circle;",
                &[CIRCLE, shapes],
                &["1:13: circle is both a file and a name in module shapes"],
            ),
            (
                "use shapes::circle;\nuse b::circle;",
                &[CIRCLE, other],
                &["2:8: circle is already declared"],
            ),
            (
                "use shapes::circle;\nshapes::circle::area(1);",
                &[CIRCLE],
                &["2:1: unknown module: shapes"],
            ),
            (
                "use shapes::circle::{area, nope, secret};\nuse shapes::nope;",
                &[CIRCLE, ("shapes.rk", "")],
                &[
                    "1:28: no nope in module shapes::circle",
                    "1:34: secret is private in module shapes::circle",
                    "2:13: no nope in module shapes",
                ],
            ),
            (
                "use shapes::circle;\nprint(circle::fail());",
                &[CIRCLE],
                &["shapes/circle.rk:4:26: division by zero"],
            ),
            (
                "use shapes::circle;\nstruct Circle {}
let _c: Circle = circle::Circle { r: 1 };",
                &[CIRCLE],
                &["3:18: expected Circle, found shapes::circle::Circle"],
            ),
            (
                "use shapes::;",
                &[],
                &["1:13: expected name from the module, found ';'"],
            ),
        ] {
            assert_eq!(run(main, modules).unwrap_err(), errors, "{main}");
        }
    }

    #[test]
    fn files_are_found_by_their_exact_names() {
        let dir = Path::new("src");
        assert!(read(dir, Path::new("modules.rs")).is_ok());
        assert!(read(Path::new(""), Path::new("src/modules.rs")).is_ok());
        for file in [
            "Modules.rs",
            "nope.rs",
            "nope/modules.rs",
            "modules.rs/a.rs",
        ] {
            assert!(read(dir, Path::new(file)).is_err(), "{file}");
        }
        assert!(read(Path::new(""), Path::new("SRC/modules.rs")).is_err());
    }

    #[test]
    fn missing_name() {
        assert_eq!(
            errors("use geo::{Point, volume};\nuse geo;\ngeo::volume(1);\nlet a: geo::Zed = 1;"),
            [
                "1:18: no volume in module geo",
                "3:6: no volume in module geo",
                "4:13: no Zed in module geo"
            ]
        );
    }

    #[test]
    fn private_names() {
        let module = [(
            "a.rk",
            "struct Secret { n: int }
impl Secret { pub fn get(&self) -> int { self.n } }
fn helper() -> Secret { Secret { n: 5 } }
pub fn make() -> Secret { helper() }
trait Hidden {}
struct both {}
pub fn both() -> int { 1 }",
        )];
        let main = "use a;\nuse a::both;\nprint(a::make().get() + both() + a::both());";
        assert_eq!(run(main, &module).unwrap(), "7\n");
        assert_eq!(
            run(
                "use a;\nuse a::{make, helper};\na::helper();\nlet s: a::Secret = a::make();
fn f<T: a::Hidden>(t: T) {}\nprint(\"{a::helper()}\");",
                &module
            )
            .unwrap_err(),
            [
                "2:15: helper is private in module a",
                "3:4: helper is private in module a",
                "4:11: Secret is private in module a",
                "5:12: Hidden is private in module a",
                "6:12: helper is private in module a"
            ]
        );
    }

    #[test]
    fn misplaced_pub() {
        let error = "'pub' must come before 'fn', 'struct', 'enum' or 'trait'";
        for code in ["pub let a = 1;", "pub impl P {}", "pub 1;", "pub use geo;"] {
            assert_eq!(errors(code), [format!("1:1: {error}")], "{code}");
            let module = [("a.rk", code)];
            let expected = [format!("a.rk:1:1: {error}")];
            assert_eq!(run("use a;", &module).unwrap_err(), expected, "{code}");
        }
        assert_eq!(
            errors("fn f() {\n  pub fn g() {}\n  pub struct P {}\n}"),
            [
                "2:3: 'pub' cannot be used in a block",
                "3:3: 'pub' cannot be used in a block"
            ]
        );
        assert_eq!(
            errors("fn f( {}\npub fn g() { 1 + }"),
            [
                "1:7: expected parameter name, found '{'",
                "2:18: expected expression, found '}'"
            ]
        );
        for (code, error) in [
            (
                "enum E { A { pub x: int } }",
                "1:14: expected field name, found 'pub'",
            ),
            (
                "trait T { pub fn f(&self); }",
                "1:11: methods of a trait cannot have 'pub'",
            ),
            (
                "trait T { fn f(&self); } impl T for int { pub fn f(&self) {} }",
                "1:43: methods of a trait cannot have 'pub'",
            ),
            (
                "fn f(pub a: int) {}",
                "1:6: expected parameter name, found 'pub'",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
    }

    #[test]
    fn pub_changes_nothing_in_one_file() {
        let main = "pub struct P { pub x: int, y: int }
impl P { pub fn a(&self) -> int { self.b() } fn b(&self) -> int { self.y } }
pub fn f() -> P { P { x: 1, y: 2 } }
let P { x, y } = f();
print((x, y, f().a(), f().b(), P::b(&f())));";
        assert_eq!(output(main), "(1, 2, 2, 2, 2)\n");
    }

    const STACK: (&str, &str) = (
        "stack.rk",
        "pub struct Stack<T> { items: [T], pub name: str }
impl<T> Stack<T> {
    pub fn new(name: str) -> Stack<T> { Stack { items: [], name } }
    pub fn push(&mut self, x: T) { self.check(); self.items.push(x); }
    pub fn len(&self) -> int { self.items.len() }
    fn check(&self) {}
    fn make() -> int { 1 }
}",
    );

    #[test]
    fn public_fields_and_methods() {
        let main = "use stack::Stack;
let mut s: Stack<int> = Stack::new(\"a\");
s.push(1);
Stack::push(&mut s, 2);
s.name.push('!');
print((s.name, s.len()));
let Stack { name, .. } = s;
let t = Stack { name: name + \"?\", ..s };
print(t);
print(t == s);";
        assert_eq!(
            run(main, &[STACK]).unwrap(),
            "(\"a!\", 2)\nStack { items: [1, 2], name: \"a!?\" }\nfalse\n"
        );
    }

    #[test]
    fn private_fields_and_methods() {
        let start = "use stack::Stack;\nlet mut s: Stack<int> = Stack::new(\"a\"); s.push(1);\n";
        for (code, error) in [
            ("s.items;", "3:3: field items of Stack is private"),
            ("s.items.push(2);", "3:3: field items of Stack is private"),
            ("s.items = [];", "3:3: field items of Stack is private"),
            ("s.items[0] += 1;", "3:3: field items of Stack is private"),
            (
                "let _r = &mut s.items;",
                "3:17: field items of Stack is private",
            ),
            ("(|| s.items)();", "3:7: field items of Stack is private"),
            (
                "print(\"{s.items}\");",
                "3:11: field items of Stack is private",
            ),
            ("s.check();", "3:3: method check of Stack is private"),
            ("Stack::check(&s);", "3:1: method check of Stack is private"),
            ("Stack::make();", "3:1: method make of Stack is private"),
            (
                "let _f = Stack::make;",
                "3:10: method make of Stack is private",
            ),
            (
                "Stack { items: [1], name: \"\" };",
                "3:9: field items of Stack is private",
            ),
            (
                "Stack { items: [1], ..s };",
                "3:9: field items of Stack is private",
            ),
            (
                "Stack { name: \"\" };",
                "3:1: cannot make Stack here: field items is private",
            ),
            (
                "let Stack { items: _, .. } = s;",
                "3:13: field items of Stack is private",
            ),
            (
                "let Stack { name: _ } = s;",
                "3:5: Stack has private fields, so its pattern needs '..'",
            ),
        ] {
            let errors = run(&format!("{start}{code}"), &[STACK]).unwrap_err();
            assert_eq!(errors, [error], "{code}");
        }
    }

    #[test]
    fn methods_are_private_to_the_file_of_their_impl() {
        let geo = (
            "geo.rk",
            "pub struct P { x: int }\npub fn p() -> P { P { x: 1 } }",
        );
        let user = ("a.rk", "use geo;\npub fn f() -> int { geo::p().sum() }");
        let main =
            "use a;\nuse geo::{P, p};\nimpl P { fn sum(&self) -> int { 5 } }\nprint(p().sum());";
        assert_eq!(run(main, &[geo]).unwrap_err().len(), 1);
        assert_eq!(run(&main.replace("use a;", ""), &[geo]).unwrap(), "5\n");
        assert_eq!(
            run(main, &[geo, user]).unwrap_err(),
            ["a.rk:2:30: method sum of P is private"]
        );
    }

    #[test]
    fn module_without_use() {
        for (code, error) in [
            ("geo::half(1, 1);", "1:1: unknown type or module: geo"),
            ("geo::Point { x: 1 };", "1:1: unknown type or module: geo"),
            ("geo::Point::new(1, 2);", "1:1: unknown module: geo"),
            ("let a: [geo::Point] = [];", "1:9: unknown module: geo"),
            ("fn f<T: geo::Shape>(_t: T) {}", "1:9: unknown module: geo"),
            (
                "struct A {} impl geo::Shape for A {}",
                "1:18: unknown module: geo",
            ),
            (
                "match 1 { geo::Color::Red => 1 };",
                "1:11: unknown module: geo",
            ),
            (
                "match 1 { geo::Red => 1 };",
                "1:11: unknown type or module: geo",
            ),
        ] {
            assert_eq!(errors(code)[0], error, "{code}");
        }
    }

    #[test]
    fn a_module_name_cannot_be_declared() {
        assert_eq!(
            errors("use geo;\nlet geo::x = 1;"),
            [
                "2:5: expected variable name after 'let', found 'geo::x'",
                "2:10: no x in module geo"
            ]
        );
    }

    #[test]
    fn modules_only_declare() {
        for code in ["print(1);", "let a = 1;", "1 + 1", "{ let a = 1; }"] {
            let module = format!("fn f() {{}}\n{code}\nlet b = 2;");
            assert_eq!(
                run("use a;", &[("a.rk", &module)]).unwrap_err()[0],
                "a.rk:2:1: a module can only have declarations",
                "{code}"
            );
        }
    }

    #[test]
    fn use_goes_first() {
        let error = "2:1: 'use' must come before other code";
        assert_eq!(errors("let a = 1;\nuse geo;"), [error]);
        assert_eq!(errors("fn f() {\nuse geo; }"), [error]);
    }

    #[test]
    fn taken_names() {
        assert_eq!(
            errors("use geo::{Point, half};\nstruct Point { a: int }\nfn half() {}"),
            [
                "1:11: Point is already declared",
                "1:18: half is already declared"
            ]
        );
        assert_eq!(
            errors("use geo;\nuse geo;\nuse geo::Point;\nuse geo::Point;"),
            [
                "2:5: geo is already declared",
                "4:10: Point is already declared"
            ]
        );
        assert_eq!(
            errors("use geo;\nstruct geo {}"),
            ["1:5: geo is already declared"]
        );
    }

    #[test]
    fn duplicates() {
        assert_eq!(
            errors("use geo;\nstruct Option {}"),
            ["2:8: duplicate type: Option"]
        );
        assert_eq!(
            errors("use geo;\nimpl geo::Point { fn new() -> int { 1 } }"),
            ["2:22: duplicate function: Point::new"]
        );
    }

    #[test]
    fn types_with_one_name_show_their_modules() {
        assert_eq!(
            errors(
                "use geo;\nstruct Point { a: int }
let _p: geo::Point = Point { a: 1 };
let _q: Point = geo::Point::new(1, 2);
let _r: geo::Point = 1;"
            ),
            [
                "3:22: expected geo::Point, found Point",
                "4:17: expected Point, found geo::Point",
                "5:22: expected Point, found int"
            ]
        );
    }

    #[test]
    fn errors_name_the_file() {
        let module = [("a.rk", "fn f() -> int { true }\nfn g(x: int) {}")];
        assert_eq!(
            run("use a;\nlet _b: int = \"\";", &module).unwrap_err(),
            [
                "a.rk:2:6: unused variable: x",
                "2:15: expected int, found str",
                "a.rk:1:17: expected int, found bool"
            ]
        );
        assert_eq!(
            run("use a;", &[("a.rk", "fn f( {")]).unwrap_err(),
            ["a.rk:1:7: expected parameter name, found '{'"]
        );
        assert_eq!(
            run("use a;", &[("a.rk", "fn f() { \"a }")]).unwrap_err(),
            ["a.rk:1:10: unterminated string"]
        );
        assert_eq!(
            errors("use geo;\ngeo::half(1, 0);"),
            ["geo.rk:10:40: division by zero"]
        );
        assert_eq!(errors("use geo;\n1 / 0;"), ["2:3: division by zero"]);
    }

    #[test]
    fn same_places_of_two_files_do_not_mix() {
        // Both closures are at 1:22, by which the checker keeps their types.
        let module = [(
            "a.rk",
            "pub fn f() { let g = |x| x + \"b\"; print(g(\"a\")); }",
        )];
        let main = "use a;     { let g = |x| x + 1;     print(g(1)); }\na::f();";
        assert_eq!(run(main, &module).unwrap(), "2\nab\n");
    }
}
