{
    tsuki,
    workspace,
}:

tsuki.rust.buildRustPackage rec {
    pname = "lny";
    version = "0.1.0";

    src = workspace.selectSrc [ "lny" ];
    cargoLock = workspace.cargoLock;

    cargoBuildFlags = "-p ${pname}";

    meta.mainProgram = "lny";
}
