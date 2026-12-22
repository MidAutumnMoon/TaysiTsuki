---
name: taysitsuki-convention
description: Conventions used across TaysiTsuki. Use when working on the monorepo itself.
---

## Flake wiring

- `lib` is nixpkgs lib extended with `tsukilib`, providing `brewNixpkgs` and `brewOS`.
- `packages/` is the overlay adding the `tsuki` package set; `flake.nix` exposes it as `overlays.nuclage = import ./packages { inherit lib flakes; }`.
- `pkgsBrew = lib.brewNixpkgs nixpkgs { config; overlays = [ self.overlays.nuclage ]; }` applies that overlay to nixpkgs for each system; `packages = self.pkgsBrew lib.id` exposes the result as `.#packages.<system>`.
- `nixosConfigurations.<host>` is built by `lib.brewOS` from the same `pkgsBrew` plus shared and machine modules, so every host sees `tsuki.<name>`.

## Nix Packaging

### Conventions

- One package per directory: `packages/<name>/package.nix`, exposed as `tsuki.<name>`. Load private siblings via `callPackage ./foo.nix` inside `package.nix`.
- `packages/default.nix` reads `packages/pins.json` and auto-injects `pin` into matching packages (dotted keys for nested `.nix` files, e.g. `rust.rust-analyzer`).
- Format: 4-space indent, aligned `=`, `|>`/`<|`, `drvSelf:` self-reference, `/*sh*/` before phase strings.

### Registering in `nix-herder`

Add a function in the matching section of `rust/nix-herder/src/packages/catalog.rs` and call it from `registry()`:

```rust
fn example(registry: &mut Registry) {
    registry.build("tsuki.example", BuildCost::Medium);
    registry.update("example", |update| {
        // fetch upstream (github::*) -> early-return if current (update.check_*)
        // prefetch pin (update.pin_*) -> optional FOD hash (update.resolve_fixed_output_hash)
        // return update.write_pin(...)
    });
}
```

- Non-GitHub updaters live in sibling modules (`cachyos.rs`, `firefox.rs`).
- Populate `packages/pins.json` via `nix run .#tsuki.nix-herder -- update <name>` (for FOD packages, add a stub entry first so `tsuki.<name>` can evaluate).
- Check with `cargo test --manifest-path rust/Cargo.toml -p nix-herder`.

### Patterns

- Rust: ./patterns/rust.md
- Go: ./patterns/go.md
- Binary from GitHub release: ./patterns/github-release.md

### Gotchas

#### Git visibility

Run any `jj` command or `git add` newly created files before nix flake command.

#### Manual hashes

- Set `cargoHash = "";`, build, then copy the "got:" hash from the error.
- Convert `nix-prefetch-url --unpack` base32 output with `nix hash convert --hash-algo sha256 --to sri` before pasting into `hash`.
