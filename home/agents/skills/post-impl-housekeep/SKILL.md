---
name: post-impl-housekeep
description: "Use after implementation to clean names, style, comments, and docs."
---

Implementation landed; let's polish the net changes before moving on. Load `teamwork`, and abort if any required skill is missing.

Scope is everything changed since the last housekeeping; confirm with me first if that baseline is unclear. Work from the current state against the baseline, consulting commit history only when intent is ambiguous. Preserve behavior, and keep edits to touched code plus reference updates required by renames. If a style rule clashes with established repo conventions, flag the conflict and leave surrounding code alone.

Run these passes in order, accepting each result before feeding it to the next:

| Pass | Teammate       | Focus                               |
| ---- | -------------- | ----------------------------------- |
| 1    | New            | `naming-and-magic-literals`         |
| 2    | New            | `language-style-guide`              |
| 3    | New            | `comments-and-docs`                 |
| 4    | New, read-only | Blind review of the combined result |

The blind reviewer checks the full diff from the baseline: behavior and references intact, earlier passes still holding, silent traps marked, and prose lean (never ask to restore cut narration). If a fix disturbs a later pass, re-run it.
