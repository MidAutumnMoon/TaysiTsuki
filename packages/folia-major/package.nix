{
    buildFHSEnv,
    lib,
    stdenvNoCC,
    pin,
}:
buildFHSEnv (finalAttrs: let

    unwrapped = stdenvNoCC.mkDerivation {
        pname = "folia-major-unwrapped";
        inherit (finalAttrs) version src;

        dontBuild = true;
        dontFixup = true;

        installPhase = /* sh */ ''
            mkdir -p $out/share/folia-major
            cp -a . "$out/share/folia-major/"
        '';
    };

in {
    pname = "folia-major";
    inherit (pin) version src;

    targetPkgs = pkgs: with pkgs; [
        alsa-lib
        at-spi2-core
        cairo
        cups
        dbus
        expat
        glib
        gtk3
        libdrm
        libgbm
        libglvnd
        libpulseaudio
        libx11
        libxcb
        libxcomposite
        libxdamage
        libxext
        libxfixes
        libxkbcommon
        libxrandr
        nspr
        nss
        pango
        stdenv.cc.cc.lib
        udev
        vulkan-loader
        wayland
        xdg-utils
    ];

    runScript = "${unwrapped}/share/folia-major/folia-major --ozone-platform=wayland";

    extraInstallCommands = /* sh */ ''
        install -Dm644 ${unwrapped}/share/folia-major/resources/linux/folia-major.desktop \
            "$out/share/applications/folia-major.desktop"
        substituteInPlace "$out/share/applications/folia-major.desktop" \
            --replace-fail '__APP_PATH__' "$out/bin/folia-major" \
            --replace-fail '__ICON_PATH__' 'folia-major'
        install -Dm644 ${unwrapped}/share/folia-major/resources/icon.png \
            "$out/share/icons/hicolor/512x512/apps/folia-major.png"
    '';

    meta = {
        description = "Music player with animated lyrics and audio visualization";
        homepage = "https://github.com/chthollyphile/folia-major";
        license = lib.licenses.agpl3Only;
        platforms = [ "x86_64-linux" ];
        sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
    };
})
