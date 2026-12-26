---
name: too-many-types
description: "Too many types and indirections in the way of data flow. Audit which types earn their keep and cut wrapper stacks from the root."
disable-model-invocation: true
---

The amount of structs, aliases, and helper types here tastes off. Every new type adds a name to track and another hop in the data flow, so a type has to pull real weight to justify existing.

Put the types around this changeset on trial: which ones genuinely earn their keep, and which ones are hollow or actively complicating the core data flow?

When a cluster of types seems forced, look at what is forcing it. Often a stack of wrappers only exists to babysit an overbuilt internal mechanism or a test setup. As long as the observable outcome holds, internal mechanics and ownership can be reshaped to make the whole stack obsolete from the root.

Audit only.
