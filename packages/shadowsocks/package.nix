{
    lib,
    stdenv,
    tsuki,

    pin,
    pkg-config,
    aws-lc,
}:

tsuki.rust.buildRustPackage {

    pname = "shadowsocks-rust";
    inherit (pin) version src cargoHash;

    nativeBuildInputs = [ pkg-config ];
    buildInputs = [ aws-lc ];

    doCheck = false;

    RUSTFLAGS = with stdenv;
        lib.optional hostPlatform.isx86_64 "-Ctarget-cpu=x86-64-v3"
    ;

    env.CARGO_PROFILE_RELEASE_LTO = "thin";
    env.CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16";

    buildNoDefaultFeatures = true;

    buildFeatures = [
        # "service"
        "server"
        # "hickory-dns"
        # "local-http"
        "multi-threaded"
        "aead-cipher-2022"
        "logging"
        "security-replay-attack-detect"
        "mimalloc"
    ];

    meta = {
        homepage = "https://github.com/shadowsocks/shadowsocks-rust";
        license = lib.licenses.mit;
    };

}

