{
    lib,
    stdenvNoCC,
    pin,
}:

stdenvNoCC.mkDerivation {
    pname = "xkcd-script";
    inherit (pin) version src;

    dontUnpack = true;

    installPhase = ''
        declare -r dst="$out/share/fonts/opentype"
        mkdir -pv "$dst"
        install -m644 "$src" "$dst/xkcd-script.otf"
    '';

    meta = {
        description = "Handwritten-style font derived from Randall Munroe's handwriting";
        homepage = "https://github.com/ipython/xkcd-font";
        license = lib.licenses.cc-by-nc-30;
        platforms = lib.platforms.all;
    };
}
