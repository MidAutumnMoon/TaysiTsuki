{
    stdenvNoCC,
    zstd,
    pin,
}:

stdenvNoCC.mkDerivation {

    pname = "adblocklist";
    inherit (pin) version src;

    nativeBuildInputs = [ zstd ];

    unpackPhase = ''
        mkdir -p "$out"
        tar xaf "$src" -C "$out"
    '';

}
