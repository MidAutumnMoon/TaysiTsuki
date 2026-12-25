---
name: comments-and-docs
description: "Trim noisy comments and distill surviving ones to facts the code cannot show."
---

Lean toward cutting. Quiet code is healthy; never pad a clean file or invent warnings just to have comments.

Delete anything a reader already gets from the code, signature, attributes, or language rules, including `///` blocks that replay a function's body. If a comment only patches over a weak name, loose type, or missing assertion, point that out.

Keep only facts that live outside the local code: cross-file contracts, external quirks, non-obvious math or layout, caller obligations on public APIs, and design trade-offs in `docs/`. State the missing fact on its own:

```rust
// Mouthful: Buffers one page and commits it to its slot when the reader flushes after CRC passes.
// Focused:  Reader flushes once per member, after CRC passes.
```

Touch comments and docs only, and flag any spot where prose contradicts code. Default scope is the current changeset.
