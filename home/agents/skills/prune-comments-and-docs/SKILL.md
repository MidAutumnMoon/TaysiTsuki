---
name: prune-comments-and-docs
description: "Prune and tighten code comments, doc comments, lint reasons, and prose docs. Use when asked to delete, review, or clean up comments and documentation."
---

There are probably way too many comments and bloated docs here. Lean hard toward deleting.

I want the code to speak for itself. Assume readers know the language and libraries, and for private code and tests, assume they read the body too. Delete step-by-step narration, edit history, out-of-place notes about code elsewhere, and comments repeating what names, types, or assertions already show. Watch out for trivial "why" comments whose reason already follows from the code. Module essays (`//!`) go too unless a genuine module-wide invariant needs a line or two.

Keep a comment only when it warns about a real trap, hidden invariant, or ordering and ownership constraint that reading the code won't tell me, placed once right where it matters.

For public APIs, external callers don't read the body, so state what the caller needs to know and guarantee, without leaking internal mechanics. For prose documents (`README`, design notes), keep them as high-level pointers to the general direction and current rules; cut operation monologues, changelogs, and prose that narrates the code. Leave documents meant to record history, decisions, or plans alone.

Be careful with a few delicate spots: keep `// SAFETY:`, lint `reason`s, doctests, licenses, and tool directives valid, trimmed down to the real invariant or trade-off. If a comment disagrees with the code and you aren't sure what was intended, leave it alone and flag it so we don't hide a bug. Suggest a clearer name, type, or assertion when that would make a surviving comment obsolete.

Whatever prose survives should read straight and plain. Cut filler, metaphors, and self-praise, and rewrite negative patterns like `"X, not Y"` or `"X instead of Y"` directly.

Touch non-code text only, run doc/doctest checks if available, and keep your report brief. The default scope is the current changeset unless stated otherwise.

## Examples

### Module essay -> single invariant

```rust
// Before
//! Decode worker: the app's demand service over a store of previews.
//!
//! Wants are served first, from the store when the plan already warmed them
//! and otherwise by decoding on the spot. The plan only fills the store.
//!
//! Nothing decoded survives here: the preview store is the only cache.

// After
//! Decoded artifacts live only in the preview store.
```

### Step narration vs non-obvious trap

```rust
// Before
pub fn sync(&mut self) -> Result<()> {
    // Fetch the remote manifest and compare with local state.
    let diff = self.local.diff(&self.fetch_manifest()?);
    // Apply even an empty diff because `apply` refreshes the lock file.
    self.apply(diff)
}

// After
pub fn sync(&mut self) -> Result<()> {
    let diff = self.local.diff(&self.fetch_manifest()?);
    // Apply even an empty diff because `apply` refreshes the lock file.
    self.apply(diff)
}
```

### Trivial "why" inferable from the body

```rust
// Before
/// Uses the shared parser so validation stays consistent.
fn validate(input: &str) -> Result<()> {
    parse(input).map(|_| ())
}

// After
fn validate(input: &str) -> Result<()> {
    parse(input).map(|_| ())
}
```

### Public API contract without internal mechanics

```rust
// Before
/// Replaces the active configuration.
/// Each request holds a reference to the configuration it started with.
/// Replacing leaves those references unchanged; new requests use the replacement.
pub fn reload(&self, config: Config) { ... }

// After
/// New requests use `config`; in-flight requests keep their configuration.
pub fn reload(&self, config: Config) { ... }
```

### Displaced lifetime note + language mechanics tutorial

```rust
// Before
/// Rendering resources. The window owns the GL context, so it drops last.
struct Gl {
    pages: PageTextures,
    egui: egui_glow::EguiGlow,
    window: Window,
}

impl Drop for Gl {
    fn drop(&mut self) {
        // Drop body runs before fields drop, while the GL context is alive.
        self.egui.destroy();
    }
}

// After
struct Gl {
    pages: PageTextures,
    egui: egui_glow::EguiGlow,
    // Must drop last: owns the GL context used by the fields above.
    window: Window,
}

impl Drop for Gl {
    fn drop(&mut self) {
        self.egui.destroy();
    }
}
```

### Out-of-place lore about code elsewhere

```rust
// Before
// Per-draw constants are folded CPU-side; output is premultiplied.
const FRAGMENT_SHADER_SOURCE: &str = "... * alpha, alpha ...";

// After
const FRAGMENT_SHADER_SOURCE: &str = "... * alpha, alpha ...";
```

### Trimming a `SAFETY` comment to the invariant owner

```rust
// Before
// SAFETY: Caller ensures the GL context is current on the render thread,
// `shader` was just created on it, and this frees the temporary handle.
unsafe { gl.delete_shader(shader); }

// After
// SAFETY: Context is current (`Window`).
unsafe { gl.delete_shader(shader); }
```

### Mismatch between comment and code

```rust
/// Blocks until the worker has stopped.
pub fn shutdown(&self) {
    self.stop.store(true, Ordering::Release);
}
```

Leave the comment untouched and report: `` `shutdown` promises to wait for the worker, while the body only stores a flag. ``

### Prose doc narrating code and edit history

```markdown
<!-- Before -->
## Config Loading
Previously config used `config.ini`. After the refactor, `ConfigLoader::load`
reads `~/.config/app/config.toml`, parses it with `toml::from_str`, validates
fields via `Config::validate()`, and falls back to `Default::default()`.

<!-- After -->
## Configuration
Reads `~/.config/app/config.toml` when present; missing files use built-in defaults.
```
