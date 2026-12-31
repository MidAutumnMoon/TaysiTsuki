---
name: too-many-tests
description: "There might be too many tests. Use when trying to simplify redundent tests and make the implementation robust from the fundamental."
---

Hmm, the landed implementation might have added too many useless tests. Review the added/touched tests, cut or rewrite useless tests. The mindset is to improve the implementation, making the tests obsolete from the root.

The scope defaults to new and touched tests in current changeset.

For Rust, Lean and other modern languages, take advantage of language features, standard libraries/batteries and the compilers. Eliminate useless tests from the fundamental layers.
