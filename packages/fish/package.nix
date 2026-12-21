{
    fish
}:

fish.overrideAttrs (old: {
    patches = old.patches ++ [
        ./0001-wildcard-no-slash-or-space-for-symlink-to-dir-comple.patch
        ./0002-highlight-add-fish_color_symlink.patch
    ];

    postPatch = old.postPatch + ''
        # Our symlink patch modifies the output
        rm -f tests/checks/cd.fish
    '';

    buildNoDefaultFeatures = true;
    buildFeatures = [ "embed-manpages" ];

})
