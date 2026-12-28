{
    lib,
    stdenvNoCC,
    fetchurl,
    jq,
    pin,
}:

let
    yamlVersion = "2.9.0";
    yamlTarball = fetchurl {
        url = "https://registry.npmjs.org/yaml/-/yaml-${yamlVersion}.tgz";
        hash = "sha512-2AvhNX3mb8zd6Zy7INTtSpl1F15HW6Wnqj0srWlkKLcpYl/gMIMJiyuGq2KeI2YFxUPjdlB+3Lc10seMLtL4cA==";
    };
in
stdenvNoCC.mkDerivation {

    pname = "pi-subagents-lite";
    inherit (pin) version src;

    nativeBuildInputs = [ jq ];

    installPhase = /* sh */ ''
        runHook preInstall

        locked_yaml="$(jq -r '.packages["node_modules/yaml"].version' package-lock.json)"
        if [ "$locked_yaml" != "${yamlVersion}" ]; then
            echo "pi-subagents-lite: package-lock.json pins yaml $locked_yaml, expected ${yamlVersion}" >&2
            exit 1
        fi

        mkdir -p "$out/node_modules/yaml"
        cp -r package.json LICENSE README.md src "$out/"
        tar -xzf ${yamlTarball} --strip-components=1 -C "$out/node_modules/yaml"

        runHook postInstall
    '';

    meta = {
        description = "Lightweight sub-agents extension for the Pi coding agent";
        homepage = "https://github.com/AlexParamonov/pi-subagents-lite";
        license = lib.licenses.mit;
        maintainers = [ ];
        platforms = lib.platforms.all;
    };

}
