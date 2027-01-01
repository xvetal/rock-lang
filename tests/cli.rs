// What only the program as a whole shows: its exit codes, and what goes to the
// output and what to the error stream.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::{env, fs, process};

// A folder of one test, removed at its end, also if it fails.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = env::temp_dir().join(format!("rock-cli-{name}-{}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            fs::write(dir.join(file), source).unwrap();
        }
        Folder(dir)
    }

    // Runs `rock` in the folder and gives its exit code, output and errors.
    fn rock<A: AsRef<OsStr>>(&self, args: &[A], input: impl AsRef<[u8]>) -> (i32, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rock"))
            .args(args)
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A program that ends before it reads its input closes it.
        let _ = child.stdin.take().unwrap().write_all(input.as_ref());
        let output = child.wait_with_output().unwrap();
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// The REPL starts without arguments.
const NONE: &[&str] = &[];

fn ends(code: i32, out: &str, errors: &str) -> (i32, String, String) {
    (code, out.to_string(), errors.to_string())
}

#[test]
fn run() {
    for (i, (source, expected)) in [
        ("print(1);", ends(0, "1\n", "")),
        ("1 + 2", ends(0, "3\n", "")),
        ("print(1); exit(0); print(2);", ends(0, "1\n", "")),
        (
            "print(1); eprint(\"bad\"); exit(3);",
            ends(3, "1\n", "bad\n"),
        ),
        ("fn f() -> int { exit(255) } f()", ends(255, "", "")),
        (
            "exit(256);",
            ends(
                1,
                "",
                "error: 1:1: exit needs a code from 0 to 255, got 256\n",
            ),
        ),
        (
            "print(1); panic(\"bad\");",
            ends(1, "1\n", "error: 1:11: bad\n"),
        ),
        (
            "print(1); print(x);",
            ends(1, "", "error: 1:17: undefined variable: x\n"),
        ),
        (
            "let x = 1;",
            ends(0, "", "warning: 1:5: unused variable: x\n"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let folder = Folder::new(&format!("run-{i}"), &[("a.rk", source)]);
        assert_eq!(folder.rock(&["run", "a.rk"], ""), expected, "{source}");
    }
}

#[test]
fn check() {
    let folder = Folder::new(
        "check",
        &[
            ("good.rk", "exit(3);"),
            ("warns.rk", "let x = 1;"),
            ("bad.rk", "1 + true"),
        ],
    );
    assert_eq!(folder.rock(&["check", "good.rk"], ""), ends(0, "", ""));
    let warning = "warning: 1:5: unused variable: x\n";
    assert_eq!(
        folder.rock(&["check", "warns.rk"], ""),
        ends(0, "", warning)
    );
    assert_eq!(folder.rock(&["check", "bad.rk"], "").0, 1);
    let (code, out, _) = folder.rock(&["check", "."], "");
    assert_eq!(
        (code, out.as_str()),
        (1, "3 files checked, 1 error, 1 warning\n")
    );
    fs::remove_file(folder.0.join("bad.rk")).unwrap();
    assert_eq!(folder.rock(&["check", "."], "").0, 0);
}

#[test]
fn test() {
    let folder = Folder::new(
        "test",
        &[
            (
                "good.rk",
                "test \"stops\" fails \"exit with code 3\" { exit(3); }",
            ),
            (
                "bad.rk",
                "test \"ends\" { exit(0); }\ntest \"next\" { assert(true); }",
            ),
        ],
    );
    assert_eq!(
        folder.rock(&["test", "good.rk"], ""),
        ends(0, "ok      stops\n1 passed, 0 failed\n", "")
    );
    // `exit(0)` neither hides the tests after it nor makes the run succeed.
    let out = "FAILED  ends\n        bad.rk:1:15: exit with code 0\n\
               ok      next\n1 passed, 1 failed\n";
    assert_eq!(folder.rock(&["test", "bad.rk"], ""), ends(1, out, ""));
    assert_eq!(folder.rock(&["test", "."], "").0, 1);
    assert_eq!(folder.rock(&["test", "bad.rk", "next"], "").0, 0);
    assert_eq!(folder.rock(&["test", "bad.rk", "nope"], "").0, 1);
}

#[test]
fn repl() {
    let folder = Folder::new("repl", &[]);
    assert_eq!(folder.rock(NONE, "1 + 2\n"), ends(0, "> 3\n> \n", ""));
    // An error does not close the REPL, and `exit` does.
    assert_eq!(
        folder.rock(NONE, "let x = 4;\n1 / 0\nexit(x);\nprint(1);\n"),
        ends(4, "> > > ", "error: 1:3: division by zero\n")
    );
}

#[test]
fn input_that_is_not_text() {
    let folder = Folder::new("bytes", &[("a.rk", "read_line();")]);
    let error = "cannot read input: invalid data\n";
    assert_eq!(
        folder.rock(&["run", "a.rk"], b"\xff\n"),
        ends(1, "", &format!("error: 1:1: {error}"))
    );
    // The REPL goes on with the next line.
    assert_eq!(
        folder.rock(NONE, b"\xff\n1 + 2\n"),
        ends(0, "> > 3\n> \n", &format!("error: {error}"))
    );
}

#[cfg(unix)]
#[test]
fn argument_that_is_not_text() {
    use std::os::unix::ffi::OsStrExt;

    let folder = Folder::new("argument", &[("a.rk", "print(args());")]);
    let args = ["run", "a.rk"].map(OsStr::new);
    let args = [args[0], args[1], OsStr::from_bytes(b"b\xff")];
    assert_eq!(
        folder.rock(&args, ""),
        ends(2, "", "error: the argument 'b\u{fffd}' is not text\n")
    );
}

#[test]
fn long_list() {
    let source = "enum List { End, Node(int, [List]) }
        fn list(n: int) -> List {
            let mut l = List::End;
            for i in 0..n { l = List::Node(i, [l]); }
            l
        }
        print(list(300000) == list(300000));";
    let folder = Folder::new("list", &[("a.rk", source)]);
    assert_eq!(folder.rock(&["run", "a.rk"], ""), ends(0, "true\n", ""));
}

// As after `rock test . | head -1`, when `head` has ended.
#[test]
fn streams_that_nothing_reads() {
    let folder = Folder::new(
        "closed",
        &[("a.rk", "1 + 2"), ("b.rk", "test \"a\" { let x = 1; }")],
    );
    let closed = || {
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        writer
    };
    let rock = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rock"));
        command
            .args(args)
            .current_dir(&folder.0)
            .stdin(Stdio::null());
        command
    };
    for args in [&["run", "a.rk"][..], &["check", "."], &["test", "."], &[]] {
        let output = rock(args).stdout(closed()).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let errors = String::from_utf8(output.stderr).unwrap();
        let error = "error: cannot write output: broken pipe\n";
        assert!(errors.ends_with(error), "{args:?}: {errors}");
    }
    // A warning that nothing reads stops nothing.
    let output = rock(&["test", "b.rk"]).stderr(closed()).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"ok      a\n1 passed, 0 failed\n");
}

#[test]
fn usage() {
    let folder = Folder::new("usage", &[]);
    let (code, out, errors) = folder.rock(&["build"], "");
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(errors.starts_with("usage: rock "), "{errors}");
    let (code, out, errors) = folder.rock(&["run", "nope.rk"], "");
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(
        errors.starts_with("error: cannot read 'nope.rk': "),
        "{errors}"
    );
}
