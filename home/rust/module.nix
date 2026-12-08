# lny module — installs rust dev toolchain; sets CARGO_HOME via envvars
{ pkgs, ... }:

let

    llvm = pkgs.llvmPackages;

in

{

    packages = with pkgs; [
        tsuki.rust.rust-analyzer
        tsuki.rust.toolchainForDev
        # for lld
        (llvm.clang.override { inherit (llvm) bintools; })
        # llvm.lldb
        # cargo-bloat
        # cargo-outdated
        # cargo-llvm-cov
    ];

    envvars = {
        CARGO_HOME = "$XDG_CACHE_HOME/cargo";
    };

    xdg_cache."cargo/config.toml".text = /* toml */ ''
        [build]
        build-dir = "/home/teapot/.cache/cargo-build/{workspace-path-hash}"

        # Save some spaces for binaries.
        [profile.dev.package."*"]
        debug = false
    '';

}
