---
name: too-many-boundaries
description: "Too many types, wrappers, or module splits getting in the way of data flow. Audit which boundaries earn their keep and which ones can go."
---

As code grows commit by commit, new changes tend to *cope* with existing files, types, and plumbing. Up close, every piece of glue looks needed. One struct carries data across a module boundary. Another wrapper stack keeps a worker thread or test setup happy. If you check them one by one inside the current layout, almost all of them pass.

So don't judge current boundaries from the inside. Set aside today's file layout, wrapper types, and internal plumbing. Trace what actually has to happen to the data from input to observable outcome.

From that raw flow, draw only the boundaries the problem really needs. Good boundaries enforce invariants, tie lifetimes together, or separate distinct layers with one-way dependencies. Avoid dumping unrelated jobs into one god file. If a simpler internal mechanism or test setup gives the same observable outcome, fix the root and drop its wrappers.

Now compare today's modules and types against that clean shape. Show me what earns its keep, what only copes with awkward splits or heavy plumbing, and how the boundaries should move. Audit only. Start from the current changeset and neighboring modules unless I point elsewhere.
