use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::ast::{Program, Stmt};
use crate::checker::{Warning, WarningKind};
use crate::lexer::{self, LIBRARY, Pos};
use crate::parser::{Declared, Names, Parser, Use, UsePath};
use crate::prelude::{OPTION, RESULT};

// The names of the files of a program, by the `file` of a position. That of
// the first one, which is run, is empty.
#[derive(Debug, Clone, Default)]
pub struct Files(Vec<String>);

impl Files {
    // `message`, which starts with `pos`, with the name of its file.
    pub fn located(&self, pos: Pos, message: impl ToString) -> String {
        self.in_file(pos.file, message)
    }

    fn in_file(&self, file: usize, message: impl ToString) -> String {
        match self.0.get(file.checked_sub(LIBRARY).unwrap_or(file)) {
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

// What a line of the REPL needs to know about the earlier ones. A program
// starts from an empty one.
#[derive(Debug, Clone, Default)]
pub struct Session {
    pub files: Files,
    // The name and the source of each file in `files`.
    sources: Vec<(String, String)>,
    // The names that each module declares.
    modules: HashMap<String, Vec<Declared>>,
    names: Names,
}

// Reads the modules that `source` of the file at `path` uses, directly or
// through each other, and makes one program of it and those that `earlier`
// does not have. `read` gives the source of a module by the folder of the
// program and the path from there. The warnings are for each `use` that its
// file does not need, which a line of the REPL cannot know.
pub fn load(
    path: &str,
    source: String,
    first_id: usize,
    earlier: &Session,
    read: impl Fn(&Path, &Path) -> io::Result<String>,
) -> Result<(Program, Session, Vec<Warning>), Vec<String>> {
    let path = Path::new(path);
    let dir = path.parent().unwrap_or(Path::new(""));
    // A module that uses the main file finds it, as any other, only once.
    let main = match path.extension() {
        Some(extension) if extension == EXTENSION => path.file_stem(),
        _ => None,
    };
    let main = main.map_or(String::new(), |name| name.to_string_lossy().into_owned());
    // The first file is always the one that is run.
    let mut sources = vec![(main, source)];
    sources.extend(earlier.sources.iter().skip(1).cloned());
    let mut names = Files(vec![String::new()]);
    names.0.extend(earlier.files.0.iter().skip(1).cloned());
    let loaded = sources.len();
    // A file may have changed since an earlier line used it.
    let read = |dir: &Path, file: &Path| {
        let mut known = earlier.sources.iter().skip(1);
        match known.find(|(module, _)| file_of(module) == file) {
            Some((_, source)) => Ok(source.clone()),
            None => read(dir, file),
        }
    };
    let mut files: Vec<File> = Vec::new();
    let mut errors = Vec::new();
    let mut index = 0;
    while index < sources.len() {
        let (module, source) = &sources[index];
        let module = module.clone();
        let number = if library(&module).is_some() {
            LIBRARY + index
        } else {
            index
        };
        let tokens = lexer::tokenize_file(source, number).unwrap_or_else(|e| {
            errors.push(names.in_file(index, e));
            lexer::tokenize_file("", index).expect("no tokens")
        });
        let mut parser = if index == 0 {
            Parser::new(tokens)
        } else {
            Parser::module(tokens)
        };
        let paths = parser.uses().unwrap_or_else(|e| {
            errors.push(names.located(e.pos, e));
            Vec::new()
        });
        let mut uses = Vec::new();
        for path in &paths {
            match find(path, dir, read) {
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
        index = loaded.max(index + 1);
    }
    // The names that a broken file declares are not known.
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut session = Session {
        files: names,
        sources,
        modules: earlier.modules.clone(),
        names: earlier.names.clone(),
    };
    let (program, warnings) = link(files, first_id, &mut session)?;
    Ok((program, session, warnings))
}

// What `path` in a `use` stands for, with the source of its module:
// `shapes::circle` is the file `shapes/circle.rk` or a name in `shapes.rk`.
fn find(
    path: &UsePath,
    dir: &Path,
    read: impl Fn(&Path, &Path) -> io::Result<String>,
) -> Result<(Use, String), (Pos, String)> {
    let words: Vec<&str> = (path.words.iter()).map(|(_, word)| word.as_str()).collect();
    let (start, _) = path.words[0];
    let last = path.words.last().expect("a path has a word");
    let (pos, name) = last;
    let (local_pos, local) = path.new_name.as_ref().unwrap_or(last);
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
        local: local.clone(),
        local_pos: *local_pos,
        whole,
    };
    if words[0] == "std" {
        let (module, source, whole) = find_in_library(&words).map_err(|e| (start, e))?;
        return Ok((used(module, whole), source.to_string()));
    }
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

// The standard library, whose modules every program can use.
const MODULES: [(&str, &str); 5] = [
    ("std::list", include_str!("std/list.rk")),
    ("std::math", include_str!("std/math.rk")),
    ("std::random", include_str!("std/random.rk")),
    ("std::text", include_str!("std/text.rk")),
    ("std::time", include_str!("std/time.rk")),
];

fn library(module: &str) -> Option<&'static str> {
    let found = MODULES.iter().find(|(name, _)| *name == module);
    found.map(|(_, source)| *source)
}

// Which module of the library `words` lead to, and whether they are its whole
// name.
fn find_in_library(words: &[&str]) -> Result<(String, &'static str, bool), String> {
    if words.len() == 1 {
        return Err("std is not a module, but std::math is".to_string());
    }
    let module = words.join("::");
    if let Some(source) = library(&module) {
        return Ok((module, source, true));
    }
    let outer = words[..words.len().max(3) - 1].join("::");
    match library(&outer) {
        Some(source) => Ok((outer, source, false)),
        None => Err(format!("no module {outer}")),
    }
}

// A broken file is reported if the program uses it.
fn declares(source: &str, name: &str) -> bool {
    lexer::tokenize(source).is_ok_and(|tokens| {
        let declared = Parser::module(tokens).declared();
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

// The first of `files` starts with the names in `session`, which then gets its
// own ones.
fn link(
    files: Vec<File>,
    mut next_id: usize,
    session: &mut Session,
) -> Result<(Program, Vec<Warning>), Vec<String>> {
    let mut declared: Vec<Vec<Declared>> = Vec::new();
    for (i, file) in files.iter().enumerate() {
        let mut found = file.parser.declared();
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
    let names = files.iter().map(|file| file.module.clone());
    session.modules.extend(names.zip(declared.iter().cloned()));
    let mut errors = Vec::new();
    let mut whole = Program::default();
    let mut unused = Vec::new();
    let mut extending = HashSet::new();
    let uses: HashMap<String, Vec<String>> = (files.iter())
        .map(|file| {
            let used = file.uses.iter().map(|used| used.module.clone());
            (file.module.clone(), used.collect())
        })
        .collect();
    // From the last file, so that of two methods with one name the checker
    // reports the one in the file that uses the other.
    for (i, (file, own)) in files.into_iter().zip(&declared).enumerate().rev() {
        let mut parser = file.parser.first_id(next_id);
        let none = Names::default();
        let earlier = if i == 0 { &session.names } else { &none };
        parser.link(earlier, own, &file.uses, &session.modules);
        let parsed = parser.parse_file();
        next_id = parsed.next_id;
        if i == 0 {
            session.names = parsed.names;
        }
        unused.extend(parsed.unused);
        match parsed.program {
            Ok(program) => {
                if extends_others(&program) {
                    extending.insert(file.module);
                }
                whole.stmts.extend(program.stmts);
                whole.expr = whole.expr.or(program.expr);
                whole.type_names.extend(program.type_names);
                whole.trait_names.extend(program.trait_names);
            }
            Err(found) => errors.extend(found),
        }
    }
    if errors.is_empty() {
        unused.retain(|used| {
            !used.local.starts_with('_') && !reaches(&used.module, &uses, &extending)
        });
        let warnings = (unused.into_iter())
            .map(|used| WarningKind::UnusedUse(used.local).at(used.local_pos))
            .collect();
        Ok((whole, warnings))
    } else {
        errors.sort_by_key(|e| e.pos);
        let located = errors.iter().map(|e| session.files.located(e.pos, e));
        Err(located.collect())
    }
}

// Whether the file gives methods to types of other files or to built-in ones.
// Whoever uses it may need only those, without a mention of its name.
fn extends_others(program: &Program) -> bool {
    let own: HashSet<&str> = (program.stmts.iter())
        .filter_map(|stmt| match stmt {
            Stmt::Struct(decl) => Some(decl.name.as_str()),
            Stmt::Enum(decl) => Some(decl.name.as_str()),
            _ => None,
        })
        .collect();
    (program.stmts.iter())
        .any(|stmt| matches!(stmt, Stmt::Impl(decl) if !own.contains(decl.name.as_str())))
}

// Whether `module` is one of `wanted` or uses one, directly or not.
fn reaches(module: &str, uses: &HashMap<String, Vec<String>>, wanted: &HashSet<String>) -> bool {
    let mut found = vec![module];
    let mut index = 0;
    while index < found.len() {
        if wanted.contains(found[index]) {
            return true;
        }
        for next in uses.get(found[index]).into_iter().flatten() {
            if !found.contains(&next.as_str()) {
                found.push(next);
            }
        }
        index += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::checker::{self, Env, Resolved};
    use crate::compiler::{compile, compile_tests};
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
        let (program, resolved, files) = checked(main, modules, &env)?;
        let bytecode = compile(&program, &resolved, &scope);
        vm.run(&bytecode)
            .map_err(|e| vec![files.located(e.pos, e)])?;
        Ok(String::from_utf8(out).unwrap())
    }

    // The names of the tests in `main.rk`, each with its error if it fails, and
    // what they print.
    fn test(main: &str, modules: &[(&str, &str)]) -> (Vec<(String, String)>, String) {
        let mut out = Vec::new();
        let mut vm = Vm::new(&mut out);
        let (env, scope) = prelude::load(&mut vm);
        let (program, resolved, files) = checked(main, modules, &env).unwrap();
        let (setup, tests) = compile_tests(program, &resolved, &scope);
        vm.run(&setup).unwrap();
        let results = tests.into_iter().map(|(name, test)| {
            let error = vm.run(&test).err();
            let error = error.map(|e| files.located(e.pos, e));
            (name, error.unwrap_or_default())
        });
        let results = results.collect();
        (results, String::from_utf8(out).unwrap())
    }

    fn checked(
        main: &str,
        modules: &[(&str, &str)],
        env: &Env,
    ) -> Result<(Program, Resolved, Files), Vec<String>> {
        let read = |_: &Path, path: &Path| {
            let mut files = [&[("main.rk", main)], modules].concat().into_iter();
            let found = files.find(|(file, _)| Path::new(file) == path);
            (found.map(|(_, s)| s.to_string())).ok_or(ErrorKind::NotFound.into())
        };
        let source = main.to_string();
        let earlier = Session::default();
        let (program, Session { files, .. }, mut warnings) =
            load("dir/main.rk", source, env.next_id(), &earlier, read)?;
        let checked = checker::check(&program, env);
        warnings.extend(checked.warnings);
        warnings.sort_by_key(|w| w.pos);
        let mut messages: Vec<String> =
            (warnings.iter()).map(|w| files.located(w.pos, w)).collect();
        messages.extend(checked.errors.iter().map(|e| files.located(e.pos, e)));
        if !messages.is_empty() {
            return Err(messages);
        }
        Ok((program, checked.resolved, files))
    }

    type Line<'a> = (&'a str, &'a [(&'a str, &'a str)], Result<&'a str, &'a str>);

    // Runs each line in one REPL and compares what it prints, or its errors.
    // Each has its own files, as they can change between lines.
    fn repl(lines: &[Line]) {
        let mut vm = Vm::new(Vec::new());
        let (mut env, mut scope) = prelude::load(&mut vm);
        let mut session = Session::default();
        for (line, modules, expected) in lines {
            let read = |_: &Path, path: &Path| {
                let found = modules.iter().find(|(file, _)| Path::new(file) == path);
                (found.map(|(_, s)| s.to_string())).ok_or(ErrorKind::NotFound.into())
            };
            let result = load("", line.to_string(), env.next_id(), &session, read)
                .map_err(|errors| errors.join("\n"))
                .and_then(|(program, next, _)| {
                    let checked = checker::check(&program, &env);
                    if let Some(e) = checked.errors.first() {
                        return Err(next.files.located(e.pos, e));
                    }
                    let bytecode = compile(&program, &checked.resolved, &scope);
                    let value = (vm.run(&bytecode)).map_err(|e| next.files.located(e.pos, e))?;
                    (env, scope, session) = (checked.env, bytecode.scope, next);
                    Ok(value.to_string())
                });
            let expected = expected.map(str::to_string).map_err(str::to_string);
            assert_eq!(result, expected, "{line}");
        }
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
                "1:10: unused 'use': Point",
                "2:7: undefined function: half",
                "3:7: unknown type or module: geo"
            ]
        );
        assert_eq!(
            errors("use geo;\nprint(half(1, 1));"),
            ["1:5: unused 'use': geo", "2:7: undefined function: half"]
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
            ["1:5: unused 'use': a", "2:7: unknown type or module: b"]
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
print((count(), shapes::count(), c::E::X == E::X));
let _f = fail;";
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

    // Whether each expression, which starts with a module of the library, is true.
    fn holds(all: &[&str]) {
        for code in all {
            let (module, _) = code.trim_start_matches('!').split_once("::").unwrap();
            let main = format!("use std::{module};\nprint({code});");
            assert_eq!(run(&main, &[]), Ok("true\n".to_string()), "{code}");
        }
    }

    #[test]
    fn library_has_no_warnings() {
        for (module, source) in MODULES {
            assert_eq!(run(&format!("use {module} as _m;"), &[]), Ok(String::new()));
            // As a file of its own, where unused names would be seen too.
            assert_eq!(run(source, &[]), Ok(String::new()), "{module}");
        }
    }

    #[test]
    fn math() {
        holds(&[
            "math::min(2, 1) == 1 && math::min(1, 2) == 1",
            "math::max(1.5, 2.5) == 2.5 && math::max(\"b\", \"a\") == \"b\"",
            "math::clamp(-5, 0, 10) == 0",
            "math::clamp(5, 0, 10) == 5 && math::clamp(15, 0, 10) == 10",
            "math::pow(2, 10) == 1024 && math::pow(5, 0) == 1 && math::pow(0, 0) == 1",
            "math::pow(2, 62) == 4611686018427387904",
            "math::pow(-2, 63) == -9223372036854775808",
            "math::pow(3, 39) == 4052555153018976267",
            "math::pow(2, -1) == 0 && math::pow(-7, -9223372036854775808) == 0",
            "math::pow(1, -5) == 1 && math::pow(-1, -5) == -1 && math::pow(-1, -4) == 1",
            "math::gcd(12, 18) == 6 && math::gcd(-12, 18) == 6 && math::gcd(12, -18) == 6",
            "math::gcd(0, 0) == 0 && math::gcd(0, -4) == 4 && math::gcd(7, 0) == 7",
            "math::gcd(-9223372036854775808, -1) == 1",
            "math::PI > 3.14159 && math::PI < 3.1416",
            "math::E > 2.71828 && math::E < 2.71829",
        ]);
    }

    #[test]
    fn list() {
        holds(&[
            "list::sum([1, 2, 3]) == 6 && list::sum([]) == 0",
            "list::min([2, 1, 3]) == Option::Some(1)",
            "list::max([2.0, 3.5, 1.0]) == Option::Some(3.5)",
            "list::find([1, 5, 8], |x| x > 3) == Option::Some(5)",
            "list::find([1], |x| x > 3) == Option::None",
            "list::any([1, 2], |x| x == 2) && !list::any([1], |x| x == 2)",
            "!list::any([], |x: int| x == 2) && list::all([], |x: int| x == 2)",
            "list::all([2, 2], |x| x == 2) && !list::all([1, 2], |x| x == 2)",
            "list::fold([1, 2, 3], \"\", |s, x| s + x.to_str()) == \"123\"",
            "list::zip([1, 2], [\"a\", \"b\", \"c\"]) == [(1, \"a\"), (2, \"b\")]",
            "list::zip([1, 2], [true]) == [(1, true)]",
            "list::position([1, 5, 8], |x| x > 3) == Option::Some(1)",
            "list::position([1], |x| x > 3) == Option::None",
            "list::count([1, 5, 8], |x| x > 3) == 2 && list::count([], |x: int| x > 3) == 0",
            "list::sort_by([\"cc\", \"b\", \"aa\", \"a\"], |s| s.len()) == [\"b\", \"a\", \"cc\", \"aa\"]",
            "list::sort_by([1, 3, 2], |x| -x) == [3, 2, 1]",
            "list::sort_by([], |x: int| x).len() == 0",
            "list::group_by([3, 1, 2, 5], |x| x % 2) == [0: [2], 1: [3, 1, 5]]",
            "list::group_by([], |x: int| x).len() == 0",
            "list::unique([3, 1, 3, 2, 1]) == [3, 1, 2] && list::unique([1.5, 1.5]) == [1.5]",
            "list::flatten([[1], [], [2, 3]]) == [1, 2, 3]",
            "list::chunks([1, 2, 3, 4, 5], 2) == [[1, 2], [3, 4], [5]]",
            "list::chunks([1, 2], 2) == [[1, 2]] && list::chunks([\"a\"], 9) == [[\"a\"]]",
            "list::chunks([1, 2], 9223372036854775807) == [[1, 2]]",
        ]);
        let main = "use std::list::{min, max};
let none: [int] = [];\nprint((min(none), max(none)));";
        assert_eq!(run(main, &[]).unwrap(), "(None, None)\n");
        let main = "use std::list;
let none: [int] = [];\nprint(list::chunks(none, 1));";
        assert_eq!(run(main, &[]).unwrap(), "[]\n");
    }

    #[test]
    fn text() {
        holds(&[
            "text::starts_with(\"abc\", \"ab\") && text::starts_with(\"a\", \"\")",
            "!text::starts_with(\"abc\", \"b\") && !text::starts_with(\"a\", \"ab\")",
            "text::ends_with(\"abc\", \"bc\") && text::ends_with(\"a\", \"\")",
            "!text::ends_with(\"abc\", \"b\") && !text::ends_with(\"a\", \"ba\")",
            "!text::starts_with(\"\u{e9}\", \"a\") && !text::ends_with(\"\u{e9}\", \"a\")",
            "text::find(\"abcb\", \"b\") == Option::Some(1)",
            "text::find(\"\u{e9}b\", \"b\") == Option::Some(2)",
            "text::find(\"abc\", \"\") == Option::Some(0)",
            "text::find(\"abc\", \"d\") == Option::None",
            "text::replace(\"a-b-c\", \"-\", \"+-\") == \"a+-b+-c\"",
            "text::replace(\"aaa\", \"aa\", \"b\") == \"ba\"",
            "text::replace(\"ab\", \"\", \"-\") == \"ab\"",
            "text::words(\"  one\\t two\\n\") == [\"one\", \"two\"]",
            "text::words(\"\").len() == 0 && text::words(\" \\n\").len() == 0",
            "text::lines(\"a\\n\\nb\\n\") == [\"a\", \"\", \"b\"] && text::lines(\"a\") == [\"a\"]",
            "text::lines(\"\").len() == 0 && text::lines(\"\\n\") == [\"\"]",
            "text::split_once(\"k==v=w\", \"==\") == Option::Some((\"k\", \"v=w\"))",
            "text::split_once(\"\u{e9}=\", \"=\") == Option::Some((\"\u{e9}\", \"\"))",
            "text::split_once(\"k\", \"=\") == Option::None",
            "text::split_once(\"k\", \"\") == Option::Some((\"\", \"k\"))",
            "text::trim_start(\" \\ta b \") == \"a b \" && text::trim_end(\" a b\\n \") == \" a b\"",
            "text::trim_start(\"\u{a0}a\") == \"a\" && text::trim_end(\"a\u{a0}\") == \"a\"",
            "text::trim_start(\"  \") == \"\" && text::trim_end(\"  \") == \"\"",
            "text::trim_start(\"\") == \"\" && text::trim_end(\"\") == \"\"",
            "text::pad_start(\"7\", 3, '0') == \"007\" && text::pad_end(\"7\", 3, '.') == \"7..\"",
            "text::pad_start(\"\u{e9}\", 2, '\u{e9}') == \"\u{e9}\u{e9}\"",
            "text::pad_start(\"abc\", 2, ' ') == \"abc\" && text::pad_end(\"abc\", -1, ' ') == \"abc\"",
            "text::repeat(\"ab\", 3) == \"ababab\" && text::repeat(\"a\", -1) == \"\"",
        ]);
    }

    #[test]
    fn random() {
        let main = r#"use std::random;
            use std::list::{all, sum};
            fn ints(seed: int) -> [int] {
                let mut rng = random::seeded(seed);
                let mut a = [];
                for _ in 0..6000 { a.push(rng.int(-2..=3)); }
                a
            }
            for seed in [0, 1, 2, -1, 42, -9223372036854775808] {
                let a = ints(seed);
                let mut counts = [0, 0, 0, 0, 0, 0];
                for n in a { counts[n + 2] += 1; }
                if a != ints(seed) || !all(counts, |n| n > 850 && n < 1150) {
                    print((seed, counts));
                }
            }
            print(ints(1) == ints(2));
            // Whether the last bits for seed 3 are those for 1 and 2 combined.
            let mut combined = true;
            let (mut a, mut b) = (random::seeded(1), random::seeded(2));
            let mut c = random::seeded(3);
            for _ in 0..64 {
                if a.int(0..2) ^ b.int(0..2) != c.int(0..2) { combined = false; }
            }
            print(combined);

            let mut rng = random::seeded(1);
            let mut total = 0.0;
            for _ in 0..10000 {
                let x = rng.float();
                if x < 0.0 || x >= 1.0 { print(x); }
                total += x;
            }
            print(total > 4800.0 && total < 5200.0);

            let mut orders: Map<str, int> = [:];
            for _ in 0..6000 {
                let mut a = ["a", "b", "c"];
                rng.shuffle(&mut a);
                let order = a.join("");
                orders[order] = orders.get(order).unwrap_or(0) + 1;
            }
            print((orders.len(), all(orders.values(), |n| n > 850 && n < 1150)));

            let mut picked = [0, 0, 0];
            for _ in 0..3000 { picked[rng.pick([0, 1, 2]).unwrap()] += 1; }
            print((sum(picked), all(picked, |n| n > 850 && n < 1150)));
            let none: [int] = [];
            let mut empty = none;
            rng.shuffle(&mut empty);
            print((rng.pick(none), empty, rng.int(7..8)));
            print(rng.int(0..9223372036854775807) >= 0);
            print(random_seed() == random_seed());
            print(random::new() == random::new());"#;
        let expected =
            "false\nfalse\ntrue\n(6, true)\n(3000, true)\n(None, [], 7)\ntrue\nfalse\nfalse\n";
        assert_eq!(run(main, &[]), Ok(expected.to_string()));
    }

    #[test]
    fn time() {
        for (seconds, date) in [
            ("0", "1970-01-01 00:00:00"),
            ("-1", "1969-12-31 23:59:59"),
            ("-86400", "1969-12-31 00:00:00"),
            ("1798639509", "2026-12-30 14:05:09"),
            ("951782399", "2000-02-28 23:59:59"),
            ("951782400", "2000-02-29 00:00:00"),
            ("951868800", "2000-03-01 00:00:00"),
            ("1709164800", "2024-02-29 00:00:00"),
            ("1735603200", "2024-12-31 00:00:00"),
            ("4107456000", "2100-02-28 00:00:00"),
            ("4107542400", "2100-03-01 00:00:00"),
            ("-2203891200", "1900-03-01 00:00:00"),
            ("-62135596800", "0001-01-01 00:00:00"),
            ("-62167219201", "-001-12-31 23:59:59"),
            ("9223372036854775807", "292277026596-12-04 15:30:07"),
            ("-9223372036854775808", "-292277022657-01-27 08:29:52"),
        ] {
            let code = format!("use std::time;\nprint(time::date({seconds}).to_str());");
            assert_eq!(run(&code, &[]), Ok(format!("{date}\n")), "{seconds}");
        }
        holds(&[
            "time::date(5) == time::date(5) && time::date(5) != time::date(6)",
            "time::date(3661).hour == 1 && time::date(3661).minute == 1",
            "time::date(now()).year >= 2026",
        ]);
        let main = "let a = clock(); let b = clock(); print(a >= 0.0 && b >= a && b < 60.0);
            fn now() -> str { \"mine\" } print(now());";
        assert_eq!(run(main, &[]), Ok("true\nmine\n".to_string()));
    }

    #[test]
    fn library_errors() {
        for (main, error) in [
            ("use std;", "1:5: std is not a module, but std::math is"),
            ("use std::mth;", "1:5: no module std::mth"),
            ("use std::mth::max;", "1:5: no module std::mth"),
            ("use std::math::max::x;", "1:5: no module std::math::max"),
            ("use std::math::foo;", "1:16: no foo in module std::math"),
            (
                "use std::random;\nlet mut r = random::new();\nr.int(5..5);",
                "3:3: int needs a range that is not empty, got 5..5",
            ),
            (
                "use std::random;\nrandom::new().state;",
                "2:15: field state of Random is private",
            ),
            (
                "use std::math;\nmath::pow(10, 100);",
                "2:1: integer overflow",
            ),
            (
                "use std::math::pow;\nfn f() -> int {\n  pow(0, -1) }\nf();",
                "3:3: division by zero",
            ),
            (
                "use std::list::any;\nany([0], |x| 1 / x > 0);",
                "2:16: division by zero",
            ),
            (
                "use std::list;\nlist::chunks([1], 0);",
                "2:1: chunks needs a size of at least 1, got 0",
            ),
            (
                "use std::list;\nfn f(x: int) -> bool { list::any([x], f) }\nf(1);",
                "2:24: stack overflow: more than 1000 nested calls",
            ),
            (
                "fn f(x: int) -> bool { filter([x], f).len() == 0 }\nf(1);",
                "1:24: stack overflow: more than 1000 nested calls",
            ),
        ] {
            assert_eq!(run(main, &[]).unwrap_err(), [error], "{main}");
        }
        let a = ("a.rk", "pub fn f() {\n  panic(\"no\") }");
        assert_eq!(run("use a;\na::f();", &[a]).unwrap_err(), ["a.rk:2:3: no"]);
        let modules = [
            (
                "a.rk",
                "use std::math;\npub fn f() -> int { math::pow(9, 99) }",
            ),
            ("math.rk", "pub fn pow() -> int { 1 }"),
            ("std.rk", "pub fn f() {}"),
        ];
        assert_eq!(
            run("use a;\na::f();", &modules).unwrap_err(),
            ["a.rk:2:21: integer overflow"]
        );
        let main = "use math;\nuse std::math::pow;\nprint(math::pow() + pow(2, 1));";
        assert_eq!(run(main, &modules).unwrap(), "3\n");
        assert!(run("use std::f;", &modules).is_err());
    }

    #[test]
    fn new_names() {
        let math = ("math.rk", "pub fn pow() -> int { 7 }");
        let main = "use math;
use std::math as m;
use geo::Point;
use geo::Point as P;
use geo::{Color as C, Shape as S, total as sum,};
use std::list::{max as largest, sum as add};
impl S for P { fn area(&self) -> int { self.x * self.y } }
let as = m::max(3, 7);
print(as + math::pow());
let p: P = Point::new(2, 3);
let q: Point = P { x: 1, ..p };
print(q);
print(match C::Mix(1) { C::Red => 0, C::Mix(n) => n });
print(\"{sum([p, q])} {largest([1, 5])} {add([1, 2])}\");";
        assert_eq!(
            run(main, &[GEO, math]).unwrap(),
            "14\nPoint { x: 1, y: 3 }\n1\n9 Some(5) 3\n"
        );
        let modules = [
            ("a.rk", "use geo as g; pub fn f() -> int { g::half(4, 2) }"),
            ("as.rk", "pub fn as() -> int { 5 }"),
            GEO,
        ];
        let main = "use a as g; use as as as; use as::as as five;
print(g::f() + as::as() + five());";
        assert_eq!(run(main, &modules).unwrap(), "12\n");
    }

    #[test]
    fn new_name_errors() {
        let a = ("a.rk", "use geo as g; pub fn f() { g::half(2, 1); }");
        for (main, error) in [
            (
                "use geo as;",
                "1:11: expected new name after 'as', found ';'",
            ),
            ("use geo as g::h;", "1:13: expected ';', found '::'"),
            (
                "use geo::{Point, half} as g;",
                "1:24: expected ';', found 'as'",
            ),
            ("use geo as int;", "1:12: int is already declared"),
            (
                "use geo::Point as Option;",
                "1:19: Option is already declared",
            ),
            ("use geo::Shape as Ord;", "1:19: Ord is already declared"),
            ("use geo as g; use a as g;", "1:24: g is already declared"),
            (
                "use geo::{Point as P, Color as P};",
                "1:32: P is already declared",
            ),
            (
                "use geo::half as f;\nfn f() {}",
                "1:18: f is already declared",
            ),
            ("use geo::nope as n;", "1:10: no nope in module geo"),
            ("use nope as n;", "1:5: cannot find 'dir/nope.rk'"),
            ("use geo as g;\ng::nope();", "2:4: no nope in module g"),
            (
                "use std::math as m;\nmath::max(1, 2);\nm::max(1, 2);",
                "2:1: unknown type or module: math",
            ),
            (
                "use geo::half as f;\nhalf(1, 2);\nf(1, 2);",
                "2:1: undefined function: half",
            ),
            (
                "use geo::half as Some;\nSome(1);",
                "1:18: Some is already declared",
            ),
            (
                "use geo::Point as P;\nlet p: P = 1;",
                "2:12: expected Point, found int",
            ),
            (
                "use a as _a;\ng::half(1, 2);",
                "2:1: unknown type or module: g",
            ),
        ] {
            assert_eq!(run(main, &[GEO, a]).unwrap_err(), [error], "{main}");
        }
        repl(&[
            ("use std::math as m; m::max(1, 2)", &[], Ok("2")),
            ("use std::math as m; use std::math;", &[], Ok("()")),
            ("m::min(1, 2) + math::min(1, 2)", &[], Ok("2")),
            ("use geo as m;", &[GEO], Err("1:12: m is already declared")),
            ("use geo::Point as P; use geo::Point;", &[GEO], Ok("()")),
            ("use geo::Point as P;", &[], Ok("()")),
            ("struct P {}", &[], Err("1:8: duplicate type: Point")),
        ]);
    }

    #[test]
    fn repl_keeps_modules() {
        let circle = (
            "shapes/circle.rk",
            "use geo; use a; pub fn half(p: geo::Point) -> int { p.x / a::two() }",
        );
        let a = (
            "a.rk",
            "use shapes::circle; pub fn two() -> int { 2 } pub fn f() { circle::half; }",
        );
        repl(&[
            ("use geo;", &[GEO], Ok("()")),
            // The files are not read again.
            ("let p = geo::Point::new(4, 2);", &[], Ok("()")),
            ("use geo::Point; p.x", &[], Ok("4")),
            ("let q: Point = p; \"{geo::half(q.x, 2)}\"", &[], Ok("2")),
            ("use shapes::circle; circle::half(p)", &[circle, a], Ok("2")),
            ("use a::two; two()", &[], Ok("2")),
            ("use geo; use geo::Point;", &[("geo.rk", "")], Ok("()")),
            (
                "geo::half(1, 0)",
                &[],
                Err("geo.rk:10:40: division by zero"),
            ),
            ("use std::math; math::max(3, 7)", &[], Ok("7")),
            ("math::pow(10, 100)", &[], Err("1:1: integer overflow")),
        ]);
    }

    #[test]
    fn last_function_or_variable_wins_in_repl() {
        repl(&[
            ("fn max(a: int, b: int) -> int { 0 }", &[], Ok("()")),
            ("fn old() -> int { max(1, 2) }", &[], Ok("()")),
            ("use std::math::max; max(1, 2)", &[], Ok("2")),
            ("fn new() -> int { max(1, 2) }", &[], Ok("()")),
            ("let max = 5; max", &[], Ok("5")),
            ("max", &[], Ok("5")),
            ("fn max() -> int { 6 }", &[], Ok("()")),
            ("(max(), old(), new())", &[], Ok("(6, 0, 2)")),
        ]);
    }

    #[test]
    fn repl_errors() {
        let odd = ("odd.rk", "pub struct geo {} pub struct Point {}");
        let math = ("math.rk", "pub fn pow() -> int { 7 }");
        let bad = ("bad.rk", "pub fn f() -> int { helper() }");
        let private = (
            "s.rk",
            "pub struct S { a: int }
impl S { pub fn new() -> S { S { a: 1 } } fn b(&self) {} }
fn c() {}",
        );
        repl(&[
            ("use nope;", &[], Err("1:5: cannot find 'nope.rk'")),
            (
                "let a = 1; use geo;",
                &[GEO],
                Err("1:12: 'use' must come before other code"),
            ),
            ("use geo; 1 / 0", &[GEO], Err("1:12: division by zero")),
            (
                "geo::half(4, 2)",
                &[],
                Err("1:1: unknown type or module: geo"),
            ),
            ("struct Color { a: int }", &[], Ok("()")),
            (
                "use geo::Color;",
                &[GEO],
                Err("1:10: Color is already declared"),
            ),
            ("struct Color {}", &[], Err("1:8: duplicate type: Color")),
            ("use geo::Point; use geo;", &[GEO], Ok("()")),
            ("struct Point {}", &[], Err("1:8: duplicate type: Point")),
            ("struct geo {}", &[], Err("1:8: geo is already declared")),
            (
                "use odd::{geo, Point};",
                &[odd],
                Err("1:11: geo is already declared\n1:16: Point is already declared"),
            ),
            ("use std::math;", &[], Ok("()")),
            ("use math;", &[math], Err("1:5: math is already declared")),
            ("use math::pow; pow()", &[math], Ok("7")),
            // A module does not see what the lines declare.
            ("fn helper() -> int { 1 }", &[], Ok("()")),
            (
                "use bad;",
                &[bad],
                Err("bad.rk:1:21: undefined function: helper"),
            ),
            ("use s; let v = s::S::new();", &[private], Ok("()")),
            ("v.a", &[], Err("1:3: field a of S is private")),
            ("v.b()", &[], Err("1:3: method b of S is private")),
            ("s::c()", &[], Err("1:4: c is private in module s")),
        ]);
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
        let error = "'pub' must come before 'const', 'fn', 'struct', 'enum' or 'trait'";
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
        let main = "use a as _a;\nuse geo::{P, p};\nimpl P { fn sum(&self) -> int { 5 } }\nprint(p().sum());";
        assert_eq!(run(main, &[geo]).unwrap_err().len(), 1);
        assert_eq!(
            run(&main.replace("use a as _a;", ""), &[geo]).unwrap(),
            "5\n"
        );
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
            errors("use geo as _g;\nstruct Option {}"),
            ["2:8: duplicate type: Option"]
        );
        assert_eq!(
            errors("use geo;\nimpl geo::Point { fn new() -> int { 1 } }"),
            ["2:22: duplicate function: Point::new"]
        );
    }

    #[test]
    fn constants() {
        let geo = [(
            "geo.rk",
            "pub const WIDTH: int = HALF * 2;
const HALF: int = 40;
pub fn half() -> int { HALF }",
        )];
        let code = "use geo; use geo::{WIDTH, WIDTH as W}; const HALF: int = 1;
            print([geo::WIDTH, WIDTH, W, geo::half(), HALF]);
            print(match 79 { geo::WIDTH => 1, W.. => 2, 0..geo::WIDTH => 3, _ => 4 });";
        assert_eq!(run(code, &geo).unwrap(), "[80, 80, 80, 40, 1]\n3\n");
        // A name used only in a pattern is used.
        let code = "use geo::WIDTH; if let WIDTH = 80 { print(1); }";
        assert_eq!(run(code, &geo).unwrap(), "1\n");
        for (code, error) in [
            ("use geo; geo::HALF;", "1:15: HALF is private in module geo"),
            (
                "use geo; geo::WIDTH = 1;",
                "1:10: cannot change constant WIDTH",
            ),
            (
                "use geo; match 5 { geo::HALF => 1, _ => 2 };",
                "1:25: HALF is private in module geo",
            ),
            (
                "use geo; match 5 { 0..geo::HALF => 1, _ => 2 };",
                "1:28: HALF is private in module geo",
            ),
            (
                "use geo::WIDTH; let WIDTH = 1;",
                "1:21: WIDTH is a constant",
            ),
            (
                "use geo::WIDTH; const WIDTH: int = 1;",
                "1:10: WIDTH is already declared",
            ),
        ] {
            assert_eq!(run(code, &geo).unwrap_err(), [error], "{code}");
        }
        assert_eq!(
            run("use a; a::X;", &[("a.rk", "pub const X: int = 1 / 0;")]).unwrap_err(),
            ["a.rk:1:22: division by zero"]
        );
    }

    #[test]
    fn variables_cannot_have_names_of_constants() {
        for code in [
            "let A = 1;",
            "let mut A = 1;",
            "fn f(A: int) {}",
            "|A: int| 1;",
            "for A in 0..3 {}",
            "match 1 { A @ 1 => 1, _ => 2 };",
            "if let Some(mut A) = Some(1) {}",
            "struct P { A: int } let P { A } = P { A: 1 };",
        ] {
            let found = errors(&format!("{code} const A: int = 5;"));
            assert!(found.len() == 1 && found[0].ends_with(": A is a constant"));
        }
        let own = "const A: int = 1; { fn A() -> int { 7 } print(A()); }";
        assert_eq!(output(own), "7\n");
    }

    #[test]
    fn constants_in_repl() {
        repl(&[
            ("const A: int = 2;", &[], Ok("()")),
            ("fn f() -> int { A }", &[], Ok("()")),
            ("const B: int = 1 / 0;", &[], Err("1:18: division by zero")),
            ("B", &[], Err("1:1: undefined variable: B")),
            (
                "fn g() -> bool { match 2 { A => true, _ => false } }",
                &[],
                Ok("()"),
            ),
            ("const A: int = 3;", &[], Ok("()")),
            ("g()", &[], Ok("true")),
            ("match 2 { A => true, _ => false }", &[], Ok("false")),
            ("const B: int = A + 1;", &[], Ok("()")),
            ("[f(), A, B]", &[], Ok("[2, 3, 4]")),
            ("let A = 1;", &[], Err("1:5: A is a constant")),
            ("let v = 1;", &[], Ok("()")),
            ("const v: int = 9;", &[], Ok("()")),
            ("v", &[], Ok("9")),
            ("fn A() -> int { 6 }", &[], Ok("()")),
            ("A()", &[], Ok("6")),
        ]);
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
    fn unused_uses() {
        // Each gives a method to a type that is not its own.
        let show = (
            "show.rk",
            "pub trait Show { fn show(&self) -> int; }
impl Show for int { fn show(&self) -> int { *self } }",
        );
        let more = (
            "more.rk",
            "use geo::Point;\nimpl Point { pub fn sum(&self) -> int { self.x } }",
        );
        let through = ("through.rk", "use show;\nuse through;\npub fn f() {}");
        let tr = ("tr.rk", "pub trait T {}\npub fn T() {}");
        let files = [GEO, show, more, through, tr];
        for (main, unused) in [
            ("use geo;", &["1:5: geo"] as &[_]),
            (
                "use geo::{half, Point as P,\nColor};\nhalf(1, 1);",
                &["1:26: P", "2:1: Color"],
            ),
            ("use geo as _geo;\nuse geo::half as _;", &[]),
            // Every way to mention a name.
            ("use geo;\nlet _s = \"{geo::half(1, 1)}\";", &[]),
            ("use geo::half;\nlet _f = [1].map(|x| half(x, 1));", &[]),
            (
                "use geo::half;\nstruct S { half: fn(int, int) -> int }\nlet _s = S { half };",
                &[],
            ),
            ("use geo::Point;\nfn _f(_p: [Point]) {}", &[]),
            ("use geo::Point;\nlet _p = Point { x: 1, y: 1 };", &[]),
            ("use geo::Point;\nlet _p = Point::new(1, 1);", &[]),
            ("use geo::Color;\nlet _c = Color::Red;", &[]),
            (
                "use geo::Shape;\nstruct S {}\nimpl Shape for S { fn area(&self) -> int { 1 } }",
                &[],
            ),
            ("use geo::Shape;\nfn _f<T: Shape>(_t: T) {}", &[]),
            ("use tr::T;\nT();", &[]),
            // Something else has the name.
            (
                "use geo::half;\nlet half = 2;\nprint(half);",
                &["1:10: half"],
            ),
            ("use geo;\nlet geo = 2;\nprint(geo);", &["1:5: geo"]),
            ("use geo::half;\n{ fn half() {} half(); }", &["1:10: half"]),
            (
                "use geo::Point;\nfn _f<Point>(_p: Point) {}",
                &["1:10: Point"],
            ),
            (
                "use geo::Point;\nlet _p = [1].len();\nprint(\"Point\");",
                &["1:10: Point"],
            ),
            // The same thing by two names.
            (
                "use geo;\nuse geo::half;\ngeo::half(1, 1);",
                &["2:10: half"],
            ),
            ("use geo;\nuse geo as g;\ng::half(1, 1);", &["1:5: geo"]),
            // The methods may be all that is needed.
            ("use show;\nprint(5.show());", &[]),
            ("use show::Show;\nprint(5.show());", &[]),
            ("use through;\nprint(5.show());", &[]),
            ("use more;\nuse std::text;", &["2:10: text"]),
        ] {
            let read = |_: &Path, path: &Path| {
                let found = files.iter().find(|(file, _)| Path::new(file) == path);
                (found.map(|(_, s)| s.to_string())).ok_or(ErrorKind::NotFound.into())
            };
            let (_, session, warnings) =
                load("main.rk", main.to_string(), 1, &Session::default(), read).unwrap();
            let found: Vec<_> = (warnings.iter())
                .map(|w| {
                    session
                        .files
                        .located(w.pos, w)
                        .replace("unused 'use': ", "")
                })
                .collect();
            assert_eq!(found, unused, "{main}");
        }
        assert_eq!(
            run(
                "use a;\na::f();",
                &[("a.rk", "use geo;\npub fn f() {}"), GEO]
            )
            .unwrap_err(),
            ["a.rk:1:5: unused 'use': geo"]
        );
    }

    #[test]
    fn errors_name_the_file() {
        let module = [("a.rk", "fn f() -> int { true }\nfn g(x: int) {}")];
        assert_eq!(
            run("use a as _a;\nlet _b: int = \"\";", &module).unwrap_err(),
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
        assert_eq!(errors("use geo as _g;\n1 / 0;"), ["2:3: division by zero"]);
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

    #[test]
    fn tests_of_the_main_file() {
        let geo = [(
            "geo.rk",
            "const N: int = 2;
fn twice(n: int) -> int { n * N }
pub fn area(n: int) -> int { if n < 0 { panic(\"negative\") } else { twice(n) } }
test \"area\" { assert(area(1) == 3); }",
        )];
        let main = "use geo;
const K: int = 4;
fn f(n: int) -> int { n + K }
print(\"main\");
let x = 1 / 0;
test \"first\" { print(\"in first\"); assert(f(1) == 6); }
test \"module\" { assert(geo::area(2) == K); geo::area(-1); }
test \"index\" { let a = [1]; print(a[f(0)]); }
test \"area\" { fn g(n: int) -> int { f(n) } assert(g(1) == 5); }
f(x)";
        let (results, out) = test(main, &geo);
        let expected = [
            ("first", "6:35: assertion failed: 5 == 6"),
            ("module", "geo.rk:3:41: negative"),
            ("index", "8:36: index 4 out of bounds for length 1"),
            ("area", ""),
        ];
        assert_eq!(
            results,
            expected.map(|(name, error)| (name.to_string(), error.to_string()))
        );
        assert_eq!(out, "in first\n");
        assert_eq!(test("1", &geo), (vec![], String::new()));
    }

    #[test]
    fn tests_of_modules_are_checked() {
        let geo = [("geo.rk", "pub fn f() {} test \"a\" { g(); }")];
        assert_eq!(
            run("use geo; geo::f(); test \"a\" { 1 }", &geo).unwrap_err(),
            [
                "1:31: expected (), found int",
                "geo.rk:1:26: undefined function: g",
            ]
        );
    }
}
