# nix-herder

CLI for maintaining `TaysiTsuki` package pins (`packages/pins.json`) and planning CI build batches.

Run from anywhere inside the repo (walks up from cwd for `.git` or `.jj`):

```sh
nix run .#tsuki.nix-herder -- <command>
```

## Commands

### `check [TARGETS...]`

Compares tracked packages against upstream without modifying files. Omit `TARGETS` to check all registered updaters.

- Output: `<name>: up to date (<version>)` or `<name>: stale (<current> -> <latest>)`
- Exit codes: `0` when all checked packages are current, `3` when any is stale

```sh
nix run .#tsuki.nix-herder -- check
nix run .#tsuki.nix-herder -- check pi-powerline-footer pi-subagents-lite
```

### `update [--force] [TARGETS...]`

Resolves upstream versions, prefetches hashes, and writes `packages/pins.json` atomically (all-or-nothing: any failure aborts before writing). Prints a Markdown summary for changed packages.

- `--force`: recompute pins even when the upstream version matches the current pin
- Omit `TARGETS` to update all registered updaters

```sh
nix run .#tsuki.nix-herder -- update pi-powerline-footer
nix run .#tsuki.nix-herder -- update --force pi-powerline-footer
```

### `list`

Lists registered packages and CI-only builds without modifying files.

```sh
nix run .#tsuki.nix-herder -- list
```

### `ci plan [OPTIONS]`

Evaluates all registered CI build targets, probes binary caches (`https://nuirrce.cachix.org`, then `https://cache.nixos.org`, 16 concurrent `HEAD` requests on `<store-hash>.narinfo`), and LPT-packs uncached targets into parallel batches.

| Option | Default | Description |
|---|---|---|
| `--system SYSTEM` | `x86_64-linux` | Target Nix system triple |
| `--max-batches COUNT` | `4` | Maximum parallel CI batch jobs |
| `--overhead-seconds SECONDS` | `120` | Estimated per-runner setup overhead |
| `--min-batch-seconds SECONDS` | `300` | Minimum target batch duration |

- stdout: JSON `{ "hasBatches": bool, "batches": [{ "name": string, "targets": [string] }], "hostnames": [string] }`
- stderr: human-readable cache/batch summary

## Environment

- `GITHUB_TOKEN`: optional; sent as `Authorization: Bearer <token>` on GitHub API requests.

## Behavior Notes

- Runs up to 16 worker threads, capped at 2 concurrent `nix` subprocess calls.
- Updaters and CI build targets are registered in `src/packages/catalog.rs` (custom updaters in `src/packages/cachyos.rs` and `src/packages/firefox.rs`).
- `cargo test --manifest-path rust/Cargo.toml -p nix-herder` includes `registry_covers_pins_json`, ensuring every key in `packages/pins.json` has both an updater and a matching `tsuki.<key>` CI build.
- For fixed-output hash packages (e.g. `cargoHash`, `npmDepsHash`, `vendorHash`), create a stub pin or register the updater so `tsuki.<name>` evaluates before running `update`.
