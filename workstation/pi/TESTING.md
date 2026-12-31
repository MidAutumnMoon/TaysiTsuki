# Testing & Verification Notes (`workstation/pi`)

Repo-specific patterns and non-obvious invariants for testing Pi extensions, configs, and Nix wiring without touching `~/.pi/agent/` or making paid API calls.

## 1. Isolated discovery & startup smoke test

Mirror `lny`'s symlink layout inside a temporary `PI_CODING_AGENT_DIR` rather than passing only `-e` (which bypasses symlinked directory discovery):

- `MAGPIE_API_KEY=dummy pi --offline --no-mcp --list-models <provider>` — verifies `settings.json` / `keybindings.json` parsing, `jiti` extension load, symlink traversal, and `registerProvider()` model metadata (`hasConfiguredAuth` is satisfied by the dummy env var; `--no-mcp` skips the 10s MCP startup wait).
- `MAGPIE_API_KEY=dummy pi --offline --no-mcp --mode rpc </dev/null` — runs `session_start` hooks and confirms directory-symlinked packages (e.g. `pi-powerline-footer`) resolve `package.json` `pi.extensions` and emit initial `setWidget` / `setStatus` requests.
- Outgoing payload checks (`hiddenDeclarations`, tool schemas): run `pi -p` against a local mock OpenAI HTTP server with closed stdin (`stdio: "ignore"` / `</dev/null`) and `NO_PROXY=127.0.0.1,localhost`. Saved `.jsonl` transcripts and exported HTML keep raw `toolsAdded`, so exports don't reflect projected declarations.

Note: `pi --mode rpc` cannot test TUI-only surfaces — `custom()`, `setFooter()`, `setHeader()`, `addAutocompleteProvider()`, `setEditorComponent()`, and component-factory `setWidget()` are no-ops / `undefined` / ignored in RPC mode. Guard TUI-only code with `ctx.mode === "tui"`.

## 2. Zero-install TUI component tests

Reuse Pi's bundled `jiti` and `@earendil-works/pi-tui` directly from the installed package instead of `pnpm install`:

```js
const piNode = `${path.dirname(path.dirname(fs.realpathSync(whichPi)))}/lib/pi/node_modules`;
const jiti = createJiti(import.meta.url, {
  alias: {
    "@earendil-works/pi-tui": `${piNode}/@earendil-works/pi-tui/dist/index.js`,
    typebox: `${piNode}/typebox/build/index.mjs`,
  },
});
```

- Aliasing `@earendil-works/pi-tui` forces the extension and harness to share the host's module instance (important for `visibleWidth` / `wrapTextWithAnsi` / caching).
- Capture handlers by passing a minimal `{ on: (ev, fn) => ... }` mock to `mod.default(fakePi)`, replay synthetic lifecycle events (`session_start`, `message_update`, `thinking_end`, `session_shutdown`), and call `component.render(width)` across narrow/wide widths (incl. CJK/ANSI).
- Assert `visibleWidth(line) <= width` on every line, cache invalidation, `requestRender()` calls, timer/widget cleanup, and `setHiddenThinkingLabel()` restoration on `session_shutdown`.
- `initTheme()` is internal to Pi's own tests; pass a minimal `{ fg, bg, style, colors, appearance }` stub.
- For VT100 grid, cursor, overlay, or resize assertions, mount on `TuiMainScreen` (exported from `@earendil-works/pi-tui`) backed by `@xterm/headless` (`VirtualTerminal` in upstream `packages/tui/test/virtual-terminal.ts` is not exported).
- For commands calling `ctx.newSession()`, `fork()`, or `switchSession()`, have the mock throw on any access to the old `ctx` afterward to catch stale-`ctx` bugs offline.

## 3. Headless end-to-end TUI (`tmux`)

For full interactive behavior (keybindings, `/reload`, resize, raw ANSI):

```bash
tmux new-session -d -s pi-test -x 80 -y 24 "PI_TUI_WRITE_LOG=/tmp/tui.log pi -e ./ext.ts"
tmux send-keys -t pi-test "/cmd" Enter
tmux capture-pane -t pi-test -p   # plain grid (-e keeps ANSI)
tmux resize-window -t pi-test -x 40 -y 20
tmux kill-session -t pi-test
```

## 4. Nix & `lny` invariants

- **Symlink discovery:** `discoverExtensionsInDir()` follows symlinks (1 level deep) for `*.{ts,js}`, `*/index.{ts,js}`, and `*/package.json` `pi.extensions`. Directory symlinks under `extensions/` only discover extensions; symlink `themes/`/`skills/`/`prompts/` separately or declare the store path in `settings.json` `packages`.
- **Host-provided deps:** Keep `@earendil-works/pi-{ai,agent-core,coding-agent,tui}` and `typebox` out of an extension's `node_modules` (`peerDependencies: "*"`); physical copies break ESM module mapping.
- **Wiring check:** Inspect resolved targets with `nix eval --json .#nixosConfigurations.umi.config.users.users.teapot.lny.files` (keys are prefixed with `/home/teapot/`).
- **New `.live` files:** Run `jj status` before `nix eval` so `jj` snapshots newly created files (`lny` fails with `live source does not exist` otherwise).
- **Avoid pinning `flakes.pi` source (~92 MiB):** Copying individual example files via `pkgs.copyPathToStore "${flakes.pi}/..."` produces standalone store paths; verify with `nix-store -q --references <path>` (expect empty).
- **`lny` `.text` pitfall:** `nixos/users/lny/nixos.nix` sets `writeTextFile` `name = "lny-${config.dst}"`, which fails when `dst` contains `/`.
- **Closure leak in upstream `pi`:** `cp -R . "$out/lib/pi"` leaves `node_modules/.package-lock.json` containing `file:../../nix/store/...` refs to build-time `.tgz` tarballs and `pi-workspace-packages`. `packages/default.nix` removes it in `postInstall`; verify with `nix path-info -r` against `/run/current-system` (expect 0 `.tgz` / `pi-workspace-packages` paths).

## 5. Pi runtime gotchas

- Extension dev tooling lives in `workstation/pi/package.json`: `pnpm test`, `pnpm run typecheck`, `pnpm run lint`, `pnpm run format:check`.
- `jiti` does not typecheck; run `tsc --noEmit` separately when needed.
- `/reload` only reloads auto-discovered locations (`~/.pi/agent/extensions/`, `.pi/extensions/`), not `-e` paths.
- Tools cannot call `ctx.reload()` while running; record a flag and trigger `pi.sendUserMessage("/...", { expandPromptTemplates: true })` from `agent_settled`.
- `!command` is cached for the process lifetime in `auth.json`, **not** in `models.json` (where it runs per request).
- `settings.json` is mutated by Pi (`lastChangelogVersion`, `/settings`, `/model`, `pi install`); read-only symlinks don't crash but record write errors via `recordError`.
- When adapting catalog entries via `getBuiltinModel()` across APIs (e.g. `anthropic-messages` → `openai-completions`), omit `base.compat`.
- `getBuiltinModel()` reflects Pi's bundled catalog; `pi.dev` overlaid updates are only visible via `ctx.modelRegistry.find()`.
- Pi's public API has no hook to override thinking-block rendering (only `setHiddenThinkingLabel()`). Extensions that auto-collapse or show inline previews monkey-patch `AssistantMessageComponent.prototype`; `thinking-preview.ts` avoids patching by tailing into an `aboveEditor` widget while streaming.
- `ctx` becomes stale after `ctx.newSession()`, `fork()`, or `switchSession()` — move post-replacement work into `withSession(nextCtx)` and use `nextCtx`.
- MCP tool names sanitize non-`[A-Za-z0-9_]` chars to `_` (e.g. `resolve-library-id` → `mcp__context7__resolve_library_id`); raw hyphenated names in `hiddenDeclarations` leak silently.
- `addAutocompleteProvider()` wrappers that delegate trailing space (e.g. `"$foo "`) while open hit `CombinedAutocompleteProvider.extractPathPrefix()`'s empty-prefix file picker; return `null` when `!options.force`.
