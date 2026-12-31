---
name: all-roads-lead-to-rome
description: "If we implement the request as-is, the result will be ugly. Step back and rethink."
---

My request or current plan mixes *what I want* with *one way to build it*. When that approach fights the codebase, building it as-is turns out ugly and bolted-on.

Step back and separate the two. I care about the *observable outcome*. My exact wording, existing policies, and edge cases can all loosen if that unlocks a much simpler design.

Reach that outcome with simple pieces that already fit the codebase. Say I want a popup for typing numbers. Nesting a text input inside a popup tangles focus and events. Catching keys directly and drawing a plain text popup gives the same experience with far less code.

Unifying code paths isn't always simpler, either. Two separate, direct paths are cleaner than one shared path full of flags and special cases.

Don't write code yet. Show me where the current plan fights the codebase, and propose the simpler alternative with its trade-offs.
