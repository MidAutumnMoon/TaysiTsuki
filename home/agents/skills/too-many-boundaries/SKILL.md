---
name: too-many-boundaries
description: "Unnecessary types, wrappers, or module splits bred by coping with existing structure. Dissolve current fences to the raw data flow and audit which boundaries earn their keep."
---

When code grows commit by commit, new changes tend to *cope* with whatever files, types, and plumbing already sit there. Up close, every piece of glue looks reasonable: a struct is "needed" to ferry data across a `mod` fence, and a wrapper stack is "needed" so a helper worker or test setup behaves. Auditing pieces one by one inside those walls will acquit almost all of them.

So don't judge the boundaries from inside them. Mentally dissolve today's file splits, wrapper types, and internal plumbing, and trace what concretely has to happen to the data from input to observable outcome.

From that naked flow, draw only the seams the problem itself asks for: real invariants, tied lifetimes, and distinct layers with clean one-way flow, without collapsing unrelated jobs into a god file. Where a simpler internal mechanism or test setup reaches the same observable outcome, cut from the root instead of keeping its wrapper stack alive.

Now hold today's modules and types up against that shape: what genuinely earns its keep, what only exists to cross arbitrary fences or babysit plumbing, and how should the seams move? Audit only, starting from the current changeset and neighboring modules unless I point elsewhere.
