---
name: tighten-code
description: "The implementation has too many concepts or awkward boundaries. Preserve behavior and refactor into a smaller, cleaner fit."
---

This implementation carries too many concepts for what it actually does. Looking at the feature alongside surrounding code, if we were starting fresh, would this logic live here with these boundaries?

Think *Semantic Inlining* and *Semantic Compression*. One behavior should read straight through; if callers have to stitch steps together or handle half-baked state, the split is in the wrong place.

Preserve behavior; current structures are all negotiable, and I expect less code. Start from the current changeset, pulling in surrounding code wherever redrawing a boundary makes the whole fit cleaner.
