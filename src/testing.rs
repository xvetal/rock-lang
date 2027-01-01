use std::fs;
use std::path::{Path, PathBuf};

use crate::chunk::Bytecode;
use crate::lexer::{self, Pos};
use crate::modules::{EXTENSION, cannot_read};
use crate::parser;
use crate::runtime::RuntimeError;

// A test ready to run, after the declarations of its program.
pub struct Test {
    pub name: String,
    pub pos: Pos,
    // The error that it has to stop with, if any.
    pub fails: Option<String>,
    pub bytecode: Bytecode,
}

impl Test {
    // What is wrong and where, or none if the test passes. `error` is what
    // it stopped with.
    pub fn problem(&self, error: Option<RuntimeError>) -> Option<(Pos, String)> {
        let found = error.map(|e| (e.pos, e.kind.to_string()));
        match (&self.fails, found) {
            (None, found) => found,
            (Some(expected), Some((_, message))) if message == *expected => None,
            (Some(expected), Some((pos, message))) => {
                Some((pos, format!("{message}\nexpected to fail with: {expected}")))
            }
            (Some(expected), None) => {
                Some((self.pos, format!("expected to fail with: {expected}")))
            }
        }
    }
}

// The programs in the folder `dir` and those inside it, by their paths from
// `dir`. It does not follow links to folders, which may lead back, and leaves
// out folders such as `.git`.
pub fn files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        let path = dir.join(&folder);
        let entries =
            fs::read_dir(&path).and_then(|entries| entries.collect::<Result<Vec<_>, _>>());
        for entry in entries.map_err(|e| cannot_read(&path, &e))? {
            let name = entry.file_name();
            let file = folder.join(&name);
            if entry.file_type().is_ok_and(|ty| ty.is_dir()) {
                if !name.to_string_lossy().starts_with('.') {
                    folders.push(file);
                }
            } else if file.extension().is_some_and(|e| e == EXTENSION) && entry.path().is_file() {
                found.push(file);
            }
        }
    }
    found.sort();
    Ok(found)
}

// Whether `source` may have a test with `part` in its name. One that cannot be
// split into tokens may, so that its error is seen.
pub fn has_test(source: &str, part: &str) -> bool {
    lexer::tokenize(source).map_or(true, |tokens| parser::has_test(&tokens, part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_a_test() {
        for (source, part, expected) in [
            ("test \"a b\" {}", "", true),
            ("let x = 1; test \"a b\" {", "a b", true),
            ("test \"a b\" {}", "c", false),
            ("let test = \"a\";", "", false),
            ("// test \"a\" {}", "", false),
            ("test \"{x}\" {}", "c", true),
            ("let s = \"", "c", true),
        ] {
            assert_eq!(has_test(source, part), expected, "{source}");
        }
    }

    #[test]
    fn files_in_folders() {
        let dir = std::env::temp_dir().join(format!("rock-tests-{}", std::process::id()));
        for folder in ["b/c", ".git", "a.rk"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for file in [
            "z.rk",
            "b.rk",
            "b/c/d.rk",
            "b/a.txt",
            ".git/x.rk",
            "a.rk/y.rk",
        ] {
            fs::write(dir.join(file), "").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, dir.join("b/back")).unwrap();
        let found = files(&dir);
        fs::remove_dir_all(&dir).unwrap();
        let expected = ["a.rk/y.rk", "b/c/d.rk", "b.rk", "z.rk"];
        assert_eq!(found, Ok(expected.map(PathBuf::from).to_vec()));
        let error = files(&dir).unwrap_err();
        assert!(error.starts_with("cannot read '"), "{error}");
    }
}
