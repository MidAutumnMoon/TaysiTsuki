# TaysiTsuki

A NixOS config repo. Flake at the root. Machines in `machine/`, shared modules in `nixos/`, custom lib in `tsukilib/`, packages in `packages/`, Rust crates in `rust/`, secrets via sops.

`taysitsuki-convention` skill has more details and rules that are not in here.

## How to Work Here

- To find a machine's config: look in `machine/<name>/`.
- To find a module option: grep in `nixos/` or `lib/`.
- To find a package definition: look in `packages/`, or `rust/` for the Rust crates.
- Secrets are in `sops/`, encrypted. Don't try to read encrypted blobs.
- Don't run `nix flake show`.
- Don't run `nixos-rebuild switch/test` without being asked.

## nixpkgs

Use local nixpkgs if you don't need newer ones.

Run: `nix eval --raw .#flakes.nixpkgs.outPath` to get the path of local nixpkgs in store. Avoid requesting Github over and over again.

## VCS

Use `jj` vcs exclusively. For example, `jj status`, `jj new`. Don't commit on behalf of the user without permission.

## Dotfile modules (`home/*/module.nix`)

Each `home/<name>/module.nix` is a lny submodule config (not a NixOS module),
consumed by `nixos/users/lny`. Returns an attrset of lny options:

- `packages`: packages added to user profile
- `checkout`: absolute checkout root used to resolve `.live` paths
- `home."<path>".{live,src,text}`: symlink under `user.home`
- `xdg.{config,data,cache,state}."<path>".{live,src,text}`: symlink under `user.xdg.*`
- `envvars`: environment vars (via `environment.d/10-lny.conf`)

The attrname is the destination; `.live`, `.src`, or `.text` is the source.
`.live = ./path` rebases repo paths onto `checkout` at eval time via
`lib.path.removePrefix`.

`user` (passed via `_module.args` from `users.users.<name>`) provides
`user.home` and `user.xdg.{config,data,cache,state}`, derived from
`nixos/xdg/module.nix`.
