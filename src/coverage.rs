use std::fmt;

use crate::ast::Type;
use crate::lexer::Pos;
use crate::prelude::short_name;

// What a pattern of `match` matches, as the search for values that no arm
// matches sees it.
#[derive(Debug, Clone)]
pub enum Pat {
    Any,
    // A variant by its index, or `false` and `true` as 0 and 1, with what
    // its fields match.
    Case(usize, Vec<Pat>),
    // Ints from the first to the second, or characters by their places.
    Range(i64, i64),
    // A str, by its text.
    Literal(String),
    // A constant or a range up to one, by its text. Its value is not known,
    // so it is sure to match only what the same text does.
    Constant(String),
    // The alternatives of `|` with their positions. With none, it matches
    // nothing.
    Or(Vec<(Pat, Pos)>),
}

impl Pat {
    // What a pattern with an error matches, so that later arms are not
    // reported as unreachable because of it.
    pub const NOTHING: Pat = Pat::Or(Vec::new());

    pub fn chars(first: char, last: char) -> Pat {
        Pat::Range(place(first), place(last))
    }
}

// The codes from 0xd800 to 0xdfff belong to no character, so those after them
// move down. Otherwise a `match` would have to cover the gap.
const GAP: u32 = 0xd800;
const GAP_SIZE: u32 = 0x800;

// The place of `c` among all characters.
fn place(c: char) -> i64 {
    let code = u32::from(c);
    i64::from(if code < GAP { code } else { code - GAP_SIZE })
}

fn char_at(place: i64) -> char {
    let place = u32::try_from(place).expect("the place of a character");
    let code = if place < GAP { place } else { place + GAP_SIZE };
    char::from_u32(code).expect("the place of a character")
}

// A value that no arm matches, as an error message shows it. `_` stands for
// any value that is not listed beside it.
#[derive(Debug, Clone)]
pub enum Witness {
    Any,
    // A case with the names of its fields, if they have them, and what is
    // in the fields.
    Case(String, Vec<String>, Vec<Witness>),
}

impl fmt::Display for Witness {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Witness::Any => write!(f, "_"),
            Witness::Case(name, _, fields) if fields.is_empty() => {
                write!(f, "{}", short_name(name))
            }
            Witness::Case(name, names, fields) if !names.is_empty() => {
                let fields: Vec<String> = (names.iter().zip(fields))
                    .map(|(name, field)| format!("{name}: {field}"))
                    .collect();
                write!(f, "{name} {{ {} }}", fields.join(", "))
            }
            Witness::Case(name, _, fields) => {
                let fields: Vec<String> = fields.iter().map(ToString::to_string).collect();
                // A tuple, whose case has no name, keeps the comma of `(x,)`.
                let comma = if name.is_empty() && fields.len() == 1 {
                    ","
                } else {
                    ""
                };
                write!(f, "{}({}{comma})", short_name(name), fields.join(", "))
            }
        }
    }
}

// The values of a type that has few of them, with the types of their
// fields: the variants of an enum, `false` and `true`, and the only case of
// a struct or a tuple.
pub type Cases = Vec<Case>;

#[derive(Debug, Clone)]
pub struct Case {
    pub name: String,
    pub fields: Vec<Type>,
    // Empty if the fields have no names.
    pub names: Vec<String>,
}

// Looks for values that rows of patterns leave out. Each row has a pattern
// for each value in a list of them, and `match` starts with one value.
pub struct Search<F> {
    cases: F,
    // The alternatives of `|` met so far, and whether each matches a value
    // that nothing before it does.
    useful: Vec<(Pos, bool)>,
}

impl<F: Fn(&Type) -> Option<Cases>> Search<F> {
    pub fn new(cases: F) -> Self {
        Self {
            cases,
            useful: Vec::new(),
        }
    }

    // The values of `ty` that none of `pats` match.
    pub fn missing(&mut self, pats: &[Pat], ty: &Type) -> Vec<Witness> {
        let rows: Vec<Vec<Pat>> = pats.iter().map(|pat| vec![pat.clone()]).collect();
        let found = self.witnesses(&rows, &[Pat::Any], std::slice::from_ref(ty), true);
        found.into_iter().flatten().collect()
    }

    // The positions of the parts of `pat` that match only what `pats` do:
    // `pos` if it is all of `pat`, or else alternatives of `|`.
    pub fn unreachable(&mut self, pats: &[Pat], pat: &Pat, ty: &Type, pos: Pos) -> Vec<Pos> {
        self.useful.clear();
        let rows: Vec<Vec<Pat>> = pats.iter().map(|pat| vec![pat.clone()]).collect();
        let found = self.witnesses(
            &rows,
            std::slice::from_ref(pat),
            std::slice::from_ref(ty),
            true,
        );
        if found.is_empty() {
            return vec![pos];
        }
        let mut unreachable: Vec<Pos> = (self.useful.iter())
            .filter(|(_, useful)| !useful)
            .map(|(pos, _)| *pos)
            .collect();
        unreachable.sort();
        unreachable
    }

    // The values that `row` matches and none of `rows` do, where `types`
    // gives the type of each column. This is the usefulness check of
    // Maranget: `row` is needed after `rows` when the result is not empty.
    // The first column is split into its cases, and the search goes on in
    // the rows that remain for each case, with the fields of the case as
    // columns in place of the first one. `top` tells that the column is the
    // value of `match` itself, not a field.
    fn witnesses(
        &mut self,
        rows: &[Vec<Pat>],
        row: &[Pat],
        types: &[Type],
        top: bool,
    ) -> Vec<Vec<Witness>> {
        let Some((head, tail)) = row.split_first() else {
            return if rows.is_empty() {
                vec![Vec::new()]
            } else {
                Vec::new()
            };
        };
        let rows = expand(rows);
        let (ty, rest) = types.split_first().expect("a type for each column");
        match head {
            Pat::Or(alternatives) => self.alternatives(rows, alternatives, tail, types, top),
            Pat::Case(case, fields) => {
                let cases = (self.cases)(ty).expect("a case of a type with cases");
                let case = &cases[*case];
                let rows = specialize(&rows, head, fields.len());
                let row = [fields, tail].concat();
                let found = self.witnesses(&rows, &row, &[&case.fields, rest].concat(), false);
                rebuild(found, &case.name, &case.names, fields.len())
            }
            Pat::Range(least, greatest) => self.range(&rows, *least, *greatest, tail, types),
            Pat::Literal(text) | Pat::Constant(text) => {
                let rows = specialize(&rows, head, 0);
                rebuild(self.witnesses(&rows, tail, rest, false), text, &[], 0)
            }
            Pat::Any => self.any(&rows, tail, types, top),
        }
    }

    // The values that `|` with `alternatives` in the first column matches
    // and `rows` do not, noting which alternatives match any of them.
    fn alternatives(
        &mut self,
        mut rows: Vec<Vec<Pat>>,
        alternatives: &[(Pat, Pos)],
        tail: &[Pat],
        types: &[Type],
        top: bool,
    ) -> Vec<Vec<Witness>> {
        let mut found = Vec::new();
        for (alternative, pos) in alternatives {
            let row = [std::slice::from_ref(alternative), tail].concat();
            let mark = self.useful.len();
            let witnesses = self.witnesses(&rows, &row, types, top);
            let useful = !witnesses.is_empty();
            // An alternative that matches nothing new is reported by itself,
            // without the parts of it.
            if !useful {
                self.useful.truncate(mark);
            }
            match self.useful.iter_mut().find(|(p, _)| p == pos) {
                Some((_, seen)) => *seen |= useful,
                None => self.useful.push((*pos, useful)),
            }
            found.extend(witnesses);
            rows.push(row);
        }
        found
    }

    // The values that `rows` leave out, of those that `_` followed by `tail`
    // matches. The cases that rows start with are searched one by one, and
    // the values that only rows starting with `_` match are searched once.
    fn any(
        &mut self,
        rows: &[Vec<Pat>],
        tail: &[Pat],
        types: &[Type],
        top: bool,
    ) -> Vec<Vec<Witness>> {
        let (ty, rest) = types.split_first().expect("a type for each column");
        if ty == &Type::Int {
            return self.range(rows, i64::MIN, i64::MAX, tail, types);
        }
        if ty == &Type::Char {
            return self.range(rows, 0, place(char::MAX), tail, types);
        }
        let mut found = Vec::new();
        let Some(cases) = (self.cases)(ty) else {
            let mut literals = Vec::new();
            for row in rows {
                if let Pat::Literal(text) = &row[0]
                    && !literals.contains(text)
                {
                    literals.push(text.clone());
                }
            }
            for text in literals {
                let row = [&[Pat::Literal(text)], tail].concat();
                found.extend(self.witnesses(rows, &row, types, top));
            }
            let others = self.witnesses(&specialize(rows, &Pat::Any, 0), tail, rest, false);
            found.extend(prepend(&Witness::Any, others));
            return found;
        };
        let used =
            |case: usize| (rows.iter()).any(|row| matches!(row[0], Pat::Case(c, _) if c == case));
        let others = if (0..cases.len()).all(used) {
            Vec::new()
        } else {
            self.witnesses(&specialize(rows, &Pat::Any, 0), tail, rest, false)
        };
        // Listing every case of a field that no row looks into would say
        // less than `_`.
        if !top && !(0..cases.len()).any(used) {
            return prepend(&Witness::Any, others);
        }
        for (i, case) in cases.iter().enumerate() {
            let arity = case.fields.len();
            if used(i) {
                let head = Pat::Case(i, vec![Pat::Any; arity]);
                let row = [&[head], tail].concat();
                found.extend(self.witnesses(rows, &row, types, top));
            } else {
                let fields = vec![Witness::Any; arity];
                let head = Witness::Case(case.name.clone(), case.names.clone(), fields);
                found.extend(prepend(&head, others.clone()));
            }
        }
        found
    }

    // The values that ints from `least` to `greatest` followed by `tail`
    // match and `rows` do not. The ints are split where the ranges of rows
    // start and end, so each part is either inside a range or outside it,
    // and the rows that cover a part are searched with it as a case. Characters
    // that no range has are only `_`, as a list of them would be hard to read.
    fn range(
        &mut self,
        rows: &[Vec<Pat>],
        least: i64,
        greatest: i64,
        tail: &[Pat],
        types: &[Type],
    ) -> Vec<Vec<Witness>> {
        let mut starts = vec![least];
        for row in rows {
            if let Pat::Range(a, b) = row[0] {
                starts.push(a);
                starts.extend(b.checked_add(1));
            }
        }
        starts.retain(|&start| least <= start && start <= greatest);
        starts.sort_unstable();
        starts.dedup();
        let chars = types[0] == Type::Char;
        let mut others = None;
        let mut found = Vec::new();
        for (i, &start) in starts.iter().enumerate() {
            let end = starts.get(i + 1).map_or(greatest, |next| next - 1);
            let part = Pat::Range(start, end);
            let in_range =
                |row: &Vec<Pat>| matches!(row[0], Pat::Range(a, b) if a <= start && end <= b);
            if chars && !rows.iter().any(in_range) {
                others = Some(specialize(rows, &part, 0));
                continue;
            }
            let rows = specialize(rows, &part, 0);
            let witnesses = self.witnesses(&rows, tail, &types[1..], false);
            if (start, end) == (i64::MIN, i64::MAX) {
                found.extend(prepend(&Witness::Any, witnesses));
            } else {
                let text = if chars {
                    char_range_text(start, end)
                } else {
                    range_text(start, end)
                };
                found.extend(rebuild(witnesses, &text, &[], 0));
            }
        }
        if let Some(rows) = others {
            let witnesses = self.witnesses(&rows, tail, &types[1..], false);
            found.extend(prepend(&Witness::Any, witnesses));
        }
        found
    }
}

// A range of ints as a pattern would write it.
fn range_text(least: i64, greatest: i64) -> String {
    match (least, greatest) {
        _ if least == greatest => least.to_string(),
        (i64::MIN, _) => format!("..={greatest}"),
        (_, i64::MAX) => format!("{least}.."),
        _ => format!("{least}..={greatest}"),
    }
}

fn char_range_text(first: i64, last: i64) -> String {
    let (first, last) = (char_at(first), char_at(last));
    if first == last {
        format!("{first:?}")
    } else {
        format!("{first:?}..={last:?}")
    }
}

// Splits each row that starts with `|` into a row for each alternative.
fn expand(rows: &[Vec<Pat>]) -> Vec<Vec<Pat>> {
    let mut expanded = Vec::new();
    for row in rows {
        match &row[0] {
            Pat::Or(alternatives) => {
                let split: Vec<Vec<Pat>> = (alternatives.iter())
                    .map(|(alternative, _)| [std::slice::from_ref(alternative), &row[1..]].concat())
                    .collect();
                expanded.extend(expand(&split));
            }
            _ => expanded.push(row.clone()),
        }
    }
    expanded
}

// The rows that can match a value that starts with what `head` matches,
// with `arity` patterns for its fields in place of the first one. With
// `head` as `_`, these are the rows that start with `_`.
fn specialize(rows: &[Vec<Pat>], head: &Pat, arity: usize) -> Vec<Vec<Pat>> {
    let specialized = rows.iter().filter_map(|row| {
        let fields = match (&row[0], head) {
            (Pat::Any, _) => vec![Pat::Any; arity],
            (Pat::Case(a, fields), Pat::Case(b, _)) if a == b => fields.clone(),
            (Pat::Range(a, b), Pat::Range(c, d)) if a <= c && d <= b => Vec::new(),
            (Pat::Literal(a), Pat::Literal(b)) if a == b => Vec::new(),
            (Pat::Constant(a), Pat::Constant(b)) if a == b => Vec::new(),
            _ => return None,
        };
        Some([&fields, &row[1..]].concat())
    });
    specialized.collect()
}

fn prepend(head: &Witness, found: Vec<Vec<Witness>>) -> Vec<Vec<Witness>> {
    let prepended = found
        .into_iter()
        .map(|rest| [vec![head.clone()], rest].concat());
    prepended.collect()
}

// Puts the first `arity` values of each of `found` together as the fields
// of `name`, which have `names` if they have names.
fn rebuild(
    found: Vec<Vec<Witness>>,
    name: &str,
    names: &[String],
    arity: usize,
) -> Vec<Vec<Witness>> {
    let rebuilt = found.into_iter().map(|mut fields| {
        let rest = fields.split_off(arity);
        let case = Witness::Case(name.to_string(), names.to_vec(), fields);
        [vec![case], rest].concat()
    });
    rebuilt.collect()
}
