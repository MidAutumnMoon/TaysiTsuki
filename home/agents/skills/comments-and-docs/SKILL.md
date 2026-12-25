---
name: comments-and-docs
description: "Review and balance comments and docs. Use when cleaning up noisy prose or checking that key invariants and design choices aren't lost."
---

Let's check the comments and docs here. Agents tend to swing between two bad extremes: narrating every obvious line, or leaving the code completely mute.

Code carries *what happens* and everything the compiler can check. Prose is for knowledge that disappears once compiled: cross-file invariants, ordering or resource assumptions, non-obvious math or layout, and why a tempting simpler design fails.

Judge every spot from a cold reader's eyes: a maintainer returning months later to edit internals, or an external caller seeing only a public signature. Cut anything the code in front of them already shows, and flag comments that a sharper name, type, or assertion would make obsolete. Where a real trap or design choice was left silent, write it down plainly at that spot, or in `docs/` when it spans the architecture.

This is what "balance" means. Avoid being too close to either of the two extremes mentioned before.

Touch comments and docs only, and flag any place where prose and code disagree. Default scope is the current changeset unless stated otherwise.
