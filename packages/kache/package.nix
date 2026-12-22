{
    lib,
    stdenvNoCC,
    pin,
    installShellFiles,
    versionCheckHook,
}:

stdenvNoCC.mkDerivation {

    pname = "kache";
    inherit (pin) version src;

    sourceRoot = ".";

    nativeBuildInputs = [
        installShellFiles
    ];

    nativeInstallCheckInputs = [
        versionCheckHook
    ];

    installPhase = /* sh */ ''
        runHook preInstall

        install -Dm755 "kache" "$out/bin/kache"
        install -Dm755 "kache-engine" "$out/bin/kache-engine"

        installShellCompletion --cmd kache \
            --bash <("$out/bin/kache" completions bash) \
            --fish <("$out/bin/kache" completions fish) \
            --zsh <("$out/bin/kache" completions zsh)

        runHook postInstall
    '';

    doInstallCheck = true;

    meta = {
        description = "Zero-copy, content-addressed build cache for Rust, C/C++ and more";
        homepage = "https://github.com/kunobi-ninja/kache";
        license = lib.licenses.asl20;
        mainProgram = "kache";
        platforms = [ "x86_64-linux" ];
    };

}
