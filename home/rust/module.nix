{ pkgs, user, ... }:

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
        CARGO_HOME = "${user.xdg.cache}/cargo";
    };

    xdg.cache."cargo/config.toml".text = /* toml */ ''
        [build]
        build-dir = "${user.xdg.cache}/cargo-build/{workspace-path-hash}"

        # Save some spaces for binaries.
        [profile.dev.package."*"]
        debug = false
    '';

}
