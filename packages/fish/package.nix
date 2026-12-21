{
    fish,
    lib,
    stdenv,
}:

fish.overrideAttrs (old: {
    patches = old.patches ++ [
        ./0001-wildcard-no-slash-or-space-for-symlink-to-dir-comple.patch
        ./0002-highlight-add-fish_color_symlink.patch
    ];

    postPatch = old.postPatch + ''
        # Our symlink patch modifies the output
        rm -f tests/checks/cd.fish
        rm share/functions/ll.fish
    '';

    env =
        old.env
        // {
            CARGO_PROFILE_RELEASE_LTO = "thin";
        }
        // lib.optionalAttrs stdenv.hostPlatform.isx86_64 {
            RUSTFLAGS = "-Ctarget-cpu=x86-64-v3";
        };

    buildNoDefaultFeatures = true;
    buildFeatures = [ "embed-manpages" ];

})
