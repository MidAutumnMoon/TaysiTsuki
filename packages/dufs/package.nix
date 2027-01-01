{
    dufs,
    symlinkJoin,
    makeWrapper,
    runCommand,
}:

let

    cacheKey = builtins.substring 0 12 (
        builtins.hashString "sha256" (
            builtins.concatStringsSep "\n" [
                (builtins.readFile ./extra.css)
                (builtins.readFile ./extra.js)
            ]
        )
    );

    assets = runCommand "dufs-assets-${dufs.version}" { } /* sh */ ''
        mkdir -p "$out"
        cp -r "${dufs.src}/assets/." "$out/"
        chmod -R u+w "$out"
        install -m644 ${./extra.css} "$out/extra.css"
        install -m644 ${./extra.js} "$out/extra.js"
        substituteInPlace "$out/index.html" \
            --replace-fail '</head>' '<link rel="stylesheet" href="__ASSETS_PREFIX__extra.css?v=${cacheKey}">
</head>' \
            --replace-fail '</body>' '<script src="__ASSETS_PREFIX__extra.js?v=${cacheKey}"></script>
</body>'
    '';

in
symlinkJoin {
    pname = "dufs";
    inherit (dufs) version meta;

    paths = [ dufs ];
    nativeBuildInputs = [ makeWrapper ];

    postBuild = ''
        wrapProgram "$out/bin/dufs" \
            --set DUFS_ASSETS "${assets}"
    '';
}
