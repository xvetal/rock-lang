// What only the program as a whole shows: its exit codes, and what goes to the
// output and what to the error stream.

use std::io::Write;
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
    fn rock(&self, args: &[&str], input: &str) -> (i32, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rock"))
            .args(args)
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A program that ends before it reads its input closes it.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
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
    assert_eq!(folder.rock(&[], "1 + 2\n"), ends(0, "> 3\n> \n", ""));
    // An error does not close the REPL, and `exit` does.
    assert_eq!(
        folder.rock(&[], "let x = 4;\n1 / 0\nexit(x);\nprint(1);\n"),
        ends(4, "> > > ", "error: 1:3: division by zero\n")
    );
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
