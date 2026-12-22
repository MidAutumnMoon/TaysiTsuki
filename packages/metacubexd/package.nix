{
    lib,
    stdenvNoCC,
    pin,
}:

stdenvNoCC.mkDerivation {

    pname = "metacubexd";
    inherit (pin) version src;

    sourceRoot = ".";

    installPhase = ''
        mkdir -pv "$out"
        cp -rv . "$out"
    '';

    postFixup = ''
        rm "$out/env-vars"
    '';

    meta = {
        license = lib.licenses.mit;
    };

}
