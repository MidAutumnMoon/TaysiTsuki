{
    curl,
    lib,
    pkg-config,
    zstd,
    tsuki,
    workspace,
}:

tsuki.rust.buildRustPackage rec {
    pname = "pkg-updater";
    version = "0.1.0";

    src = workspace.selectSrc [ pname ];
    cargoLock = workspace.cargoLock;

    cargoBuildFlags = "-p ${pname}";
    cargoTestFlags = "-p ${pname}";

    nativeBuildInputs = [ pkg-config ];
    buildInputs = [
        zstd
    ];

    env = {
        CFG_CURL = lib.getExe curl;
    };

    meta.mainProgram = pname;
}
