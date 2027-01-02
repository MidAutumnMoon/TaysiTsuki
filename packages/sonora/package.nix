{
    lib,
    stdenv,
    fetchFromGitHub,
    pin,
    autoPatchelfHook,
    installShellFiles,
    makeBinaryWrapper,
    versionCheckHook,

    alsa-lib,
    alsa-plugins,
    dbus,
    fontconfig,
    freetype,
    libx11,
    libxcb,
    libxcursor,
    libxi,
    libxkbcommon,
    pipewire,
    symlinkJoin,
    vulkan-loader,
    wayland,
}:

let
    # ALSA loads plugins from a single directory, so PipeWire's and alsa-plugins' are merged into one.
    alsaPluginDir = symlinkJoin {
        name = "sonora-alsa-plugins";
        paths = [
            "${pipewire}/lib/alsa-lib"
            "${alsa-plugins}/lib/alsa-lib"
        ];
    };

    # Assets and licence texts only ship in the source tree, not beside the release binary.
    upstream = fetchFromGitHub {
        owner = "sonorahq";
        repo = "sonora";
        tag = "v${pin.version}";
        hash = pin.upstreamHash;
    };

in
stdenv.mkDerivation {

    pname = "sonora";
    inherit (pin) version src;

    dontUnpack = true;

    nativeBuildInputs = [
        autoPatchelfHook
        installShellFiles
        makeBinaryWrapper
    ];

    nativeInstallCheckInputs = [
        versionCheckHook
    ];

    buildInputs = [
        stdenv.cc.cc.lib
        alsa-lib
        fontconfig
        libxkbcommon
        libxcb
    ];

    # Opened with dlopen, so they never show up as link-time dependencies.
    runtimeDependencies = [
        dbus
        freetype
        libx11
        libxcursor
        libxi
        vulkan-loader
        wayland
    ];

    installPhase = /* sh */ ''
        runHook preInstall

        install -Dm755 "$src" "$out/bin/sonora"

        install -Dm644 "${upstream}/assets/linux/sonora.desktop" \
            "$out/share/applications/sonora.desktop"
        install -Dm644 "${upstream}/assets/linux/sonora.svg" \
            "$out/share/icons/hicolor/scalable/apps/sonora.svg"
        cp -r --no-preserve=mode "${upstream}/assets/linux/icons/hicolor" \
            "$out/share/icons/"

        bash "${upstream}/scripts/install-licenses.sh" \
            "$out/share/licenses/sonora"

        runHook postInstall
    '';

    postFixup = /* sh */ ''
        # The release was built without SONORA_SOLOIST_LAUNCHER, which
        # sonora-core bakes in with option_env!; setting it here has no effect.
        wrapProgram "$out/bin/sonora" \
            --set ALSA_PLUGIN_DIR "${alsaPluginDir}"
    '';

    doInstallCheck = true;

    installCheckPhase = /* sh */ ''
        runHook preInstallCheck

        installShellCompletion --cmd sonora \
            --bash <("$out/bin/sonora" completions bash) \
            --zsh <("$out/bin/sonora" completions zsh) \
            --fish <("$out/bin/sonora" completions fish)

        runHook postInstallCheck
    '';

    passthru = {
        inherit upstream;
    };

    meta = {
        description = "Native, familiar music streaming client";
        homepage = "https://sonorahq.org";
        changelog = "https://github.com/sonorahq/sonora/releases/tag/v${pin.version}";
        license = with lib.licenses; [
            gpl3Plus
            ofl
            isc
            mit
            asl20
            cc-by-40
            cc-by-sa-40
            cc0
            bsd3
        ];
        mainProgram = "sonora";
        platforms = [ "x86_64-linux" ];
        sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
    };

}
