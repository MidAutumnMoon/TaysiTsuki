# Package maintenance manifest.
#
# Each attribute defines a `tsuki.ciGroups.<group>` build target for CI.
# `tsuki` entries are tracked upstream by `tsuki.pkg-updater` unless passed
# `null`; `pkgs` entries move with `flake.lock`.

let

    inherit (builtins)
        attrNames
        attrValues
        concatMap
        deepSeq
        elem
        foldl'
        isAttrs
        isString
        length
        mapAttrs
        toJSON
        ;

    # Tracked upstream by default; pass an attrset to configure version
    # discovery, or `null` to skip tracking:
    #
    #     tsuki "caddy"
    #     tsuki "hysteria" { version.regex = "app/v(.*)"; }
    #     tsuki "psd-rs" null
    #
    tsuki = name:
        if isString name && name != "" then {
            attrpath = "tsuki.${name}";
            updateArgs = [ ];
            __functor = self: track:
                if track == null then
                    self // { updateArgs = null; }
                else if isAttrs track then
                    self // { updateArgs = trackToUpdateArgs name track; }
                else
                    throw "tsuki \"${name}\": track must be an attrset or null";
        } else
            throw "tsuki: name must be a non-empty string";

    # Supported `version` values:
    #
    #     "branch"             latest commit of the default branch
    #     "unstable"           pre-release versions
    #     { regex = "..."; }   extract version with a custom regex
    trackToUpdateArgs = name: { version ? null }:
        if version == null then
            [ ]
        else if elem version [ "branch" "unstable" ] then
            [ "--version" version ]
        else if isAttrs version
            && attrNames version == [ "regex" ]
            && isString version.regex
            && version.regex != ""
        then
            [ "--version-regex" version.regex ]
        else
            throw "tsuki \"${name}\": invalid track.version ${toJSON version}";

    pkgs = attrpath:
        if isString attrpath && attrpath != "" then
            { inherit attrpath; updateArgs = null; }
        else
            throw "pkgs: attrpath must be a non-empty string";

    toWire = entry:
        let
            wire = { inherit (entry) attrpath updateArgs; };
        in
            deepSeq wire wire;

    checkGroup = name: members:
        if members == [ ] then
            throw "Group \"${name}\" is empty"
        else
            map toWire members;

    allUnique = groups:
        let
            paths =
                concatMap
                    (members: map (entry: entry.attrpath) members)
                    (attrValues groups);
            uniq = foldl'
                (acc: path: if elem path acc then acc else acc ++ [ path ])
                [ ]
                paths;
        in
            length paths == length uniq;

    finalize = groups:
        if allUnique groups then
            mapAttrs checkGroup groups
        else
            throw "Duplicated attrpaths found";

in

finalize {

    #
    # small 1
    #
    Small_Trivial_1 = [
        (tsuki "adblocklist")
        (tsuki "folia-major")
        (tsuki "metacubexd")
        (tsuki "monaspace")
        (tsuki "monstar")
        (tsuki "xkcd-script")
        (tsuki "peerbanhelper")
        (tsuki "rust.rust-analyzer")
        (tsuki "zed")
        (tsuki "sing-box")
        (tsuki "sillytavern-token-estimate" { version = "branch"; })
        (tsuki "sillytavern")
        (tsuki "playwright-cli.unwrapped" {
            # microsoft/playwright-cli also publishes deprecated stub tags (e.g. v0.180.0)
            # whose empty lockfile breaks prefetch-npm-deps and sorts above the real 0.1.x
            # CLI; pin discovery to the 0.1.x series.
            version.regex = "v(0\\.1\\..*)";
        })
    ];

    Go_1 = [
        (tsuki "caddy")
        (tsuki "dnscrypt")
        (pkgs "sops-install-secrets")
        (tsuki "hysteria" { version.regex = "app/v(.*)"; })
        (tsuki "magpie")
    ];

    # Go_2 = [
    #     (tsuki "opentofu" null)
    # ];

    #
    # rust 1
    #
    Rust_1 = [
        (tsuki "shadowsocks")
        # First-party crates built from the workspace; no upstream to
        # track.
        (tsuki "psd-rs" null)
        (tsuki "lny" null)
        (tsuki "mimic-cloud-init" null)
        (tsuki "pkg-updater" null)
        (pkgs "zram-generator")
        (pkgs "sudo-rs")
        (tsuki "cryslen" { version = "branch"; })
    ];

    #
    # rust 2
    #
    Rust_2 = [
        (tsuki "nushell")
        (tsuki "helix" null)
    ];

    Inori = [
        (tsuki "inori" { version = "branch"; })
        # omp tracks GitHub releases; zcode has no forge — bumped by hand.
        (tsuki "omp")
        (tsuki "zcode" null)
        (tsuki "omp.tests.run" null)
        (tsuki "zcode.tests.deps" null)
    ];

    Lingo = [
        (tsuki "lingo-studio" { version = "branch"; })
    ];

    # nixpkgs niri with local patches; version moves with flake.lock.
    Niri = [ (tsuki "niri" null) ];
}
