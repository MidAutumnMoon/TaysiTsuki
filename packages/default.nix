{ lib, flakes }:

final: prev:

let

    mkPin = rawPin:
        let
            hashes = rawPin.hashes or { };
            fetchSource = source:
                let args = removeAttrs source [ "fetcher" ]; in
                if source.fetcher == "url" then
                    final.fetchurl args
                else if source.fetcher == "github" then
                    final.fetchFromGitHub args
                else
                    throw "packages/pins.json: unknown fetcher `${source.fetcher}`";
        in
        assert lib.assertMsg (!(hashes ? version || hashes ? src))
            "packages/pins.json: hashes cannot override `version` or `src`";
        {
            inherit (rawPin) version;
            src = fetchSource rawPin.src;
        } // hashes;

    pinFile = lib.importJSON ./pins.json;

    pins =
        assert lib.assertMsg (pinFile.schemaVersion == 1)
            "packages/pins.json: unsupported schemaVersion ${toString pinFile.schemaVersion}";
        lib.mapAttrs (_: mkPin) pinFile.packages;

    pinKeyFor = fn:
        if builtins.isPath fn && lib.path.hasPrefix ./. fn then
            let relativePath = lib.removePrefix "./" (lib.path.removePrefix ./. fn); in
            if lib.hasSuffix "/package.nix" relativePath then
                lib.removeSuffix "/package.nix" relativePath
            else if lib.hasSuffix ".nix" relativePath then
                lib.replaceStrings [ "/" ] [ "." ] (lib.removeSuffix ".nix" relativePath)
            else
                null
        else
            null;

    baseCallPackage = final.newScope {
        inherit lib flakes callPackage;
    };

    callPackage = fn: args:
        let
            key = pinKeyFor fn;
            injectedPin = lib.optionalAttrs (key != null && pins ? ${key}) {
                pin = pins.${key};
            };
        in
        baseCallPackage fn (injectedPin // args);

    hostSystem = final.stdenv.hostPlatform.system;

    pkgsFrom =
        name: flakes.${name}.packages.${hostSystem};

    legacyFrom =
        name: flakes.${name}.legacyPackages.${hostSystem};

    discovered =
        lib.packagesFromDirectoryRecursive {
            inherit callPackage;
            directory = ./.;
        };

    # First-party crates of the Rust workspace; see ../rust.
    rustApps = import ../rust { inherit lib callPackage; };

in rec {

    tsuki = (removeAttrs discovered [ "default" ]) // rustApps // {

        inherit mkPin;

        # test builds
        portableTest = callPackage ./portable/test.nix {};

        kde = callPackage ./kde/package.nix {
            kdePackages = prev.kdePackages;
        };

        fish = callPackage ./fish/package.nix {
            fish = prev.fish;
        };

        dufs = callPackage ./dufs/package.nix {
            dufs = prev.dufs;
        };
    };

    inherit (pkgsFrom "sops-nix")
        sops-install-secrets
    ;

    pi =
        lib.onceride
            (pkgsFrom "pi").default
            { nodejs_22 = final.nodejs; xclip = null; }
            (old: {
                # npm's hidden lockfile keeps file:../../nix/store/... refs to
                # build-time tarballs and pi-workspace-packages.
                # Source maps and type declarations are unused at runtime.
                postInstall = (old.postInstall or "") + /* sh */ ''
                    rm -f "$out/lib/pi/node_modules/.package-lock.json"
                    find "$out/lib/pi/node_modules" -type f \( \
                        -name '*.map' \
                        -o -name '*.d.ts' \
                        -o -name '*.d.mts' \
                        -o -name '*.d.cts' \
                    \) -delete
                '';
            });

    linuxCachyos = tsuki.cachyos;

    dnscrypt-proxy = tsuki.dnscrypt;

    obsidian = lib.useElectronBin prev prev.obsidian;

    dufs = tsuki.dufs;

    fish = tsuki.fish;

    helix = tsuki.helix;

    yt-dlp = prev.yt-dlp.override {
        jsRuntime = prev.nodejs;
    };

    xremap-niri = prev.xremap.override {
        withVariant = "niri";
    };

    zram-generator =
        lib.onceride prev.zram-generator
        { rustPlatform = tsuki.rust; }
        { doCheck = false; }; # tests fail on github workflow

    sudo-rs =
        lib.onceride prev.sudo-rs
        { rustPlatform = tsuki.rust; }
        { doCheck = false; }; # tests fail on github workflow

    kdePackages = tsuki.kde;

}
