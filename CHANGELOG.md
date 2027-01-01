# Changelog

## [Unreleased]

### Added
- Methods of `float`: `sin`, `cos`, `tan`, `asin`, `acos`, `atan` and `atan2` in radians, as in `y.atan2(x)`, `exp`, `ln`, `log2`, `log10` and `pow`, as in `2.0.pow(0.5)`, which stop the program where there is no result, as in `0.0.ln()`; a trait with a method of such a name can no longer be implemented for `float`
- `exit(code)`, which ends the program with an exit code from 0 to 255, closes the REPL, and in a test is an error such as `exit with code 3`
- `eprint`, which prints to the error stream
- Escapes in strings and chars: `\r`, `\0` and `\u{1f600}`, which is a character by its code of 1 to 6 digits in base 16
- `a.get(i)` of an array, which returns `Some` of the element or `None` if there is no such index; a trait with a method `get` can no longer be implemented for an array
- Strings between backticks, where every character is itself, as in `` `{"path": "C:\new"}` ``, and which can take several lines
- Ranges of characters in patterns, such as `'a'..='z'`, `'a'..'z'`, `'a'..` and `..='z'`, in the order of their codes

### Changed
- Reading an item of an array or a map in a variable, as in `a[i]`, `ps[i].x` and `ps[i].x += 1`, takes about 1.2 to 1.7 times fewer processor instructions

### Fixed
- An argument or a line in the REPL that is not valid UTF-8 no longer crashes `rock` but is an error, such as `cannot read input: invalid data`, and the REPL goes on
- `rock` no longer crashes when nothing reads its output any more, as after `rock test . | head -1`, but ends with the error `cannot write output: broken pipe`
- Patterns, functions and strings with `{expr}` inside each other deeper than 256 no longer crash `rock` but are an error, as in other code: `nesting is too deep, the limit is 256`
- A closure that assigns to a variable around it but never reads it, as in `|| { n += 1; }`, no longer crashes `rock`
- Values nested very deep, such as a linked list of a million nodes, no longer crash `rock` when they are dropped, compared or printed
- A `{` in a string inside another value is printed as it is written in code, so `print(["\{x}"])` prints `["\{x}"]` and not `["{x}"]`

## [0.41.0] - 2027-01-01

### Added
- Tests, as in `test "adds" { assert(add(1, 2) == 3); }` at the top level of a file, and `rock test math.rk`, which runs those of a file and shows which fail and why; `test` is still a name anywhere else
- Tests that have to stop with an error, as in `test "divides" fails "division by zero" { half(1, 0); }`
- `rock test math.rk negative`, which runs only the tests with that text in the name, and `rock test .`, which runs those of all files in a folder and the folders inside it
- `rock check .`, which checks all files in a folder and the folders inside it, and shows each error once and how many there are
- The built-in function `assert`, which stops the program if its condition is false and shows both sides of a comparison, as in `assertion failed: 5 == 6`
- In `std::time`, `parse`, as in `time::parse("2026-12-30 14:05:09")`, which returns `None` for text that is not a date, and the methods `to_seconds` of a `Date`, which is the way back from `date`, and `weekday`, which gives a `Weekday` such as `Wednesday`
- The built-in function `sleep`, as in `sleep(0.5)`, which waits for that many seconds

### Changed
- Programs run faster: those with loops, arithmetic, calls, methods and changes of arrays, maps and fields take about 2.4 to 5 times fewer processor instructions, and `for` loops gain the most
- `s += "a"` and `s.push('a')` add to the end of the string without a copy of it, unless another variable holds the same string, so building a long string takes time in proportion to its length; `s = s + "a"` still copies
- A new key of a map and `m.remove(k)` no longer move all the keys after it, so filling a large map in any order no longer takes many seconds; a large map takes from 1.5 to 1.8 times as much memory

## [0.40.0] - 2026-12-31

### Added
- The module `std::random` with `random::new()` and `random::seeded(42)`, which make a `Random` with methods `int`, as in `rng.int(1..=6)`, `float`, `pick` of an array and `shuffle`, as in `rng.shuffle(&mut a)`, and the built-in function `random_seed`, which returns another int each time
- The built-in functions `now`, which returns the seconds from the start of 1970, and `clock`, which returns those from the start of the program as a float, and the module `std::time` with `date`, as in `time::date(now())`, which gives a `Date` in UTC with fields such as `year` and a method `to_str`
- Floats with a power of 10 in strings, as `{x:e}`, which gives `6.022e23`, `{x:.2e}` with 2 digits after the dot and `{x:12.2e}` with a width; `{x:e}` has as many digits as `to_float` needs to read the same number
- The built-in functions `rename`, as in `rename("a.txt", "old/a.txt")?;`, which gives a file or a folder a new path and replaces a file that has it, and `exists`, which tells whether a path is of a file or a folder

### Fixed
- `{x:.1}` and other numbers of digits after the dot round a half of a large float to the nearest result, so `1125899906842624.25` gives `1125899906842624.3` and not `1125899906842624.5`

## [0.39.0] - 2026-12-30

### Added
- `to_upper` and `to_lower` of a string and of a character, as in `"Rock".to_lower() == "rock"`, for any alphabet; a character stays as it is if its other case takes more than one, so `"ß".to_upper()` is `"SS"` but `'ß'.to_upper()` is `'ß'`
- Floats with a power of 10, as in `1.5e3`, `1e-3` and `6.022e23`; such a number is a float without a dot too
- The built-in functions `make_dir`, as in `make_dir("out/logs")?;`, which makes a folder with those above it and is fine if it is there, `remove_file`, and `remove_dir`, which removes only an empty folder

### Changed
- `str` and `char` now have methods `to_upper` and `to_lower`, so a trait with a method of that name can no longer be implemented for them
- `to_float` reads a power of 10 as well, so `"1.5e3".to_float()` and `"1.5E3".to_float()` are `Some(1500.0)` and no longer `None`

## [0.38.0] - 2026-12-30

### Added
- Formats in strings, such as `{x:.2}` with 2 digits after the dot of a float, `{s:8}` with at least 8 characters, `{x:8.2}` with both, `{n:<8}` and `{s:>8}` with the value on the left and on the right, and `{n:02}` with zeros before a number; a half goes away from zero, as in `round`
- `print(r)` and `"{r}"` write the value that a reference `r` leads to, without `*r`
- `for x in r` goes over the array, string, range or map that a reference `r` leads to, without `*r`
- Operators on the bits of ints: `&`, `|`, `^`, `~`, `<<` and `>>`, as in `mode & WRITE != 0` and `color >> 16 & 0xff`, with `&=`, `|=`, `^=`, `<<=` and `>>=`; a shift by less than 0 or more than 63 bits stops the program
- The type of `[]`, `[:]`, `None` and other values with unknown parts from later code, as in `let mut a = []; a.push(1);`, `let mut m = [:]; m["a"] = 1;` and `let mut x = None; x = Some(1);`; code that needs the type before that, as `for x in a` does, is an error that shows where it is
- Ints in other bases in strings, as `{n:x}`, `{n:X}`, `{n:o}` and `{n:b}` in base 16, 8 and 2, also with a width, as in `{n:08b}`; a negative one has a `-` before its digits
- A base for `to_int` of a string, as in `"ff".to_int(16)`; one that is not from 2 to 36 stops the program
- The built-in functions `append_file`, as in `append_file("log.txt", "started\n")?;`, which adds to the end of a file or makes it, `list_dir`, as in `for name in list_dir("docs")? { ... }`, which returns the sorted names of the files and folders in a folder, and `is_dir`, which tells whether a path is a folder

### Fixed
- A closure whose parameter gets a reference without its type written, as in `let f = |x| *x + 1; f(&4)`, no longer crashes or takes the wrong arm of a `match`
- `m["a"]` with an undefined variable `m` gives one error, without `expected int, found str` for the key
- `break` and `continue` in the second argument of `write_file`, as in `write_file(path, if done { break } else { s })`, no longer crash the program or print an extra value at its end

## [0.37.0] - 2026-12-29

### Added
- `&&` after `if let` and `while let`, as in `if let Some(n) = x && n > 3 { ... }` and `if ready && let Some(n) = x && let Some(m) = f(n) { ... }`, where each part sees the variables of those before it and `else` runs if any of them fails; a part such as `let m = n * 2` can name a value for the next ones
- Assignment of the parts of a tuple, as in `(a, b) = (b, a);`, `(a[i], a[j]) = (a[j], a[i]);` and `(p.x, _) = size();`, from left to right after the whole value is found
- Ints in hexadecimal, octal and binary, such as `0xff`, `0o755` and `0b1010`
- `_` between the digits of a number, as in `1_000_000`, `0xff_ff` and `3.141_592`

### Changed
- `&&` ends the value of `if let` and `while let`, so `if let false = a && b` now means `(let false = a) && b`, and `||` there needs parentheses, as in `if let false = (a || b)`

## [0.36.0] - 2026-12-29

### Added
- Constants such as `const WIDTH: int = 80;`, which functions see too, in the whole file and with `pub` in others, as `geo::WIDTH`; the value can have literals, operators, arrays, maps, tuples, structs, variants of enums and other constants, and is found once, before the program starts
- Constants in patterns, where the name of an int, bool, char or str stands for its value, as in `WIDTH => "end"`, `Some(QUIT) => ...` and `0..WIDTH => "inside"`; a `match` does not count them as covering any values
- `PI` and `E` in `std::math`

### Changed
- `const` is now a keyword, so it can no longer be a name
- All messages name `Some`, `None`, `Ok` and `Err` without their enum, as in `Some expects 1 argument, got 2`, and `print(Some)` writes `<fn Some>`

## [0.35.0] - 2026-12-27

### Added
- `loop { ... }`, which repeats its body until `break`, `return` or `?` leaves it and has the value that `break` gives, as in `let n = loop { i += 1; if i * i > 50 { break i; } };`; all `break`s of one `loop` give the same type, and a function can end with a `loop` without `break` whatever it returns
- `let` with `else`, as in `let Some(n) = s.to_int() else { return Err("bad number"); };`, which gives the variables of the pattern to the rest of the block and runs `else` if the pattern does not match; `else` must leave with `return`, `break`, `continue` or `panic`
- `Some`, `None`, `Ok` and `Err` without `Option::` and `Result::`, as in `Some(n) => Ok(n)` and `map(a, Some)`; the longer names work as before
- A warning for each name from `use` that its file does not need, as in `unused 'use': math`, in every file of the program but not in the REPL; names starting with `_` are exempt, and so are modules that give methods to types of other files or to built-in ones, as `impl Show for int` does
- A warning for a `Result` that nothing uses, as in `write_file("a.txt", s);`, where an error would be lost; `let _ = write_file("a.txt", s);` ignores it on purpose
- The built-in functions `read_file` and `write_file`, as in `let text = read_file("a.txt")?;` and `write_file("b.txt", text)?;`, which return a `Result` with a message such as `cannot read 'a.txt': ...` in `Err`

### Changed
- `loop` is now a keyword, so it can no longer be a name
- Functions and variables can no longer be called `Some`, `None`, `Ok` or `Err`, which now stand for the variants of `Option` and `Result`; until now `None => ...` in a `match` made a variable, which matched every value
- The message about missing cases names these variants without their enum, as in `match is not exhaustive: None is not covered`

### Fixed
- `return` without a value works before `,`, `)` and `]`, as in the arm `1 => return,`
- A method with `&self` called right on a variant without fields, as in `Shape::Empty.area()` and `Option::None.is_none()`, works instead of crashing, and one with `&mut self` gets the right error

## [0.34.0] - 2026-12-25

### Added
- Methods of `Option` and `Result`, as in `s.to_int().unwrap_or(0)` and `s.to_int().ok_or("bad number")?`: `unwrap`, `expect`, `unwrap_or`, `map` and `and_then` of both, `is_some`, `is_none` and `ok_or` of `Option`, `is_ok`, `is_err`, `map_err` and `ok` of `Result`
- The built-in function `panic`, which stops the program with a message of its own as the error, as in `panic("{n} is odd")`, and fits where any type is expected, as in `Option::None => panic("no value")`
- Other names in `use`, as in `use std::math as m;` and `use geo::{Point as P, area};`, so that a program can use its own `math` and `std::math` together; `as` is still a name elsewhere
- `use` in the REPL, as in `use std::math;`, whose names also serve the next lines; files are found from the folder where `rock` was started, and each is read only once
- A standard library, whose modules every program can use, as in `use std::math;` and `use std::list::{sum, find};`: `std::math` with `min`, `max`, `clamp`, `pow` and `gcd`; `std::list` with `sum`, `min`, `max`, `find`, `position`, `any`, `all`, `count`, `fold`, `zip`, `sort_by`, `group_by`, `unique`, `flatten` and `chunks`; `std::text` with `starts_with`, `ends_with`, `find`, `replace`, `repeat`, `words`, `lines`, `split_once`, `trim_start`, `trim_end`, `pad_start` and `pad_end`
- Files in folders: `use shapes::circle;` gives the file `shapes/circle.rk` as `circle`, `use shapes::circle::{Circle, area};` names from it and `use shapes::{circle, square};` two files; paths start from the folder of the file that is run, also in files inside other folders

### Changed
- `Option` and `Result` have methods, so programs can no longer declare ones with the same names, such as `unwrap` and `map`, for them, nor implement for them a trait with such a method
- `std` at the start of a path in `use` is the standard library, so a file `std.rk` can no longer be used
- Other files see only the functions, structs, enums and traits that a file declares with `pub`, as in `pub fn area(a: int) -> int`, so files that are used need it before these declarations
- Other files see only the fields of a struct and the methods and functions in `impl` that have `pub`, as in `pub struct Stack { items: [int], pub name: str }` and `pub fn len(&self) -> int`; a literal of a struct with other fields needs `..s` there, and a pattern needs `..`; the methods of traits and the fields of variants are always seen
- `pub` is now a keyword, so it can no longer be a name

### Fixed
- In the REPL a function declared after a variable of the same name, as `fn f() {}` on a line after `let f = 3;`, can be called
- An error inside `filter`, such as a stack overflow, is reported where the program calls `filter`, not at a line that the program does not have

## [0.33.0] - 2026-12-24

### Added
- Programs of several files: `use geo;` at the start of a file gives it what `geo.rk` in the same folder declares, as `geo::area(1)` and `geo::Point`, and `use geo::{Point, area};` gives these names without the prefix; such a file has only declarations, files can use each other, and errors and warnings in it start with its name, as in `geo.rk:3:5: division by zero`

### Changed
- `use` is now a keyword, so it can no longer be a name

## [0.32.0] - 2026-12-24

### Added
- Methods of `float`: `floor`, `ceil` and `round`, which rounds a half away from zero, return a whole number as a float, and `sqrt` returns the square root and stops the program if the number is negative
- `abs` of an int or a float, which returns the absolute value
- Traits: `trait Shape { fn area(&self) -> int; }`, implemented for structs and enums with `impl Shape for Rect { ... }`, let a function with a bound `T: Shape` call `x.area()` on a value of `T`
- Several bounds on a type parameter, as in `T: Shape + Ord`
- Traits can be implemented for the built-in types `int`, `float`, `bool`, `char`, `str` and `Range`, arrays and maps, as in `impl Show for int` and `impl<T: Show> Show for [T]`, so that `5.show()` works
- A method of a trait can have a body, as in `trait Shape { fn area(&self) -> int; fn empty(&self) -> bool { self.area() == 0 } }`, which the types that leave the method out of their `impl` take
- Bounds of a trait, as in `trait Shape: Ord + Show`, which a type must satisfy to implement it and which `T: Shape` then also gives

### Changed
- `trait` is now a keyword, so it can no longer be a name

### Fixed
- An assignment through a reference right after a block, as in `for i in 0..2 { ... } *r = 1;`, is no longer read as a product and reported as an error
- A syntax error inside braces, as in `match x { 1.5 => 1 }` or `struct P { x: int; y: int }`, no longer also reports the closing `}` or the rest of the braces

## [0.31.0] - 2026-12-23

### Added
- The type `float` of 64-bit numbers with literals such as `1.5`, `+ - * / %`, unary minus, compound assignment and comparisons; floats and ints do not mix in arithmetic, and floats are printed with a dot, as in `3.0`; division by zero and a result that is too large stop the program with an error, so a float is never NaN or infinite and can be sorted, be a map key and stand for `T: Ord`
- Conversions to and from `float`: `n.to_float()` of an int, `x.to_int()`, which drops the fraction and stops the program if the result does not fit in an `int`, `x.to_str()`, and `s.to_float()`, which returns `Option::Some` of the number that the string writes, such as `"1.5"` or `"-2"`, or `Option::None`

### Changed
- `float` is now a built-in type, so a struct or an enum can no longer have this name

### Fixed
- A compound assignment to an undefined variable, as in `y += "a"`, no longer also reports the type of the value

## [0.30.0] - 2026-12-22

### Added
- The built-in function `args`, which returns the arguments after the file in `rock run file.rk a b` as `[str]`, here `["a", "b"]`, and `[]` in the REPL
- The built-in function `read_line`, which returns `Option::Some` of the next line of the input without its line break, or `Option::None` at the end of the input, as in `while let Option::Some(line) = read_line() { ... }`; input that is not UTF-8 stops the program with an error
- The operator `?`: in a function or a closure `e?` gives the value in `Option::Some` or `Result::Ok`, and otherwise returns `Option::None` or the same `Result::Err` from it, as in `total += parse(w)?;`; the function must return an `Option`, or a `Result` with the same error type

## [0.29.0] - 2026-12-21

### Added
- The method `to_str` of `int`, `char` and `bool`, which returns the string that writes the value, as in `"n = " + n.to_str()`
- Bounds on the type parameters of structs and enums, as in `struct Index<K: Ord, V> { m: Map<K, V> }` and `enum Tree<T: Ord> { Leaf, Node(T) }`: inside the declaration the values of `K` can be compared and be map keys, and every type argument must satisfy the bounds, whether it is written, as in `Index<fn(), int>` and the type of an `impl`, which repeats them, as in `impl<K: Ord, V> Index<K, V>`, or comes from a literal or a variant, as in `Index { m: [:] }` and `Tree::Node(x)`
- String interpolation: `"{k}={v}"` writes the value of each expression in braces as `print` writes it, so `print("{x}")` prints what `print(x)` does, and the expression may hold strings of its own, as in `"first {m["a"] + 1}"`; `\{` writes a brace

### Changed
- A `{` in a string now starts an interpolated expression; write `\{` for the brace itself, as in `"set: \{x}"`

### Fixed
- A map type with keys that `<` cannot order, as in `let m: Map<fn(), int> = [:];` or a parameter `m: Map<T, int>` without `T: Ord`, is now an error where it is written, even if the map is never used
- A struct literal or a variant with a field that is already an error, as in `S { items: y }` or `E::A(y)` with an undefined `y`, no longer also reports that the type arguments need annotations

## [0.28.0] - 2026-12-21

### Added
- Maps such as `["a": 1, "b": 2]` of type `Map<str, int>`, with `[:]` for an empty one: the keys are kept in order, so `for (k, v) in m` and `print` go from the least key up; `m[k]` reads a value and stops the program with `key not found` if the key is missing, `m[k] = v` adds a key or gives it another value, and `m[k] += 1`, `m[k].push(x)` and `&mut m[k]` change the value of a key that is there, and the methods `get`, `insert`, `remove`, `contains`, `len`, `keys` and `values` read and change the map; keys are values that `<` orders, maps compare with `==`, and copies are independent, as with arrays

## [0.27.0] - 2026-12-20

### Added
- References in struct fields, as in `struct Cursor { items: &mut [int], at: int }` made as `Cursor { items: &mut a, at: 0 }`: the struct borrows what its references lead to, as a reference does, so it can only be passed as an argument, kept in a variable or returned; `c.items.push(1)`, `c.items[0] = 5`, `*k.n += 1`, `make(&mut a).items[0] = 5` and `*make(&mut a).items = [5]` change the place behind a `&mut` field, `let r = c.items;` takes the reference out, and `&mut *k.n` borrows again what it leads to; such a struct cannot be a field of another struct or a variant, be borrowed or get another reference in a field after it is made

## [0.26.0] - 2026-12-20

### Added
- Changing the place behind a reference that a call returns: `*first(&mut a) = 1;`, `*p.x() += 1;`, fields and indexes after the call, as in `pick(&mut a, &mut b).x = 1;` and `row(&mut g, 0)[1] += 1;`, and `push`, `pop`, `sort`, `reverse` and methods with `&mut self` on it, as in `row(&mut g, 0).push(1)` and `b.c().inc()`
- Functions and methods that return references, as in `fn first(a: &mut [int]) -> &mut int { &mut a[0] }` and `fn x(&mut self) -> &mut int { &mut self.x }`: the reference leads where the references passed to the call lead, the receiver of `&self` or `&mut self` included, so `let r = first(&mut a);` borrows `a`, and a function cannot return a reference to its own variable
- A reference in a variable stops borrowing in a branch of `if` or `match` that does not mention it, if nothing after the branch does, so `if c { r.push(1); } else { a.push(2); }` is allowed; in a loop, the next round counts as after

### Fixed
- The arguments of a call can no longer change a place that an earlier argument borrows, or that the method borrows as the value it is called on, as in `f(&mut a, { a.push(1); 0 })` and `a.push({ a.pop(); 1 })`; reading it, as in `f(&mut a, a.len())`, is still allowed

## [0.25.0] - 2026-12-20

### Added
- Array methods `a.contains(x)`, `a.sort()`, `a.reverse()` and `a.join(sep)` for `[str]`
- Functions, structs, enums and `impl` blocks declared in blocks, seen in the whole block and hiding declarations of the same name outside it; a function declared in a block does not see the variables around it
- Closures in variables without the types of their parameters, as in `let f = |x| x + 1; f(2)`, which take them from where the variable is first used: the arguments of a call or the type expected there
- `&` borrows values that are not in variables, as in `sum(&[1, 2])`, `&a[1..]`, `make().len2()` with `&self` and `let r = &make();`
- References copied into other variables, `let s = r;`, pointed at other places, `r = &mut b;` with `let mut r`, and borrowed through, `&mut *r`; a reference cannot lead to a variable that ends before it

## [0.24.0] - 2026-12-19

### Added
- Ranges as values: `let r = 0..n;` and `0..=n` have the type `Range`, print as `0..3`, compare with `==`, have methods `r.len()` and `r.contains(i)`, and work in `for i in r` and slices `s[r]`; slices also take `s[a..=b]`
- String methods `s.trim()`, `s.split(sep)`, `s.contains(t)` and `s.to_int()`, which returns `Option<int>`

## [0.23.0] - 2026-12-11

### Added
- The type `char` of Unicode characters, with literals such as `'a'` and `'\''`, comparison, `match` patterns, `for c in s` over the characters of a string, `s.chars()` and `s.push(c)`
- Struct patterns such as `Point { x: 0, y }` in `match`, `if let` and `while let`, and `let Point { x, y } = p;` and `for Point { x, .. } in ps` with patterns that match any value; `..` leaves out the other fields
- Enum variants with named fields, such as `Rect { w: int, h: int }`, with literals `Shape::Rect { w: 1, h: 2 }`, patterns `Shape::Rect { w, .. }` and printing as `Rect { w: 1, h: 2 }`
- Any pattern that matches every value of its type in `let` and `for`, such as `let Wrap::Only(x) = w;` for an enum with one variant or `let n @ (a, b) = t;`; a pattern that leaves values out is an error that names them
- Methods `c.is_digit()`, `c.is_alpha()`, `c.is_space()` and `c.to_int()` of `char`, and `n.to_char()` of `int`, which returns `Option<char>`

## [0.22.0] - 2026-12-11

### Added
- Block comments `/* ... */`, which can span lines and nest, so `/* a /* b */ c */` is one comment
- Struct literals can write `Point { x, y }` for `Point { x: x, y: y }`, and `Point { x: 1, ..p }` takes the fields it leaves out from `p`, a value of the same type
- A warning for the pattern of `if let` or `while let` that matches every value, as in `if let (a, b) = t`
- A closure takes the types of its parameters from the type that a function returns, as in `fn adder(n: int) -> fn(int) -> int { |x| x + n }`, and from the type of the closure that returns it, as in `|a| |b| a + b`. The type that a value goes to reaches it through blocks, `if`, `match`, `return`, and the items of arrays and tuples
- A generic function or variant can be a value where its type is known, as in `map(a, Option::Some)` and `let f: fn(int) -> int = id;`: it takes its type arguments from there, and they must satisfy its bounds

## [0.21.0] - 2026-12-09

### Added
- Any expression that gives a function can be called, as in `fs[0](1)`, `make()(2)` and `(p.f)(3)`. `p.f(3)` still calls a method, and if `P` has no method `f` but a field `f` with a function, the error says to write `(value.f)(...)`
- Closures: `|x: int| x * k` and `|x: int| -> int { x * k }`, whose return type comes from the body unless it is declared. A closure has the same type as a function, such as `fn(int) -> int`, and copies the variables it uses when it is made, so `let get = || total;` keeps the value that `total` had then. It cannot capture a variable that holds a reference. `return` in a closure leaves the closure
- A closure can leave out the types of its parameters where it is an argument, as in `map(a, |x| x * 2)`, or the value of a `let` with a declared type: they come from the type of the parameter, with the type arguments that the arguments before it give
- Built-in `map(a, f)` and `filter(a, keep)`, as in `filter(words, |w| w.len() > 1)`
- A closure can change its copies of `mut` variables, which it keeps between calls, as a counter does: `let mut n = 0; let mut next = || { n += 1; n };`. Such a closure has the type `fn mut() -> int`, can only be called through a `mut` variable or a `&mut`, and goes wherever a `fn mut` is expected, as functions do too. `map` and `filter` take a `fn mut`

## [0.20.0] - 2026-12-07

### Added
- `match`, `if let` and `while let` read through a reference, so a method with `&self` can `match self` without `*`
- Assignment is an expression of type `()`, so a `match` arm can be `Ok(n) => total += n,` and a block can end with one: `if c { x = 1 } else { x = 2 }`. `a = b = 1` is a type error, as `b = 1` is `()`
- Tuples: `(1, "a")` has the type `(int, str)`, and `(1,)` with a comma is a tuple of one item, of type `(int,)`, while `(1)` is just `1`; `t.0` and `t.1` read and assign its items, `==` compares tuples and `print` shows them as `(1, "a")`. Patterns take them apart, as in `(0, _) => "zero"`, and so does `let (a, (b, _)) = t;`, whose pattern can only hold names, `_` and tuples
- `for (i, x) in enumerate(a)`: `for` takes a tuple apart the way `let` does, and the built-in `enumerate` gives each element of an array with its index
- Bounds on type parameters: `fn has<T: Eq>(a: [T], x: T) -> bool` can compare values of `T` with `==` and `!=`, and `fn max<T: Ord>(a: T, b: T) -> T` also with `<`, `<=`, `>` and `>=`. A call with a type that does not satisfy the bound, such as a function, is a type error. `impl<T: Eq>` bounds the type parameters of all its methods; structs and enums cannot have bounds
- `<`, `<=`, `>` and `>=` order every type that `==` compares: `bool` with `false` before `true`, arrays, tuples and structs by their first elements or fields that differ, so `[1, 2] < [1, 2, 0]` and `(1, "b") > (1, "a")`, and enums by the order of their variants and then by their fields. `Option::None` is less than any `Option::Some`, as `None` is now the first variant of `Option`
- `mut` before a name in a pattern makes its variable mutable, as in `let (mut a, b) = t;`, `for (i, mut x) in enumerate(a)` and `Option::Some(mut n) => ...`. The variable holds a copy, so changing it does not change the value that was matched, and every alternative of `|` must bind a name with or without `mut` alike
- A comma may follow the last item of any list: arguments, arrays, tuples, parameters, type parameters and arguments, struct fields and literals, enum variants and patterns, as in `[1, 2,]` and `struct S { x: int, }`
- `Self` inside an `impl` block names its type, in types, calls, struct literals and patterns, as in `fn new(x: T) -> Self { Self { x: x } }` and `Self::Empty => 0`
- `name @ pattern` binds the value that the pattern matches, as in `d @ 0..=9 => d`, `c @ Shape::Circle(_) => c` and `let (t @ (a, b), c) = x;`. `|` takes in less than `@`, so `x @ (1 | 2)` needs the parentheses

## [0.19.0] - 2026-12-07

### Added
- Nested patterns: a field of a variant in a pattern can be any pattern, as in `Opt::Some(Shape::Circle(0)) => 0`
- `|` in patterns, as in `0 | 1 => "small"` and `E::A(1 | 2)`: the arm matches when any of the alternatives does, and every alternative binds the same names with the same types
- Guards: `n if n > 0 => n` takes the arm only when the condition is true; arms with a guard do not count when `match` is checked to cover every value
- `if let`: `if let Opt::Some(Shape::Circle(r)) = o { r } else { 0 }` runs the first branch when the value matches the pattern, with its names bound only there; `else if let` chains such tests
- `while let`: `while let List::Cons(n, tail) = rest { ... }` runs the body as long as the value matches the pattern
- Inclusive ranges in `for`: `for i in 1..=n` includes `n`, and `for i in 0..=9223372036854775807` stops without overflow
- Range patterns `1..=5`, `1..5`, `10..`, `..=-1` and `..0`, as in `10..=99 => "two digits"`; a range that matches no value, such as `5..=1`, is an error
- Generic structs, enums and functions: `enum Either<A, B> { Left(A), Right(B) }`, `struct Pair<A, B> { a: A, b: B }` and `fn or<T>(o: Option<T>, d: T) -> T`. Types are written with their arguments, as `Option<int>`, which come from the values in expressions: `Option::Some(1)` is an `Option<int>`, and `Option::None` fits any `Option`. Methods go in `impl<T> Stack<T>`, or in `impl Pair<int, int>` for only some of the types. Values of a type parameter cannot be compared, and a reference cannot stand for one
- Built-in `Option<T>` and `Result<T, E>`: `enum Option<T> { Some(T), None }` and `enum Result<T, E> { Ok(T), Err(E) }` are declared before every program and in the REPL
- `a.pop()` takes the last element out of an array and returns `Option::Some` of it, or `Option::None` if the array is empty

### Changed
- `match is not exhaustive` shows the values that no arm matches as patterns, such as `E::B(_)` or `Opt::Some(Shape::Empty)`, at most three of them; for ints it shows the ranges that are left out, as in `..=0, 2..`
- `let a = [];` reports `type annotations needed for [_]`, as does any value whose type has unknown parts, such as `Option::None`
- A program cannot declare its own `Option` or `Result`: that is a `duplicate type` error

## [0.18.0] - 2026-12-05

### Added
- Shared references: a parameter can have the type `&T`, such as `fn sum(a: &[int])`, and a call passes `&a`, which needs no `mut`. A `&T` reference only reads its place, and a `&mut T` can be passed where `&T` is expected. Methods can take `&self`, so `p.len2()` borrows `p` as `&p` would
- One call cannot pass a `&mut` reference to a place together with another reference to the same place or to a part of it: `swap(&mut a[0], &mut a[1])` and `f(&mut a, &a)` are errors, while `swap(&mut p.x, &mut p.y)` is not
- References in variables: `let r = &mut a;` and `let r: &[int] = &a;`. While `r` is still used later in its block, nothing else uses `a` if `r` is a `&mut`, and nothing changes `a` if `r` is a `&`. A borrow from an earlier line of the REPL lasts until another variable takes its name
- Enums: `enum Shape { Circle(int), Rect(int, int), Empty }` declares variants without fields or with fields in parentheses; `Shape::Circle(2)` and `Shape::Empty` make values, which `==` compares and `print` shows as `Circle(2)` and `Empty`; `impl Shape` adds methods; a variant with fields is also a function, as in `let f = Shape::Circle;`
- `match`: `match s { Shape::Rect(w, h) => w * h, Shape::Circle(_) => 0, other => 1 }` tries the arms in order; a pattern is a variant whose fields are names or `_`, an integer, `true` or `false`, a string, a name that takes any value or `_`; a `match` that misses a variant, `true` or `false`, or a value of another type without `_` or a name is an error, and an arm that can never match is a warning

### Changed
- The errors `duplicate struct` and `recursive struct` are now `duplicate type` and `recursive type`, as they also apply to enums

## [0.17.0] - 2026-12-03

### Added
- Methods: `impl Point { fn len2(self) -> int { self.x * self.x + self.y * self.y } }` declares methods, called as `p.len2()`; `self` is the value the method is called on, and `mut self` changes only the method's own copy. `impl` blocks are declared at the top level, a struct can have several of them, and a method may share its name with a field
- Functions in `impl` blocks without `self`, such as `fn new(x: int, y: int) -> Point`, called as `Point::new(1, 2)`; any function in `impl Point` can be called as `Point::name`, so `Point::len2(p)` calls a method
- References: a parameter can have the type `&mut T`, such as `fn inc(c: &mut Counter)`, and a call passes `&mut c`, `&mut a[i]` or `&mut p.x`, so the function changes the caller's variable. `*r` reads and `*r = v` writes the value, while `r.x`, `r[i]` and method calls need no `*`. A reference can only be a parameter, passed on as an argument
- Methods with `&mut self`, such as `fn inc(&mut self) { self.n += 1; }`: `c.inc()` borrows `c` as `&mut c` would and changes it, and `Counter::inc(&mut c)` calls the method as a function

### Changed
- `len`, `push` and `bytes` are methods instead of functions: `s.len()`, `a.len()`, `a.push(v)` and `s.bytes()`. `len(a)`, `push(a, v)` and `bytes(s)` are no longer accepted

## [0.16.0] - 2026-11-29

### Added
- Structs: `struct Point { x: int, y: int }` declares a new type, and `Point { x: 1, y: 2 }` creates a value of it, with every field given once, in any order; the fields are evaluated in the order written. Structs are declared at the top level and can be used before their declaration, also as field types; a struct can contain itself only through an array, as in `struct Tree { kids: [Tree] }`. `==` and `!=` compare structs field by field, and `print` shows them as `Point { x: 1, y: 2 }`. In the condition of `if` and `while` and after `in`, a struct literal needs parentheses: `if p == (Point { x: 1, y: 2 }) { … }`. `struct` is now a keyword
- Field access `p.x`, also in chains with indexes and slices such as `path.points[1].x` and `p.name[1..]`; `-p.x` is `-(p.x)`. Fields can be changed in place with `=`, compound assignment and `push`: `p.x = 1`, `a[i].x += 1`, `push(p.kids, k)`; a struct is a value, so a change never reaches a copy

## [0.15.0] - 2026-11-23

### Added
- The remainder operator `%`, with the precedence of `*` and `/`. The result has the sign of the dividend, so `-7 % 3` is `-1` and `a / b * b + a % b` is always `a`; `x % 0` fails at runtime as division by zero
- Line comments: `//` starts a comment that runs to the end of the line. A comment can stand wherever a space can and may contain any characters
- Compound assignment `x += v;`, as well as `-=`, `*=`, `/=` and `%=`, for a `mut` variable or an element of one, as in `a[i] += 1;`. Like `=`, it is a statement, not an expression. The variable or element is read before `v` is evaluated, and each index is evaluated only once; `s += "a"` appends to a string

## [0.14.0] - 2026-11-21

### Added
- `for` loops: `for i in a..b { … }` runs the body for `i` from `a` up to, not including, `b`, and not at all if `a >= b`; both bounds are evaluated once, before the loop. `for x in a { … }` runs the body for each element of the array `a`, which is also evaluated once, so changing `a` in the body does not change the loop. The loop variable is a new immutable variable on each iteration, visible only in the body, and `break` and `continue` work as in `while`. `for` and `in` are now keywords, so they can no longer name variables

## [0.13.0] - 2026-11-20

### Added
- Slices: `s[a..b]` returns a new string or array with the bytes or elements from `a` up to, not including, `b`; either bound can be left out, as in `s[a..]` and `s[..b]`. A bound outside the value, a start after the end, or a string slice that cuts a character in two, as in `"привет"[1..]`, fails at runtime. A slice is a copy, so it cannot be assigned to or pushed to
- `bytes(s)` returns the bytes of a string as `[int]`, so `bytes("ж")` is `[208, 182]`

## [0.12.0] - 2026-11-20

### Added
- Arrays: literals such as `[1, 2, 3]`, types such as `[int]` and `[[str]]`, indexing with `a[i]`, which fails at runtime outside the array, assignment to an element of a `mut` variable with `a[i] = v`, appending with `push(a, v)`, where `a` is a `mut` variable or an element of one, comparison with `==` and `!=`, and `len` of an array. Arrays are values: changing an array in one variable does not change a copy in another. `print` writes strings inside an array in quotes, as in `["a", "b"]`
- Type annotations on `let`, such as `let n: int = 1;`, which also allow an empty array: `let a: [int] = [];`

## [0.11.0] - 2026-11-18

### Added
- Strings: literals such as `"hello"` with the escapes `\n`, `\t`, `\\` and `\"`, the type `str`, concatenation with `+`, and comparison with `==`, `!=`, `<`, `<=`, `>` and `>=`, where order follows character codes. `print` writes a string without quotes
- `len` returns the length of a string in bytes, so `len("привет")` is `12`

### Fixed
- A long chain of operators such as `1 + 1 + … + 1` no longer overflows the stack

## [0.10.0] - 2026-11-17

### Changed
- Type errors no longer stop at the first one: `rock run`, `rock check` and the REPL report all type errors in the program, sorted by position, together with warnings. An undefined name or a wrong type is reported once, not again in every expression that uses it
- Syntax errors no longer stop at the first one either: the parser skips the broken statement and goes on, so `rock run`, `rock check` and the REPL report all syntax errors at once. A program with syntax errors is not type-checked

### Fixed
- Deeply nested input, such as a million parentheses, no longer crashes `rock` with a stack overflow: nesting deeper than 256 levels is a syntax error

## [0.9.0] - 2026-11-17

### Added
- `mut` parameters: `fn f(mut n: int)` lets the function assign to `n`; the caller's value is not affected
- Warnings: a variable declared `mut` but never assigned is reported as `warning: 1:9: variable does not need to be mutable: x`; the program still runs. `rock run`, `rock check` and the REPL print warnings to stderr
- Warning for unused variables and parameters: `warning: 1:5: unused variable: x`; assigning a variable does not count as using it. Names starting with `_` are allowed to stay unused

## [0.8.0] - 2026-11-16

### Added
- Programs are type-checked before they run: mismatched types, wrong argument counts and calls of non-functions are reported with their position, even in code that is never reached. The REPL remembers the types of earlier lines
- `rock check <file>` reports parse and type errors without running the program

### Changed
- Function parameters need type annotations, and functions declare their return type, e.g. `fn add(a: int, b: int) -> int`; without `->` a function returns `()`. Types are `int`, `bool`, `()` and function types such as `fn(int) -> int`
- `if` without `else` and `while` bodies must have type `()`, e.g. `if c { 1 }` is now an error; write `if c { 1; }`
- Variables are immutable unless declared with `let mut`, e.g. `let mut x = 1; x = 2;`; `mut` is now a keyword

## [0.7.0] - 2026-11-15

### Changed
- Programs run on a bytecode virtual machine instead of the tree-walking interpreter
- Undefined names are reported before the program runs, even in code that is never reached, e.g. `if false { y }`
- Functions no longer see top-level variables; pass values as arguments instead
- Functions can be called before their declaration, so mutual recursion works
- Declaring the same function twice in a program is an error
- Calling `print` with a wrong number of arguments is reported before the program runs

## [0.6.0] - 2026-11-14

### Added
- `break;` and `continue;` inside `while` loops; outside a loop they are a parse error

### Changed
- Runtime errors report the line and column of the failing expression, e.g. `error: 1:4: expected bool, got 1`

## [0.5.0] - 2026-11-14

### Added
- Functions: `fn name(a, b) { ... }` at the top level; the body sees its parameters and global variables, and its last expression is the result
- Functions are values: `let f = add; f(1, 2)` calls `add`; `print(add)` prints `<fn add>`
- `return value;` and `return;` exit the enclosing function early; `return` outside a function is a parse error
- Recursion deeper than 1000 calls reports `stack overflow: more than 1000 nested calls` instead of crashing

## [0.4.0] - 2026-11-14

### Added
- Boolean literals `true` and `false`
- Comparison operators `==`, `!=`, `<`, `<=`, `>`, `>=`; comparisons cannot be chained
- Logical operators `!`, `&&`, `||`; `&&` and `||` short-circuit
- Blocks `{ ... }`: a block is an expression whose value is its last expression; `let` inside a block is local to it
- `if`/`else` expressions, including `else if` chains; `if` without `else` evaluates to `()`
- Assignment `x = value;` updates an existing variable in the nearest enclosing scope
- `while` loops: `while cond { ... }` repeats the body while the condition is `true`; the loop evaluates to `()`

### Changed
- Error messages show tokens as written: `unexpected ')'` instead of `unexpected token: RParen`
- Parse errors say what was expected and what was found: `expected ')', found end of input`
- Errors report line and column: `1:4: expected expression, found end of input`

## [0.3.0] - 2026-11-13

### Added
- Variables: `let x = 1 + 2;` binds a name, `x` reads it
- A program is a sequence of statements optionally followed by an expression, whose value is printed
- Shadowing: `let x = x + 1;` sees the previous `x`
- The REPL keeps variables between lines
- Error for undefined variables
- Expression statements: `expr;` evaluates and discards the value
- Function calls: `f(a, b)`
- Built-in `print(x)` writes a value followed by a newline
- Unit value `()` returned by `print`

## [0.2.0] - 2026-11-12

### Added
- Interactive REPL: run `rock` without arguments
- `rock run <file>` evaluates an expression from a file
- Exit codes: 0 on success, 1 on errors, 2 on invalid usage
- Unary minus: `-5`, `-(1 + 2)`, `2 * -3`
- Integer literal `-9223372036854775808` (`i64::MIN`)

## [0.1.0] - 2026-11-12

### Added
- Lexer for integer literals, `+ - * /` and parentheses
- Recursive descent parser with operator precedence and left associativity
- Tree-walking interpreter with division-by-zero and overflow errors
