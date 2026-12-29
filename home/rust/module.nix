{ pkgs, user, ... }:

let

    llvm = pkgs.llvmPackages;

in

{

    packages = with pkgs; [
        tsuki.kache
        # tsuki.rust.rust-analyzer
        tsuki.rust.toolchainForDev
        # for lld
        (llvm.clang.override { inherit (llvm) bintools; })
        # llvm.lldb
        # cargo-bloat
        # cargo-outdated
        # cargo-llvm-cov
        tsuki.rust-glancer
    ];

    envvars = {
        CARGO_HOME = "${user.xdg.cache}/cargo";
        RUSTC_WRAPPER = "kache";
    };

    xdg.cache."cargo/config.toml".text = /* toml */ ''
        # Save some spaces for binaries.
        [profile.dev.package."*"]
        debug = false
    '';

    xdg.config."kache/config.toml".text = /* toml */ ''
        [cache]
        local_max_size = "50GiB"
        daemon_idle_timeout_secs = 600
    '';

}
