---
name: untangle
description: "Check a module or crate for twisted logic, reversed dependencies, duplicate paths, or hollow abstractions. Research and propose how to simplify it."
---

Help me check the target code. Are there twisted, awkward, or reversed dependencies and logics? If there are, I'd imagine they can be rewritten to simplify the code. I'm expecting way less codes to archive the same behavior.

Trace what concretely happens to the data (*Semantic Inlining*): look for hollow wrappers, separate paths doing the same job, or one concept split across places. Check whether modules form a clean DAG, or bounce control flow back and forth across layers.

Preserve behavior. Current boundaries and types are negotiable, while parts that already earn their keep can stay. Avoid collapsing distinct layers into a god module.

Research and report only. Show me the concrete tangles and how reshaping them simplifies the code.
