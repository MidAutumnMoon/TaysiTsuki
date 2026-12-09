# lny

Manage declarative symlinks from a JSON blueprint and a persisted state file.

## Usage

```
Usage: lny [-n=PATH] [-s=PATH] [--dry-run] [--validate]

Available options:
    -n, --new-blueprint=PATH  Blueprint for symlinks to be created
    -s, --state=PATH          State file recording the last applied blueprint, superseded on success
        --dry-run             Validate and print the plan without applying it
        --validate            Validate blueprint syntax and path topology without touching the filesystem
    -h, --help                Prints help information
    -V, --version             Prints version information
```

- No `--new-blueprint`: warn `"nothing to do"` and exit 0. A lone `--state` never touches the state file.
- `--validate`: validate `--new-blueprint` (JSON schema, absolute paths without `..`, non-overlapping destinations) and exit without reading `--state` or inspecting target paths.
- `--new-blueprint` alone: ensure every declared link against an empty old generation.
- `--new-blueprint` + `--state`: stateful apply. Links present in the state file and absent from the new blueprint are removed; remaining diffs drive `replace`, `collapse`, and `expand` steps.
- `--dry-run`: validate both blueprint and state file, check filesystem feasibility, log the plan, and exit without mutating anything.

## Blueprint Shape

```json
{
  "version": 1,
  "symlinks": [
    { "src": "/abs/src", "dst": "/abs/dst" }
  ]
}
```

1. Current `version` is `1`.
2. Both `src` and `dst` must be absolute paths without `..` components, and `src != dst`.
3. Destinations must not overlap: each `dst` is unique and cannot be an ancestor of another `dst`.
