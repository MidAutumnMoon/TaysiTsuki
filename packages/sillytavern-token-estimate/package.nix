{
    lib,
    stdenvNoCC,
    pin,
}:

stdenvNoCC.mkDerivation {

    pname = "sillytavern-token-estimate";
    inherit (pin) version src;

    installPhase = ''
        mkdir -p "$out"
        cp -r ./* "$out/"
    '';

    meta = {
        description = "Hijacks SillyTavern's token-count APIs and answers with a fast character-ratio estimate (~0.4 tok/char)";
        homepage = "https://github.com/MidAutumnMoon/sillytavern-token-estimate";
        license = lib.licenses.unfree;
        # No license file in the repo.
        maintainers = [ ];
        platforms = lib.platforms.all;
        # Pure JS data package — no nodejs runtime closure.
    };

}
