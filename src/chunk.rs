use std::rc::Rc;

use crate::ast::{BinaryOp, MathFn, UnaryOp};
use crate::compiler::Scope;
use crate::lexer::{Format, Pos};
use crate::value::{EnumDef, StructDef};

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(Rc<String>),
    Char(char),
    Unit,
    Pop,
    DefineLocal,
    GetLocal(usize),
    // Gives a field of the value in a local or behind the reference there,
    // without the rest of the value on the stack.
    GetField {
        slot: usize,
        field: usize,
    },
    // Replaces an index or a key with what is in the local after this many
    // `fields`, then the item at that index, and then the other `fields`.
    // Takes the values on the way as `GetField` does.
    GetItem {
        slot: usize,
        before: usize,
        fields: Vec<usize>,
    },
    SetLocal(usize),
    DropLocals(usize),
    // Makes the value on the stack the next constant.
    DefineConstant,
    GetConstant(usize),
    Unary(UnaryOp),
    Binary(BinaryOp),
    Jump(usize),
    // Replaces an enum of the variant `ok`, as `Some(v)` or `Ok(v)`, with
    // `v` and jumps to `target`, or leaves any other variant for the
    // `Return` that follows.
    Try {
        ok: usize,
        target: usize,
    },
    JumpIfFalse(usize),
    // Puts the int in `counter` in a new local and moves on to the next one, or
    // jumps to `target` if it is past the last one, which the local after
    // `counter` holds.
    NextInt {
        counter: usize,
        target: usize,
    },
    // Puts the next item of the array in the local `items` in a new local, or
    // jumps to `target` if there is none. The local after `items` counts them.
    NextItem {
        items: usize,
        target: usize,
    },
    Function(usize),
    // Takes the values of the variables that the closure captures, which
    // become the first locals of each of its calls.
    Closure {
        function: Rc<Function>,
        captures: usize,
    },
    // Before a call with this many arguments, puts the method `name` of the
    // type of the first one, or that of the trait `of` if the type leaves it
    // out, in the place of the function below them.
    FindMethod {
        of: Rc<str>,
        name: Rc<str>,
        argc: usize,
    },
    Call(usize),
    Return,
    Print,
    // Like `Print`, but to the error stream.
    Eprint,
    // Gives `Some` of the next line of the input without its line break,
    // or `None` at the end of the input.
    ReadLine(Rc<EnumDef>),
    // Gives the arguments of the program as an array of strings.
    Args,
    // Gives any int, another one each time.
    RandomSeed,
    // Gives the seconds from the start of 1970 in UTC as an int.
    Now,
    // Gives the seconds from the start of the program as a float.
    Clock,
    // Replaces a float with `()` after that many seconds, or at once if it is
    // not above zero.
    Sleep,
    // Replaces a path with the `Result` of reading that file.
    ReadFile(Rc<EnumDef>),
    // Replaces a path and a string with the `Result` of writing the string
    // to that file.
    WriteFile(Rc<EnumDef>),
    // As `WriteFile`, but after what the file has.
    AppendFile(Rc<EnumDef>),
    // Replaces a path with the `Result` of the names in that folder.
    ListDir(Rc<EnumDef>),
    // Replaces a path with the `Result` of making that folder and those above
    // it that are missing.
    MakeDir(Rc<EnumDef>),
    // Replace a path with the `Result` of removing that file or empty folder.
    RemoveFile(Rc<EnumDef>),
    RemoveDir(Rc<EnumDef>),
    // Replaces two paths with the `Result` of moving what the first has to the
    // second.
    Rename(Rc<EnumDef>),
    // Replaces a path with whether it is of a folder.
    IsDir,
    // Replaces a path with whether it is of a file or a folder.
    Exists,
    // Stops the program with the string on the stack as the error.
    Panic,
    // Stops the program with the int on the stack as its exit code.
    Exit,
    // Replaces a bool, or the two sides of a comparison, with `()`, or stops
    // the program if it does not hold.
    Assert(Option<BinaryOp>),
    Len,
    Bytes,
    // Replaces a string with the array of its characters.
    Chars,
    // Replace a character with whether it is an ASCII digit, a letter or
    // white space.
    IsDigit,
    IsAlpha,
    IsSpace,
    // Replaces a character with its code.
    ToInt,
    // Replaces a code with `Some` of its character, or `None` if no
    // character has it, as `ArrayPop` does with `option`.
    ToChar(Rc<EnumDef>),
    // Replaces an int, a float, a char or a bool with the string that writes
    // it.
    ToStr,
    // Replaces a string with `Some` of the int it writes, or `None`, as
    // `ToChar` does.
    ParseInt(Rc<EnumDef>),
    // As `ParseInt`, for a string below the base of its digits.
    ParseIntIn(Rc<EnumDef>),
    // Replaces an int with the nearest float.
    ToFloat,
    // Replaces a float with the int left without its fraction.
    Truncate,
    // Replace a float with the nearest whole one that is not greater, not less,
    // or on either side, where a half goes away from zero.
    Floor,
    Ceil,
    Round,
    // Replaces a float with its square root.
    Sqrt,
    Math(MathFn),
    // Takes the y and the x of a point and gives the angle to it.
    Atan2,
    // Takes a float and the power to raise it to.
    Pow,
    // Replaces an int or a float with it without its sign.
    Abs,
    // Replaces a string with `Some` of the float it writes, or `None`, as
    // `ToChar` does.
    ParseFloat(Rc<EnumDef>),
    // Replaces a string with it without white space at the start and the end.
    Trim,
    // Replace a string or a character with it in upper or lower case. A
    // character stays the same if that would take more than one.
    ToUpper,
    ToLower,
    // Takes a string and a separator and gives the array of the parts
    // between separators.
    Split,
    // Takes this many values and gives the string of them written one after
    // another as `print` writes each.
    Format(usize),
    // Replaces a value with the string of it that `{x:8.2}` gives.
    Write(Format),
    Array(usize),
    // Takes this many keys, each followed by its value.
    Map(usize),
    // Takes an array and an index or a map and a key and gives `Some` of the
    // value there, or `None`, as `ToChar` does.
    Get(Rc<EnumDef>),
    // Replace a map with the array of its keys, of its values, or of its
    // entries as tuples, ordered by key.
    Keys,
    Values,
    Entries,
    Tuple(usize),
    // Takes the start and the end of a range; the flag tells whether the
    // end is in it.
    Range(bool),
    // Replaces a range with the last int in it and then the first, so that
    // the first is on top. An empty range gives a first int greater than
    // the last.
    Bounds,
    // Takes a range and an int, an array and a value, a map and a key, or
    // two strings, and tells whether the first holds the second.
    Contains,
    // Takes an array of strings and a separator and gives the strings with
    // the separator between them.
    Join,
    // Takes the field values in the order of the literal; `fields` gives
    // the place of each one in the struct.
    Struct {
        def: Rc<StructDef>,
        fields: Vec<usize>,
    },
    // Takes the field values as `Struct` does, followed by the struct that
    // the other fields come from.
    StructUpdate(Vec<usize>),
    // Takes the field values as `Struct` does.
    Enum {
        def: Rc<EnumDef>,
        variant: usize,
        fields: Vec<usize>,
    },
    // Takes an array and an index, or a map and a key.
    Index,
    // Takes a string or an array and a range of indexes, and gives the slice.
    SliceBy,
    // Takes the field at this place in the struct or the variant.
    Field(usize),
    // Takes an enum value and tells whether it is this variant.
    IsVariant(usize),
    // Each flag tells whether that bound is on the stack.
    Slice {
        start: bool,
        end: bool,
    },
    // A key of a map that the path ends with is put in if it is missing,
    // while any other step needs its place to be there.
    SetPlace {
        slot: usize,
        path: Vec<Step>,
    },
    // Takes a string from the place, one to add and the indexes and keys, and
    // puts both strings in the place as `SetPlace` does.
    Append {
        slot: usize,
        path: Vec<Step>,
    },
    Push {
        slot: usize,
        path: Vec<Step>,
    },
    // Takes the last element out of the array in the place and gives
    // `Some` of it, or `None` if the array is empty. They are the first and
    // the second variant of `option`.
    ArrayPop {
        slot: usize,
        path: Vec<Step>,
        option: Rc<EnumDef>,
    },
    // Takes a key and a value, puts them in the map in the place, and gives
    // `Some` of the value the key had before, or `None`, as `ArrayPop` does.
    Insert {
        slot: usize,
        path: Vec<Step>,
        option: Rc<EnumDef>,
    },
    // Takes a key out of the map in the place and gives its value as
    // `Insert` does.
    Remove {
        slot: usize,
        path: Vec<Step>,
        option: Rc<EnumDef>,
    },
    // Sorts the array in the place from the least value up.
    Sort {
        slot: usize,
        path: Vec<Step>,
    },
    Reverse {
        slot: usize,
        path: Vec<Step>,
    },
    Ref {
        slot: usize,
        path: Vec<Step>,
    },
    // Takes a reference and gives the value in its place.
    Load,
}

// One step of the path from a local to the place that changes.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    // Takes the next index from the stack.
    Index,
    // Takes the next key of a map from the stack, as `Index` does.
    Key,
    Field(usize),
}

// The indexes and keys that `path` takes from the stack.
pub fn indexes(path: &[Step]) -> usize {
    (path.iter())
        .filter(|step| matches!(step, Step::Index | Step::Key))
        .count()
}

#[derive(Debug, Default, PartialEq)]
pub struct Chunk {
    pub code: Vec<Op>,
    pub positions: Vec<Pos>,
}

#[derive(Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub chunk: Chunk,
}

#[derive(Debug)]
pub struct Bytecode {
    pub main: Rc<Function>,
    pub functions: Vec<Rc<Function>>,
    pub scope: Scope,
}

impl Chunk {
    pub fn emit(&mut self, op: Op, pos: Pos) -> usize {
        self.code.push(op);
        self.positions.push(pos);
        self.code.len() - 1
    }

    pub fn patch_jump(&mut self, at: usize) {
        let here = self.code.len();
        match &mut self.code[at] {
            Op::Jump(target)
            | Op::JumpIfFalse(target)
            | Op::NextInt { target, .. }
            | Op::NextItem { target, .. }
            | Op::Try { target, .. } => *target = here,
            op => panic!("cannot patch {op:?}: not a jump"),
        }
    }
}
