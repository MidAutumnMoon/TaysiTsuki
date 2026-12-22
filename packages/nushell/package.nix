{
    lib,
    pin,
    zstd,
    libgit2,
    pkg-config,
    tsuki,
    stdenv,
}:

tsuki.rust.buildRustPackage {
    pname = "nushell";
    inherit (pin) version src cargoHash;

    nativeBuildInputs = [
        pkg-config
    ];

    buildInputs = [
        zstd
        libgit2
    ];

    RUSTFLAGS = with stdenv;
        lib.optional hostPlatform.isx86_64 "-Ctarget-cpu=x86-64-v3";

    buildNoDefaultFeatures = true;
    buildFeatures = [
        "network"
        "rustls-tls"
        # "sqlite"
        "lsp"
    ];

    doCheck = false;

    meta = {
        description = "Modern shell written in Rust";
        homepage = "https://www.nushell.sh/";
        license = lib.licenses.mit;
        mainProgram = "nu";
    };
}
