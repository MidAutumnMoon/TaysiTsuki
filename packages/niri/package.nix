{
    lib,
    stdenv,
    fetchFromGitHub,
    niri,
    tsuki,

    dbus,
    installShellFiles,
    libdisplay-info,
    libgbm,
    libglvnd,
    libinput,
    libxkbcommon,
    pango,
    pkg-config,
    seatd,
    systemdLibs,
    versionCheckHook,
    wayland,
}:

let
    version = "26.12";
in
assert lib.assertMsg (lib.versionOlder niri.version version)
    "nixpkgs niri (${niri.version}) has reached ${version}; revert packages/niri to override nixpkgs";

tsuki.rust.buildRustPackage (drvSelf: {
    pname = "niri";
    inherit version;

    src = fetchFromGitHub {
        owner = "niri-wm";
        repo  = "niri";
        tag   = "v${drvSelf.version}";
        hash  = "sha256-wEZbbqNJKD1faBXwjys5UPa6My0rahSmk6VC/nAy2A0=";
    };

    cargoHash = "sha256-GlP/o9r1b2xsgH7Op26+zRV5KLZIFfyKJ64Tbe/GRT0=";

    outputs = [
        "out"
        "doc"
    ];

    patches = [
        ./squircle-v26.04.patch
    ];

    postPatch = /* sh */ ''
        patchShebangs resources/niri-session
        substituteInPlace resources/niri.service \
            --replace-fail 'ExecStart=niri' "ExecStart=$out/bin/niri"
    '';

    nativeBuildInputs = [
        installShellFiles
        pkg-config
        tsuki.rust.bindgenHook
    ];

    buildInputs = [
        dbus
        libdisplay-info
        libgbm
        libglvnd # For libEGL
        libinput
        libxkbcommon
        pango
        seatd
        systemdLibs # Includes libudev
        wayland # For libwayland-client and libwayland-server
    ];

    buildNoDefaultFeatures = true;
    buildFeatures = [
        "dbus"
        "systemd"
    ];

    postInstall = /* sh */ ''
        install -Dm0644 README.md resources/default-config.kdl -t "$doc/share/doc/niri"
        mv docs/wiki "$doc/share/doc/niri/wiki"

        install -Dm0644 resources/niri.desktop -t "$out/share/wayland-sessions"
        install -Dm0644 resources/rs.bxt.niri.desktop -t "$out/share/applications"
        install -Dm0644 resources/niri.png -t "$out/share/icons/hicolor/256x256/apps"
        install -Dm0644 resources/niri.svg -t "$out/share/icons/hicolor/scalable/apps"
        install -Dm0644 resources/niri-portals.conf -t "$out/share/xdg-desktop-portal"
        install -Dm0755 resources/niri-session -t "$out/bin"
        install -Dm0644 resources/niri{-shutdown.target,.service} -t "$out/lib/systemd/user"
    ''
    + lib.optionalString (stdenv.buildPlatform.canExecute stdenv.hostPlatform) /* sh */ ''
        installShellCompletion --cmd "$pname" \
            --bash <("$out/bin/niri" completions bash) \
            --fish <("$out/bin/niri" completions fish) \
            --nushell <("$out/bin/niri" completions nushell) \
            --zsh <("$out/bin/niri" completions zsh)
    '';

    env = {
        # Force linking with libEGL and libwayland-client
        # so they can be discovered by `dlopen()`.
        RUSTFLAGS = toString (
            map (arg: "-C link-arg=" + arg) [
                "-Wl,--push-state,--no-as-needed"
                "-lEGL"
                "-lwayland-client"
                "-Wl,--pop-state"
            ]
            ++ lib.optional stdenv.hostPlatform.isx86_64 "-Ctarget-cpu=x86-64-v3"
        );

        NIRI_BUILD_COMMIT = "TaysiTsuki";
    };

    doCheck = false;
    nativeInstallCheckInputs = [ versionCheckHook ];
    doInstallCheck = true;

    passthru.providedSessions = [ "niri" ];

    meta = {
        description = "Scrollable-tiling Wayland compositor";
        homepage    = "https://github.com/niri-wm/niri";
        changelog   = "https://github.com/niri-wm/niri/releases/tag/v${drvSelf.version}";
        license     = lib.licenses.gpl3Only;
        mainProgram = "niri";
        platforms   = lib.platforms.linux;
    };
})
