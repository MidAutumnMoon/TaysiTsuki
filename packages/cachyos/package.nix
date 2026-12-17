{
    lib,
    stdenvNoCC,
    stdenv,
    fetchurl,
    kmod,
    linux-scripts,
    linuxKernel,
    zstd,
}:

let

    release = builtins.fromJSON (builtins.readFile ./release.json);

    pname = "linux-cachyos";
    architecture = "x86_64_v3";
    repository = "cachyos-v3";
    version = lib.head (lib.splitString "-" release.packageVersion);
    inherit (release) modDirVersion;

    src = fetchurl {
        urls = [
            "https://cdn77.cachyos.org/repo/${architecture}/${repository}/${release.filename}"
            "https://archive.cachyos.org/archive/${repository}/${release.filename}"
        ];
        inherit (release) hash;
    };

    config =
        let
            options = {
                CONFIG_MODULES = "y";
                CONFIG_FW_LOADER = "y";
            };
            optionName = name: "CONFIG_${name}";
        in
        options
        // rec {
            isSet = name: options ? ${optionName name};
            getValue = name: options.${optionName name} or null;
            isYes = name: getValue name == "y";
            isNo = name: getValue name == "n";
            isModule = name: getValue name == "m";
            isEnabled = name: isYes name || isModule name;
            isDisabled = name: !(isSet name) || isNo name;
        };

    kernel = lib.makeOverridable (
        {
            # NixOS always supplies these through boot.kernelPackages' apply hook.
            kernelPatches ? [ ],
            features ? { },
            randstructSeed ? "",
        }:
        stdenvNoCC.mkDerivation {
            inherit pname version src;

            outputs = [
                "out"
                "modules"
                "configfile"
            ];

            strictDeps = true;
            phases = [ "installPhase" ];
            nativeBuildInputs = [
                kmod
                linux-scripts
                zstd
            ];

            installPhase =
                assert lib.assertMsg (kernelPatches == [ ])
                    "${pname}: patches cannot be applied to a prebuilt kernel";
                assert lib.assertMsg (randstructSeed == "")
                    "${pname}: randstructSeed cannot be applied to a prebuilt kernel";
                /* bash */ ''
                    mkdir -p "$out" "$modules"
                    tar --zstd -xf "$src" -C "$modules" --strip-components=1 'usr/lib/modules'

                    moduleDirs=( "$modules"/lib/modules/* )
                    moduleRoot="$modules/lib/modules/${modDirVersion}"
                    if [ "''${#moduleDirs[@]}" -ne 1 ] || [ "''${moduleDirs[0]}" != "$moduleRoot" ]; then
                        echo "error: expected module directory ${modDirVersion}, got ''${moduleDirs[*]}" >&2
                        exit 1
                    fi

                    mv "$moduleRoot/vmlinuz" "$out/bzImage"
                    rm -f "$moduleRoot/pkgbase"

                    extract-ikconfig "$out/bzImage" > "$configfile"
                    for requiredOption in \
                        'CONFIG_MODULES=y' \
                        'CONFIG_FW_LOADER=y' \
                        'CONFIG_EFI_STUB=y' \
                        'CONFIG_IA32_EMULATION=y' \
                        'CONFIG_IP_NF_MATCH_RPFILTER=[ym]'
                    do
                        grep -Eq "^''${requiredOption}$" "$configfile" || {
                            echo "error: extracted .config missing ''${requiredOption}" >&2
                            exit 1
                        }
                    done

                    # CachyOS suppresses depmod while creating the Arch package.
                    depmod -b "$modules" "${modDirVersion}"
                '';

            passthru = {
                inherit
                    modDirVersion
                    config
                    kernelPatches
                    stdenv
                    ;

                baseVersion = version;

                features = {
                    efiBootStub = true;
                    ia32Emulation = true;
                    netfilterRPFilter = true;
                } // features;

                target = "bzImage";
                buildDTBs = false;
                isLTS = false;
                isZen = false;

                kernelOlder = lib.versionOlder version;
                kernelAtLeast = lib.versionAtLeast version;
            };

            meta = {
                description = "Prebuilt CachyOS Linux kernel (${release.packageVersion}, ${architecture})";
                homepage = "https://cachyos.org/";
                license = lib.licenses.gpl2Only;
                platforms = [ "x86_64-linux" ];
                sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
            };
        }
    ) { };

in
linuxKernel.packagesFor kernel
