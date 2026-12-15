{
    lib,
    tsuki,
    workspace,
    makeWrapper,
    rsync,
    fuse-overlayfs,
    coreutils,
    util-linux,
    procps,
    systemd,
    flatpak,
    installShellFiles,
}:

tsuki.rust.buildRustPackage rec {
    pname = "psd-rs";
    version = "0.1.0";

    src = workspace.selectSrc [ "psd-rs" ];
    cargoLock = workspace.cargoLock;

    cargoBuildFlags = "-p ${pname}";

    # Wrap psd with store-path runtime deps so it works without polluting
    # global PATH. fusermount3 is NOT included here -- it needs SUID and
    # comes from /run/wrappers/bin on NixOS (set in the service environment).
    nativeBuildInputs = [
        makeWrapper
        installShellFiles
    ];

    postInstall = ''
        # Generate and install shell completions from the unwrapped
        # binary (before wrapProgram moves it). Completions only need
        # CLI metadata, no runtime deps.
        bin="$out/bin/psd"
        installShellCompletion --cmd psd \
            --bash <("$bin" completion bash) \
            --fish <("$bin" completion fish) \
            --zsh  <("$bin" completion zsh)

        # Wrap psd with store-path runtime deps so it works without
        # polluting global PATH. fusermount3 is NOT included here -- it
        # needs SUID and comes from /run/wrappers/bin on NixOS (set in
        # the service environment).
        wrapProgram $out/bin/psd \
            --prefix PATH : ${lib.makeBinPath [
                rsync fuse-overlayfs coreutils util-linux procps flatpak systemd
            ]}
    '';

    meta.mainProgram = "psd";
}
