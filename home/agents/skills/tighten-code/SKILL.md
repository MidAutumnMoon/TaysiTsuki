---
name: tighten-code
description: "The implementation has too many concepts or awkward boundaries. Preserve behavior and refactor for the cleanest fit. Use when reviewing or refactoring code."
---

Let's step back and challenge this implementation in the broader codebase. I'm afraid there might be *too many concepts*, abstractly speaking.

Reading one behavior shouldn't take jumping back and forth across files, holding parallel flows in my head, or keeping derived state in sync. When callers have to pair steps together, coordinate another unit's internals, or handle half-baked state, the split is in the wrong place.

Think of *Semantic Inlining* and *Semantic Compression*. Look at the whole feature alongside surrounding code: if we were starting fresh, would this logic live here with these boundaries? I'm expecting less codes.

Preserve behavior. Current structures are all negotiable. Refactor toward the cleanest, simplest, tightest implementation.

When reviewing, the default scope is the current changeset unless stated otherwise. But the scope of the refactoring MAY grows beyond the reviewed parts and touches other codes, if that results in high quality codes overall.
