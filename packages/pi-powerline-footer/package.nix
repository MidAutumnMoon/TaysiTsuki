{
    lib,
    stdenvNoCC,
    pin,
}:

stdenvNoCC.mkDerivation {

    pname = "pi-powerline-footer";
    inherit (pin) version src;

    installPhase = /* sh */ ''
        runHook preInstall
        mkdir -p "$out"
        cp -r ./* "$out/"
        runHook postInstall
    '';

    meta = {
        description = "Powerline-style footer extension for the Pi coding agent";
        homepage = "https://github.com/nicobailon/pi-powerline-footer";
        license = lib.licenses.mit;
        maintainers = [ ];
        platforms = lib.platforms.all;
    };

}
