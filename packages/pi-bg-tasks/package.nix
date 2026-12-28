{
    lib,
    stdenvNoCC,
    pin,
}:

stdenvNoCC.mkDerivation {

    pname = "pi-bg-tasks";
    inherit (pin) version src;

    installPhase = /* sh */ ''
        runHook preInstall
        mkdir -p "$out"
        cp -r pi-bg-tasks/* "$out/"
        runHook postInstall
    '';

    meta = {
        description = "Lightweight background bash tasks extension for the Pi coding agent";
        homepage = "https://github.com/cyzlmh/pi-extensions/tree/main/pi-bg-tasks";
        license = lib.licenses.mit;
        maintainers = [ ];
        platforms = lib.platforms.unix;
    };

}
