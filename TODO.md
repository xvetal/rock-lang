# TODO

## Lexer
- [ ] Block comments `/* … */`

## Parser
- [ ] Switch to a Pratt parser when more precedence levels appear

## Ranges
- [ ] Ranges as values, such as `let r = 0..n;`, with their own type, printing and slicing with `s[r]`

## Strings
- [ ] Iterating over the characters of a string, once there is a `char` type

## Structs
- [ ] Field shorthand `Point { x, y }` and update syntax `Point { x: 1, ..p }`
- [ ] Nested `fn` and `struct` declarations, visible in their whole block

## Enums
- [ ] A warning for an `if let` or `while let` pattern that matches every value
- [ ] Other patterns that match any value in `let` and `for`, such as the variant of an enum that has only one
- [ ] Variants with named fields, such as `Rect { w: int, h: int }`

## Closures
- [ ] Parameter types taken from the return type of a function or from the body, as in `fn adder(n: int) -> fn(int) -> int { |x| x + n }`
- [ ] A closure that changes its own copies of the variables it captures, as a counter does

## Generics
- [ ] Passing a generic function as a value, as in `map(a, Option::Some)`, with its type arguments taken from where it goes

## References
- [ ] Borrowing a value that is not in a variable, such as `&f()`, or `f().len2()` where `len2` takes `&self`
- [ ] Copying a reference into another variable, `let s = r;`, pointing a variable at another place, `r = &mut b;`, and borrowing through a reference, `&mut *r`
- [ ] A borrow that ends in the middle of a statement, so that `if c { r.push(1); } else { a.push(2); }` is allowed
- [ ] Returning references and keeping them in structs
