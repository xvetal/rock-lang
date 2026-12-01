# TODO

## Lexer
- [ ] Block comments `/* … */`

## Parser
- [ ] Switch to a Pratt parser when more precedence levels appear
- [ ] A trailing comma in lists: calls, arrays, parameters, struct fields and struct literals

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

## Methods
- [ ] `Self` in `impl` blocks as another name for the type
- [ ] Calling a function in a field, `p.f(1)`, and calling any expression, such as `fs[0](1)`

## References
- [ ] `&mut self` in methods, so that `p.grow()` changes `p`
- [ ] Shared references `&T`, and no other reference to a place while a `&mut` to it is passed
- [ ] References in local variables, such as `let r = &mut a;`
- [ ] Returning references and keeping them in structs
