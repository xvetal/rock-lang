# Rock

A toy programming language written in Rust, built for learning.

## Status

Version 0.41.0: programs are statically typed and type-checked before they run, then executed on a bytecode virtual machine; all syntax and type errors are reported at once, together with warnings for unused variables, unneeded `mut`, unreachable `match` arms, `if let`, `while let` or `let else` patterns that match every value, a `Result` that nothing uses and a `use` that its file does not need.

- Integer, float, boolean and string literals, `+ - * / %`, unary minus, parentheses
- Ints in hexadecimal, octal and binary, such as `0xff`, `0o755` and `0b1010`, floats with a power of 10, such as `1.5e3` and `1e-3`, and `_` between the digits of any number, as in `1_000_000`
- Operators on the bits of ints: `a & b`, `a | b`, `a ^ b`, `~a`, which flips every bit, `a << n`, which loses the bits that do not fit, and `a >> n`, which keeps the sign, with an `n` from 0 to 63; they bind tighter than comparisons, as in `mode & WRITE != 0`, and looser than `+`
- Floats of 64 bits such as `1.5`, which do not mix with ints in arithmetic; they are never NaN or infinite, since an operation that would give that stops the program, so floats can be sorted and be map keys
- Strings with the escapes `\n`, `\t`, `\r`, `\0`, `\\`, `\"`, `\{` and `\u{1f600}`, which is a character by its code in base 16, strings between backticks such as `` `{"a": "\n"}` ``, which can take several lines and where every character is itself, interpolation such as `"{k}={v}, {m.len()} keys"`, which writes each value in braces as `print` does, or by the format after `:`, as in `{x:.2}` with 2 digits after the dot of a float, `{s:8}` with at least 8 characters, where spaces go before a number and after another value, `{x:8.2}` with both, `{n:<8}` and `{s:>8}` with the value on the left and on the right, `{n:02}` with zeros before a number, `{x:e}` with a power of 10, as in `6.022e23`, and `{x:.2e}` with 2 digits after its dot, and `{n:x}`, `{n:X}`, `{n:o}` and `{n:b}` with an int in base 16, 8 or 2, also after a width, as in `{n:08b}`, where a negative one has a `-`, as in `-ff`, and `0x` goes into the text, as in `0x{n:x}`; concatenation with `+`, and comparison by character codes
- Comparisons `== != < <= > >=` and logical `! && ||` with short-circuit; `<` orders numbers, strings, `false` before `true`, arrays, tuples and structs by their first elements or fields that differ, and enums by the order of their variants
- Operator precedence and left associativity
- Variables with `let`, immutable unless declared with `let mut`, with an optional type such as `let a: [int] = [1];`, including shadowing, assignment `x = value` and compound assignment `x += v`, which are expressions of type `()`, as in `Ok(n) => total += n,` (also `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`)
- Constants such as `const WIDTH: int = 80;`, declared outside of blocks with their types, which functions see too, also before the declaration; the value can have literals, operators, arrays, maps, tuples, structs, variants of enums and other constants, but no calls of functions, and is found once, before the program starts; nothing changes a constant, while `let mut a = DAYS;` makes a copy that can change, and no variable can have its name, so in a pattern the name of an int, bool, char or str stands for its value, as in `WIDTH => "end"`, `Some(QUIT) => ...` and `0..WIDTH => "inside"`; whether a `match` covers every value is told without the values of constants, so it needs other arms for that, such as `_`
- Line comments `// ...` and block comments `/* ... */`, which can nest
- Blocks with lexical scope; `if`/`else` and blocks are expressions
- `while` loops, `for i in a..b`, `for i in a..=b` and `for i in r` with a range `r` loops over integers, `for x in a` loops over arrays, `for c in s` over the characters of a string and `for (k, v) in m` over the keys and values of a map, with `break` and `continue`; `loop` repeats its body until `break`, which can give it a value, as in `let n = loop { if let Some(n) = s.to_int() { break n; } s.push('0'); };`, and a `loop` without `break` fits where any type is expected, as code after it never runs
- Functions with `fn` and `return`, including recursion; parameters and return values have types, e.g. `fn add(a: int, b: int) -> int`; parameters can be `mut`; functions are values, and so are closures such as `|x: int| x + n` and `|x: int| -> int { x + n }`, whose parameter types can be left out where the type of the closure is known, as for an argument, a `let` with a declared type or the value that a function returns, as in `map(a, |x| x * 2)`, or where a variable that holds the closure is first used, as in `let f = |x| x + 1; f(2)`, and which copy the variables they use, such as `n`, when they are made; a closure that changes its copies keeps them between calls and has a type such as `fn mut() -> int`, so it is called through a `mut` variable; any expression that gives a function can be called, as in `fs[0](1)`, `make()(2)` or `(p.f)(3)` for a field; functions can be called before their declaration, and see only their parameters and locals
- Arrays such as `[1, 2, 3]` with indexing `a[i]`, which stops the program if there is no such index, `a.get(i)`, which returns `Some` of the element or `None`, assignment `a[i] = v`, appending with `a.push(v)` and removing the last element with `a.pop()`; the built-in `map(a, f)` and `filter(a, keep)` make new arrays, as in `filter(a, |x| x > 0)`; arrays are values, so a change never reaches a copy
- Maps such as `["a": 1, "b": 2]` of type `Map<str, int>`, with `[:]` for an empty one, whose keys are kept in order, so a map loops and prints from the least key up; `m[k]` reads the value of a key and stops the program if there is none, `m[k] = v` adds a key or gives it another value, while `m[k] += 1`, `m[k].push(x)` and `&mut m[k]` need the key to be there, as in `if count.contains(w) { count[w] += 1; } else { count[w] = 1; }`, `m.get(k)` returns `Some` of the value or `None`, `m.insert(k, v)` adds a key or gives it another value and returns the old one, `m.remove(k)` takes a key out and returns its value, and `m.len()`, `m.contains(k)`, `m.keys()` and `m.values()` read the map; keys are values that `<` orders, maps compare with `==`, and a map is a value, so a change never reaches a copy
- Structs such as `struct Point { x: int, y: int }` with literals `Point { x: 1, y: 2 }`, `Point { x, y }` for `Point { x: x, y: y }` and `Point { x: 1, ..p }` with the other fields from `p`, field access `p.x`, assignment `p.x = v`, patterns such as `let Point { x, y } = p;` and `Point { x: 0, .. } => ...`, comparison with `==` and `<` and printing
- Enums such as `enum Shape { Circle(int), Rect(int, int), Empty }` with values `Shape::Circle(2)` and `Shape::Empty`, comparison with `==` and `<`, printing as `Circle(2)` and methods in `impl Shape`; a variant with fields is also a function, so `let f = Shape::Circle;` has the type `fn(int) -> Shape`; a variant can name its fields, as `Rect { w: int, h: int }`, and is then written like a struct: `Shape::Rect { w: 1, h: 2 }`, `Shape::Rect { w, .. } => w`
- `match` with arms such as `Shape::Rect(w, _) => w`, `0 => "zero"`, `true => 1`, `1..=9 => "digit"`, `'a'..='z' => "letter"` and `other => 2`, tried in order; patterns nest, as in `Opt::Some(Shape::Circle(0))`, `|` joins alternatives, as in `0 | 1 => "small"`, `name @` binds what a pattern matches, as in `d @ 0..=9 => d`, and a guard adds a condition, as in `n if n > 0 => n`; a `match` must cover every value, and an arm or alternative that can never match gets a warning; `if let Shape::Circle(r) = s { r } else { 0 }` tests a single pattern, and `while let` repeats while the value matches; `&&` joins such tests with each other and with conditions, as in `if ready && let Some(n) = x && n > 3 { n } else { 0 }`, where each part sees the variables of those before it and `else` runs if any of them fails, while `||` there needs parentheses; `let` and `for` take any pattern that matches every value, as `let Wrap::Only(x) = w;`, and `let` with `else` takes any other too, as in `let Some(n) = s.to_int() else { return Err("bad number"); };`, where `else` runs if the pattern does not match and must leave with `return`, `break`, `continue` or `panic`
- Methods declared in `impl` blocks, such as `impl Point { fn len2(self) -> int { ... } }`, and called as `p.len2()` or `Point::len2(p)`; a method with `&mut self`, such as `fn grow(&mut self)`, changes the value it is called on, so `p.grow()` changes `p`, and a method with `&self` only reads it; functions in `impl` blocks without `self`, such as `fn new(x: int, y: int) -> Point`, called as `Point::new(1, 2)`; inside an `impl` block `Self` names its type, as in `fn new(x: int) -> Self { Self { x: x } }` and `Self::Circle(r) => ...`
- Functions, structs, enums, traits and `impl` blocks declared in a block, as in `fn area(w: int) -> int { fn square(n: int) -> int { n * n } square(w) }`, seen in the whole block, also before the declaration, and hiding those of the same name outside it; such a function does not see the variables around it
- Types from later code: after `let mut a = [];`, `let mut m = [:];`, `let mut x = None;` or `let mut s = Stack { items: [] };` the first code that names the type gives it, as `a.push(1)`, `m["a"] = 1`, `x = Some(1)`, `s.push(1)` or `total(a)` does; until then only `a.len()` and methods that do not need the type work, so `let mut a = []; for x in a { ... }` is an error, as is a variable that never gets its type, and both need one such as `let mut a: [int] = [];`; in the REPL the type has to come on the same line
- Generics: structs, enums and functions with type parameters, such as `enum Either<A, B> { Left(A), Right(B) }`, `struct Pair<A, B> { a: A, b: B }` and `fn or<T>(o: Option<T>, d: T) -> T`, and methods in `impl<T> Stack<T>`; a generic function or variant can be a value where its type is known, as in `map(a, Some)`; a bound `T: Eq` lets the values of `T` be compared with `==`, and `T: Ord` also with `<`; bounds go on functions, `impl` blocks, structs and enums, as in `struct Index<K: Ord, V> { m: Map<K, V> }`, and every type argument must satisfy them, so `Index<fn(), int>` is an error and an `impl` repeats them, as in `impl<K: Ord, V> Index<K, V>`; type arguments come from the values, so `Some(1)` is an `Option<int>`
- Traits such as `trait Shape { fn area(&self) -> int; }`, implemented for a struct or an enum with `impl Shape for Rect { ... }` or `impl<T: Shape> Shape for Stack<T>`, which has the methods of the trait and no others; a method with a body in the trait, as `fn describe(&self) -> str { "area " + self.area().to_str() }`, can be left out of an `impl`, and its body calls only methods of the trait on `self`; `trait Shape: Ord + Show` can be implemented only for types that satisfy these bounds, so its bodies also compare `self` and call the methods of `Show`, as does a function with `T: Shape`; a trait can also be implemented for `int`, `float`, `bool`, `char`, `str`, `Range`, arrays and maps, as in `impl Show for int` and `impl<T: Show> Show for [T]`, once for all arrays and once for all maps, so that `5.show()` and `[1, 2].show()` work, but its methods cannot have the names of those that the type already has, such as `len` of `str`; a bound `T: Shape` lets a function call `x.area()` on a value of `T`, `T: Shape + Ord` joins bounds, and `Self` in a trait stands for the type that implements it, as in `fn best(self, other: Self) -> Self;`; every method of a trait takes `self`, and a trait is not a type, so an array of different shapes needs an enum
- Programs of several files: `use geo;` at the start of a file gives it what `geo.rk` in the same folder declares with `pub`, as in `pub fn area(a: int) -> int`, `pub const WIDTH: int = 80;`, `pub struct`, `pub enum` and `pub trait`, by names such as `geo::area(1)`, `geo::Point`, `geo::Color::Red` and `T: geo::Shape`, and `use geo::Point;` or `use geo::{Point, area};` gives these names without the prefix; `use shapes::circle;` gives the file `shapes/circle.rk` as `circle`, `use shapes::circle::Circle;` a name from it and `use shapes::{circle, square};` two files, with paths from the folder of the file that is run, also inside other folders; `as` gives another name in this file only, as in `use shapes::circle as c;` and `use geo::{Point as P, area};`; fields and methods also need `pub` for other files to use them, as in `pub struct Stack { items: [int], pub name: str }` and `impl Stack { pub fn len(&self) -> int { self.items.len() } }`, so that only its file can read `items` or make a `Stack` without `..s`, and a pattern there skips `items` with `..`, while the methods of traits and the fields of variants are always seen; such a file has only declarations and `use`, it sees only the names that it declares or uses itself, and two files can use each other; methods with `pub` and those of traits work in the whole program without `use`; in the REPL `use` starts a line and also serves the next ones, files are found from the folder where `rock` was started, and each is read only once
- A standard library, whose modules every program can use: `std::math` with `PI`, `E`, `min`, `max` and `clamp` of values that `<` orders, `pow` and `gcd` of ints; `std::list` with `sum` of ints, `min`, `max` and `find`, which return an `Option`, `any`, `all`, `fold` and `zip` of arrays, `position` and `count` of the items that a function accepts, `sort_by` and `group_by`, which gives a map, by the key that a function returns, as in `sort_by(names, |s| s.len())`, `unique`, `flatten` of an array of arrays, and `chunks`, as in `chunks([1, 2, 3], 2)`, which gives `[[1, 2], [3]]`, all of which return new values; `std::text` with `starts_with`, `ends_with`, `find`, which returns `Some` of an index in bytes, `replace` and `repeat` of strings, `words`, `lines`, `split_once`, as in `split_once("k=v", "=")`, which returns `Some` of `("k", "v")`, `trim_start` and `trim_end`, and `pad_start` and `pad_end`, as in `pad_start("7", 3, '0')`, which count characters; `std::random` with `new` and `seeded`, which make a `Random` that gives random numbers; `std::time` with `date`, which gives a `Date` in UTC, and `parse`, which reads one from a string; as in `use std::math;` with `math::max(1, 2)`, or `use std::list::{sum, find};` with `find(a, |x| x > 3)`; an error in the library, as in `math::pow(10, 100)`, is reported where the program calls it
- Tuples such as `(1, "a")` of type `(int, str)` and `(1,)` of type `(int,)`, with items `t.0` and `t.1`, patterns `(0, _) => ...`, `let (a, b) = t;` and `for (i, x) in enumerate(a)`; `mut` before a name in a pattern, as in `let (mut a, b) = t;`, makes its variable mutable; `(a, b) = (b, a);` assigns the parts of a tuple to places that already exist, such as `a[i]`, `p.x` and `_`, which leaves a part out, from left to right after the whole value is found
- Built-in `Option<T>` with `Some(T)` and `None` and `Result<T, E>` with `Ok(T)` and `Err(E)`, which every program can use without declaring them and whose variants need no name of the enum before them, as in `None => Err("no value")`, though `Option::None` works too, so no function or variable can be called `Some`, `None`, `Ok` or `Err`; `e?` in a function or a closure gives the value in `Some` or `Ok` and otherwise returns `None` or the same `Err`, as in `total += parse(w)?;`, so the function must return an `Option`, or a `Result` with the same error type; their methods are `is_some`, `is_none`, `is_ok` and `is_err`, `unwrap()`, which gives the value or stops the program, `expect(s)`, which does so with the message `s`, `unwrap_or(x)`, which gives `x` instead, `map(f)`, `and_then(f)` with an `f` that returns an `Option` or a `Result` itself, `ok_or(e)`, which makes a `Result` of an `Option`, as in `s.to_int().ok_or("bad number")?`, `ok()`, which does the reverse, and `map_err(f)`
- References: `fn inc(c: &mut Counter) { c.n += 1; }` called as `inc(&mut c)` changes `c`, and `fn sum(a: &[int])` called as `sum(&a)` only reads `a`; `let r = &mut a;` keeps a reference in a variable; `*r` reads and `*r = v` writes through a reference, and `r.x`, `r[i]`, `print(r)`, `"{r}"` and `for x in r` need no `*`; a reference can only be passed as an argument, kept in a variable or returned, with `let r = &a;`, `let s = r;`, which borrows `r` as `&mut *r` does, or `r = &mut b;` in a `let mut r`, which points `r` at another place, declared before `r` or in its block; `&` also borrows a value that is not in a variable, as in `sum(&[1, 2])`, `make().len2()` with `&self` and `let r = &make();`, which keeps the value as long as `r`, while `&mut` borrows only variables and their fields and elements; a function such as `fn first(a: &mut [int]) -> &mut int { &mut a[0] }` returns a reference that leads where its reference parameters lead, so `let r = first(&mut a);` borrows `a` as `&mut a` does, and a method with `&mut self` can return `&mut self.x`; `*first(&mut a) = 1;` and `row(&mut g, 0)[1] = 5;` write through such a reference, and `row(&mut g, 0).push(1)` changes what it leads to, while the indexes, the value of `+=` and the arguments after the call cannot use `a` or `g`; one call cannot pass a `&mut` to a place together with another reference to it, and the arguments after it can read the place but not change it, so `f(&mut a, a.len())` is allowed and `f(&mut a, { a.push(1); 0 })` is not; while a variable holds a `&mut` to a place, nothing else uses that place, until no code that can run later mentions the variable, so `if c { r.push(1); } else { a.push(2); }` is allowed when `r` is not used after it
- Structs with references, such as `struct Cursor { items: &mut [int], at: int }` made as `Cursor { items: &mut a, at: 0 }`: such a struct borrows what its references lead to, as a reference does, so it can only be passed as an argument, kept in a variable or returned, `let d = c;` borrows through `c`, and a function returns one only if its references lead where the reference parameters do; `c.items.push(1)`, `c.items[0] = 5`, `*k.n += 1` and `*make(&mut a).items = [5]` change the place behind a `&mut` field without `c` being `mut`, `let r = c.items;` takes the reference out, and `&mut *k.n` borrows again what it leads to; a field gets its reference only when the struct is made, so `c.items = &mut b;` is an error, and such a struct cannot be a field of another struct or of an enum variant, nor be borrowed, so its methods take `self`
- Ranges as values: `let r = 0..n;` and `0..=n` have the type `Range`, print as `0..3`, compare with `==` and have methods `r.len()` and `r.contains(i)`
- Slices `s[a..b]`, `s[a..=b]`, `s[r]` with a range `r`, `s[a..]` and `s[..b]` of strings, by bytes, and of arrays
- The built-in functions `print`, `eprint`, which prints to the error stream, `read_line`, which returns `Some` of the next line of the input without its line break or `None` at its end, as in `while let Some(line) = read_line() { ... }`, `args`, which returns the arguments after the file in `rock run` as `[str]`, `panic`, which stops the program with a message of its own as the error, as in `panic("{n} is odd")`, and fits where any type is expected, as in `None => panic("no value")`, `exit(code)`, which ends the program with an exit code from 0 to 255, prints nothing and fits any type too, `assert(condition)`, which stops the program if the condition is false, and shows both sides of a comparison, as in `assertion failed: 5 == 6`, `read_file(path)`, which returns the text of a file as a `Result<str, str>`, and `write_file(path, s)`, which makes a file or replaces what it has and returns a `Result<(), str>`, `append_file(path, s)`, which makes a file or adds to its end, `list_dir(path)`, which returns the sorted names of the files and folders in a folder, without the path before them, as a `Result<[str], str>`, `make_dir(path)`, which makes a folder and those above it that are missing, `remove_file(path)` and `remove_dir(path)`, which remove a file and an empty folder for good, `rename(from, to)`, which gives a file or a folder a new path and replaces a file that has it, each as a `Result<(), str>`, `exists(path)`, which tells whether there is a file or a folder, and `is_dir(path)`, which tells whether there is a folder, all but the last two with a message such as `cannot read 'a.txt': ...` in `Err` and all with paths from the folder where `rock` was started, as in `let text = read_file("a.txt")?;`, and methods `len`, which returns the length of a string in bytes or of an array, `push`, which adds an element to an array or a `char` to a string, `pop`, which takes the last element out of an array and returns `Some` of it or `None` if the array is empty, `bytes`, which returns the bytes of a string as `[int]`, and `chars`, which returns its characters as `[char]`: `s.len()`, `a.push(v)`, `a.pop()`, `s.bytes()`, `s.chars()`; string methods `s.trim()`, which drops white space at the start and the end, `s.to_upper()` and `s.to_lower()`, which return the string in upper and lower case in any alphabet and can change its length, as `"ß".to_upper()` is `"SS"`, `s.split(sep)`, which returns the parts between separators as `[str]`, `s.contains(t)` and `s.to_int()`, which returns `Some` of the number that the string writes, such as `"-12"`, or `None`, and with a base from 2 to 36, as in `"ff".to_int(16)`, reads its digits and letters of any case, though not a `0x` before them; array methods `a.contains(x)`, `a.join(sep)` of an array of strings, and `a.sort()` from the least value up and `a.reverse()`, which change the array in place; methods of `char` `is_digit` for ASCII digits, `is_alpha`, `is_space`, `to_upper` and `to_lower`, which return a `char` and leave one as it is if its other case takes more than one character, as `'ß'.to_upper()` does, and `to_int`, which returns the code of the character, and `n.to_char()`, which returns `Some` of the character with the code `n` or `None` if there is none; `to_str` of an int, a float, a character or a boolean returns the string that writes it, as in `k + "=" + v.to_str()`; `n.to_float()` returns the float nearest to an int, `x.to_int()` drops the fraction of a float, `x.floor()`, `x.ceil()` and `x.round()`, where a half goes away from zero, return a whole number as a float, `x.abs()` returns the absolute value, also of an int, `x.sqrt()` the square root, `x.pow(y)` a power, as in `2.0.pow(0.5)`, `x.exp()` the power of `E`, and `x.ln()`, `x.log2()` and `x.log10()` logarithms; `sin`, `cos`, `tan`, `asin`, `acos`, `atan` and `y.atan2(x)`, the angle to the point `(x, y)`, are in radians; where there is no result, as in `(-1.0).sqrt()` and `0.0.ln()`, the program stops; a minus applies after a method, so `-2.5.floor()` is `-2.0` and `(-2.5).floor()` is `-3.0`; `s.to_float()` returns `Some` of the number that the string writes, such as `"1.5"`, `"-2"` or `"1.5e3"`, also with `E`, or `None`
- Static types `int`, `float`, `bool`, `str`, `char` of Unicode characters such as `'a'` and `'\n'`, `Range`, `()`, array types such as `[int]`, map types such as `Map<str, int>`, function types such as `fn(int) -> int`, tuple types such as `(int, str)`, struct and enum types such as `Point`, `Shape` and `Option<int>`, and reference types such as `&int` and `&mut int` for parameters, variables and struct fields
- Errors with line and column, and with the name of the file if it is not the one that is run, as in `geo.rk:3:5: division by zero`: parse errors (including nesting deeper than 256 levels) and type errors (mismatched types, undefined names, wrong argument counts, assignment to immutable variables), all reported at once, and runtime errors (division by zero, integer and float overflow, a square root of a negative number, stack overflow, index out of bounds, a missing map key, bad slice bounds)
- Warnings with line and column: unused variables and parameters (names starting with `_` are exempt), `mut` that is never needed, unreachable `match` arms and a `Result` that nothing uses, as in `write_file("a.txt", s);`, where an error would be lost, while `let _ = write_file("a.txt", s);` ignores it on purpose; also names from `use` that their file does not need, unless the module gives methods to types of other files or to built-in ones
- Tests next to the code, as in `test "adds" { assert(add(1, 2) == 3); }` at the top level of a file, which `rock test` runs
- Interactive REPL, running programs from a file, and checking them without running with `rock check`

## Goals

- Learn how lexers, parsers, and interpreters work
- Build a bytecode virtual machine
- Eventually generate native code

## Example

```rock
let mut n = 5;
let mut acc = 1;
while n > 1 {
    acc *= n;
    n -= 1;
}
print(acc); // 120
acc > 100
```

Running it prints `120` from `print`, then `true`, the value of the final expression.

## Usage

Install the `rock` binary from the repository root:

```sh
cargo install --path .
```

Start the interactive REPL (exit with Ctrl+D or `exit(0);`):

```sh
rock
> let x = 1 + 2 * 3;
> x * 2
14
```

Run a program from a file:

```sh
rock run examples/print.rk
```

A program can use other files from its folder, here `geometry.rk` and `geometry/circle.rk`:

```sh
rock run examples/modules.rk
```

The standard library needs no files, as in `use std::math;`:

```sh
rock run examples/std.rk
```

Random numbers come from `std::random`:

```rock
use std::random;

let mut rng = random::new();
print(rng.int(1..=6));
print(rng.float()); // from 0.0 up to 1.0, but never 1.0
print(rng.pick(["a", "b"])); // `None` for an empty array
let mut cards = [1, 2, 3];
rng.shuffle(&mut cards);
```

`random::seeded(42)` gives the same numbers in each run, though they may change in another version of Rock. None of these numbers are fit for passwords and other secrets, as some of them are enough to find the next ones. `new` takes its seed from the built-in function `random_seed()`, which returns another int each time.

The built-in function `now()` returns the seconds from the start of 1970 as an int, and `clock()` the seconds from the start of the program as a float, which never goes back, so it is the one to measure with:

```rock
use std::time;

let start = clock();
print("{clock() - start:.3} s");
let d = time::date(now());
print(d.to_str()); // as in 2026-12-30 14:05:09
print(d.year); // also `month`, `day`, `hour`, `minute` and `second`
```

Dates are in UTC; add the seconds of another time zone first, as in `time::date(now() + 3 * 3600)`.

`parse` reads what `to_str` writes, or a date without the time, and returns `None` for any other text and for a date that does not exist, such as February 30. `to_seconds` is the way back from a date, and a field past its end goes on in the next one:

```rock
let d = time::parse("2026-12-30").unwrap();
print(d.weekday()); // Wednesday
print(d.weekday() >= time::Weekday::Saturday); // false
let later = time::Date { day: d.day + 30, ..d };
print((later.to_seconds() - d.to_seconds()) / 86400); // 30
print(time::date(later.to_seconds()).to_str()); // 2027-01-29 00:00:00
```

The built-in function `sleep(0.5)` waits for that many seconds, and for none if the number is not above zero.

A program reads its input with `read_line`:

```sh
printf '1\n2\nx\n39\n' | rock run examples/sum.rk
```

and the arguments after the file with `args`:

```sh
rock run examples/greet.rk Ann Bob
```

and files with `read_file` and `write_file`:

```sh
rock run examples/number_lines.rk in.txt out.txt
```

and folders with `list_dir` and `is_dir`, where a link to a folder is one too, so a program that goes into every folder never ends if a link leads back:

```sh
rock run examples/files.rk examples
```

A program tells what went wrong with `eprint`, which keeps it out of the output, and with an exit code:

```sh
rock run examples/count.rk a.txt b.txt > sizes.txt
```

A longer program reads JSON, prints it with indents and has tests:

```sh
rock run examples/json.rk a.json users 0 name
rock test examples/json.rk
```

A program makes and removes folders with `make_dir` and `remove_dir`, and removes files with `remove_file`:

```rock
make_dir("out/logs")?; // makes `out` too, and is fine if both are there
write_file("out/logs/a.txt", "started\n")?;
remove_file("out/logs/a.txt")?;
remove_dir("out/logs")?; // only an empty folder
```

`rename` replaces a file that has the new path, so a program can save a file without losing the old one if it stops halfway:

```rock
write_file("config.new", text)?;
rename("config.new", "config.txt")?;
```

A program that must not replace a file checks `exists` first.

`remove_file` of a link removes the link, not what it leads to. A program that empties a folder with all that is inside should not go by `is_dir` alone, as through a link to a folder it would remove files that are elsewhere.

Check a program for errors without running it:

```sh
rock check examples/print.rk
```

or all files in a folder and the folders inside it, where `use` starts from the folder that is named, and an error in a module is shown once, however many files use it:

```sh
rock check examples
```

Write tests next to the functions they are for:

```rock
fn double(n: int) -> int { n * 2 }

test "doubles a number" {
    assert(double(2) == 4);
}

test "doubles a negative number" {
    assert(double(-3) == -5);
}
```

and run them:

```sh
rock test math.rk
ok      doubles a number
FAILED  doubles a negative number
        math.rk:8:5: assertion failed: -6 == -5
1 passed, 1 failed
```

A test fails if anything in it stops it, such as `assert`, `panic` or an index out of bounds, and the others still run. It sees the functions, types and constants of its file, also without `pub`, but not the variables, as `rock test` leaves out the rest of the code. The tests of a module do not run with those of a program that uses it. `rock run` does not run tests, but it reports the errors in them, as `rock check` does. The exit code is 1 if a test fails.

A test that calls `exit` stops with an error such as `exit with code 3`, even if the code is 0.

With `fails` a test passes only if it stops with that error, here without its place:

```rock
test "divides by zero" fails "division by zero" {
    print(1 / 0);
}
```

Run only the tests with some text in the name:

```sh
rock test math.rk negative
```

or those of all files in a folder and the folders inside it, where `use` starts from the folder that is named:

```sh
rock test .
main.rk
ok      total

shapes/square.rk
ok      side

2 passed, 0 failed
```

A module in an inner folder that uses others, as `shapes/square.rk` with `use shapes::circle;`, can be tested only this way, as in `rock test . side`. Files without tests are left out, and `rock check` finds the errors in them.
