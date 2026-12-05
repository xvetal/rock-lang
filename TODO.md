# TODO

## Lexer
- [ ] Block comments `/* … */`

## Parser
- [ ] Switch to a Pratt parser when more precedence levels appear
- [ ] A trailing comma in lists: calls, arrays, parameters, struct fields, struct literals and enum variants

## Ranges
- [ ] Ranges as values, such as `let r = 0..n;`, with their own type, printing and slicing with `s[r]`
- [ ] Inclusive ranges `a..=b`

## Strings
- [ ] Iterating over the characters of a string, once there is a `char` type

## Arrays
- [ ] The index together with the element, as in `for (i, x) in enumerate(a)`, once there are tuples
- [ ] `pop`, once there is `Option` to return from an empty array

## Structs
- [ ] Field shorthand `Point { x, y }` and update syntax `Point { x: 1, ..p }`
- [ ] Nested `fn` and `struct` declarations, visible in their whole block

## Enums
- [ ] `while let`, and a warning for an `if let` pattern that matches every value
- [ ] Ranges in patterns, such as `1..=5`, and naming a matched value, as in `c @ Shape::Circle(_)`
- [ ] Variants with named fields, such as `Rect { w: int, h: int }`
- [ ] Generic `Option<T>` and `Result<T, E>`

## Methods
- [ ] `Self` in `impl` blocks as another name for the type
- [ ] Calling a function in a field, `p.f(1)`, and calling any expression, such as `fs[0](1)`

## References
- [ ] Borrowing a value that is not in a variable, such as `&f()`, or `f().len2()` where `len2` takes `&self`
- [ ] Copying a reference into another variable, `let s = r;`, pointing a variable at another place, `r = &mut b;`, and borrowing through a reference, `&mut *r`
- [ ] A borrow that ends in the middle of a statement, so that `if c { r.push(1); } else { a.push(2); }` is allowed
- [ ] Returning references and keeping them in structs
