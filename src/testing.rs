use crate::chunk::Bytecode;
use crate::lexer::{self, Pos};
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
}
