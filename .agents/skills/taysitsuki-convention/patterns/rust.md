Use `tsuki.rust` (rust-overlay toolchain) for upstream Rust:

```nix
{ lib, stdenv, pin, tsuki }:

tsuki.rust.buildRustPackage {
    pname = "example";
    inherit (pin) version src cargoHash;
    doCheck = false;
    RUSTFLAGS = with stdenv;
        lib.optional hostPlatform.isx86_64 "-Ctarget-cpu=x86-64-v3";
}
```
