# TODO

## Lexer
- [ ] Block comments `/* … */`

## Parser
- [ ] Switch to a Pratt parser when more precedence levels appear
- [ ] Assignment as an expression of type `()`, so that a `match` arm can be `Ok(n) => total += n,` and a branch can be `if c { x = 1 } else { x = 2 }`
- [ ] A trailing comma in lists: calls, arrays, parameters, struct fields, struct literals and enum variants

## Ranges
- [ ] Ranges as values, such as `let r = 0..n;`, with their own type, printing and slicing with `s[r]`

## Strings
- [ ] Iterating over the characters of a string, once there is a `char` type

## Arrays
- [ ] The index together with the element, as in `for (i, x) in enumerate(a)`, once there are tuples

## Structs
- [ ] Field shorthand `Point { x, y }` and update syntax `Point { x: 1, ..p }`
- [ ] Nested `fn` and `struct` declarations, visible in their whole block

## Enums
- [ ] A warning for an `if let` or `while let` pattern that matches every value
- [ ] Naming a matched value, as in `c @ Shape::Circle(_)`
- [ ] Variants with named fields, such as `Rect { w: int, h: int }`
- [ ] `match`, `if let` and `while let` on a reference, as in `match self` in a method with `&self`, matching the value it points to without `*`

## Generics
- [ ] Passing a generic function as a value, as in `map(a, Option::Some)`, with its type arguments taken from where it goes
- [ ] Bounds on type parameters, such as `T: Eq`, so that values of `T` can be compared

## Methods
- [ ] `Self` in `impl` blocks as another name for the type
- [ ] Calling a function in a field, `p.f(1)`, and calling any expression, such as `fs[0](1)`

## References
- [ ] Borrowing a value that is not in a variable, such as `&f()`, or `f().len2()` where `len2` takes `&self`
- [ ] Copying a reference into another variable, `let s = r;`, pointing a variable at another place, `r = &mut b;`, and borrowing through a reference, `&mut *r`
- [ ] A borrow that ends in the middle of a statement, so that `if c { r.push(1); } else { a.push(2); }` is allowed
- [ ] Returning references and keeping them in structs
