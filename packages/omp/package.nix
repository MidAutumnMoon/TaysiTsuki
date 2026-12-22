# Upstream binary on the host's nix-ld shim (programs.nix-ld, ren
# only); its NEEDEDs are glibc-only. Not nixpkgs' from-source omp: this
# tracks upstream releases, with tests.run enforcing the loader contract.
{
    lib,
    stdenvNoCC,
    glibc,
    makeBinaryWrapper,
    runCommand,
    pin,
}:

stdenvNoCC.mkDerivation (drvSelf: {
    pname = "omp";
    inherit (pin) version src;

    dontUnpack = true;
    # patchelf/strip corrupt bun-compiled ELFs.
    dontPatchELF = true;
    dontStrip = true;

    nativeBuildInputs = [ makeBinaryWrapper ];

    installPhase = /* sh */ ''
        install -Dm555 $src $out/libexec/omp/omp
        makeBinaryWrapper $out/libexec/omp/omp $out/bin/omp \
            --set NIX_LD "${lib.getLib glibc}/lib/ld-linux-x86-64.so.2" \
            --set PI_SKIP_VERSION_CHECK 1 \
            --set-default PI_DISABLE_UUTILS_BUILTINS 1
    '';

    # Tracked binary, no link-time checks — glibc drift would surface
    # only at exec. The loader is invoked directly: the shim is a host
    # activation, absent from build sandboxes.
    passthru.tests.run = runCommand "omp-run-check" { } /* sh */ ''
        ${lib.getLib glibc}/lib/ld-linux-x86-64.so.2 \
            ${drvSelf.finalPackage}/libexec/omp/omp --version >/dev/null
        touch $out
    '';

    meta = {
        description = "oh-my-pi terminal coding agent (upstream binary)";
        mainProgram = "omp";
        platforms = [ "x86_64-linux" ];
    };
})
