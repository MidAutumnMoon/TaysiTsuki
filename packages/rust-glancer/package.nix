{
    lib,
    stdenv,
    pin,
    autoPatchelfHook,
    versionCheckHook,
}:

stdenv.mkDerivation {

    pname = "rust-glancer";
    inherit (pin) version src;

    sourceRoot = ".";

    nativeBuildInputs = [
        autoPatchelfHook
    ];

    buildInputs = [
        stdenv.cc.cc.lib
    ];

    nativeInstallCheckInputs = [
        versionCheckHook
    ];

    installPhase = /* sh */ ''
        runHook preInstall

        install -Dm755 "rust-glancer" "$out/bin/rust-glancer"

        runHook postInstall
    '';

    doInstallCheck = true;

    meta = {
        description = "Lightweight Rust LSP optimized for low memory usage";
        homepage = "https://github.com/rust-glancer/rust-glancer";
        license = [
            lib.licenses.mit
            lib.licenses.asl20
        ];
        mainProgram = "rust-glancer";
        platforms = [ "x86_64-linux" ];
        sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
    };

}
