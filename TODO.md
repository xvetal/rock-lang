# TODO

## Parser
- [ ] Switch to a Pratt parser when more precedence levels appear

## References
- [ ] Copying a reference into another variable, `let s = r;`, pointing a variable at another place, `r = &mut b;`, and borrowing through a reference, `&mut *r`
- [ ] A borrow that ends in the middle of a statement, so that `if c { r.push(1); } else { a.push(2); }` is allowed
- [ ] Returning references and keeping them in structs
