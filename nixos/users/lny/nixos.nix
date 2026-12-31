# Teardown is not handled: removing `lny` from a user leaves previously
# managed symlinks on disk.

{ lib, config, pkgs, flakes, almanac, repoRoot, utils, ... } @ outer:

let

    inherit ( lib )
        attrValues
        concatStringsSep
        filterAttrs
        listToAttrs
        mapAttrs'
        mapAttrsToList
        mkOption
        nameValuePair
        types
    ;

    lnyExe = lib.getExe pkgs.tsuki.lny;

    coerceSrc = value:
        if builtins.isPath value then
            "${builtins.path { path = value; }}"
        else
            toString value;

    mkFileMod = lnyCfg: types.submodule ( { name, options, config, ... }: {
        options = {
            dst = mkOption {
                type = types.str;
                default = name;
            };
            live = mkOption {
                type = types.nullOr (types.addCheck types.path builtins.isPath);
                default = null;
            };
            src = mkOption {
                type = types.coercedTo types.path coerceSrc (types.strMatching "^/.*");
            };
            text = mkOption {
                type = types.nullOr types.lines;
                default = null;
            };
            exe = mkOption {
                type = types.bool;
                default = false;
            };
        };

        config.src = lib.mkMerge [
            (lib.mkIf (config.live != null) (
                assert lib.assertMsg (lnyCfg.checkout != null)
                    "lny: `${config.dst}` uses `.live`, which requires `lny.checkout` to be set";
                assert lib.assertMsg (builtins.pathExists config.live)
                    "lny: live source does not exist (is it tracked by jj?): ${toString config.live}";
                let
                    rel = lib.path.removePrefix repoRoot config.live;
                in
                    if rel == "./." then
                        lnyCfg.checkout
                    else
                        "${lnyCfg.checkout}/${lib.removePrefix "./" rel}"
            ))
            (lib.mkIf (config.text != null) <|
                lib.mkDerivedConfig options.text (text:
                    pkgs.writeTextFile {
                        name = "lny-${config.dst}";
                        inherit text;
                        executable = config.exe;
                    }
                ))
        ];
    } );

    withPrefix = prefix: entries:
        entries
        |> attrValues
        |> map (entry: nameValuePair
            "${lib.removeSuffix "/" prefix}/${entry.dst}"
            { inherit (entry) src; }
        )
        |> listToAttrs;

    unitDefsType = lib.mkOptionType {
        name = "unitDefs";
        description = "systemd unit definition";
        check = builtins.isAttrs;
        merge = _loc: defs: lib.mkMerge (map (def: def.value) defs);
    };

    mkLnyMod = userCfg: types.submoduleWith {
        specialArgs = {
            inherit lib flakes almanac;
        };
        modules = lib.singleton ( { config, ... }: let
            fileMod = mkFileMod config;
        in {
            config._module.args = {
                pkgs = outer.pkgs;
                nixosCfg = outer.config;
                user = userCfg;
            };

            options = {
                checkout = mkOption {
                    type = types.nullOr (types.strMatching "^/.*");
                    default = null;
                    apply = path:
                        if path == null then null
                        else lib.removeSuffix "/" path;
                };
                files = mkOption {
                    type = types.attrsOf fileMod;
                    default = {};
                };
                home = mkOption {
                    type = types.attrsOf fileMod;
                    default = {};
                };
                xdg = {
                    config = mkOption {
                        type = types.attrsOf fileMod;
                        default = {};
                    };
                    data = mkOption {
                        type = types.attrsOf fileMod;
                        default = {};
                    };
                    cache = mkOption {
                        type = types.attrsOf fileMod;
                        default = {};
                    };
                    state = mkOption {
                        type = types.attrsOf fileMod;
                        default = {};
                    };
                };
                packages = mkOption {
                    type = types.listOf types.package;
                    default = [];
                };
                envvars = mkOption {
                    type = with types;
                        attrsOf <| coercedTo anything toString str;
                    default = {};
                };
                systemd = {
                    units = mkOption {
                        type = types.attrsOf unitDefsType;
                        default = {};
                    };
                    services = mkOption {
                        type = types.attrsOf unitDefsType;
                        default = {};
                    };
                    timers = mkOption {
                        type = types.attrsOf unitDefsType;
                        default = {};
                    };
                    sockets = mkOption {
                        type = types.attrsOf unitDefsType;
                        default = {};
                    };
                    paths = mkOption {
                        type = types.attrsOf unitDefsType;
                        default = {};
                    };
                    targets = mkOption {
                        type = types.attrsOf unitDefsType;
                        default = {};
                    };
                };
            };

            config.files = lib.mkMerge [
                (config.home |> withPrefix userCfg.home)
                (config.xdg.config |> withPrefix userCfg.xdg.config)
                (config.xdg.data |> withPrefix userCfg.xdg.data)
                (config.xdg.cache |> withPrefix userCfg.xdg.cache)
                (config.xdg.state |> withPrefix userCfg.xdg.state)
            ];

            config.xdg.config."environment.d/10-lny.conf" =
                lib.mkIf (config.envvars != {}) {
                    text =
                        config.envvars
                        |> mapAttrsToList (name: value: "${name}=${toString value}")
                        |> concatStringsSep "\n"
                        |> (body: "${body}\n");
                };
        } );
    };

    usersWithLny =
        config.users.users
        |> filterAttrs (_: userCfg: userCfg.lny != null);

    systemdUserFrom = kind: scoped:
        usersWithLny
        |> lib.mapAttrsToList (username: userCfg:
            userCfg.lny.systemd.${kind}
            |> lib.mapAttrs (_: unitMod:
                lib.mkMerge ([ unitMod ] ++ lib.optional scoped {
                    unitConfig.ConditionUser = username;
                })
            )
        )
        |> lib.mkMerge;

    mkBlueprint = username: lnyCfg:
        let
            json = builtins.toJSON {
                version = 1;
                symlinks =
                    lnyCfg.files
                    |> attrValues
                    |> map (entry: { inherit (entry) src dst; });
            };
        in
        pkgs.runCommand "lny-blueprint-${username}.json" {
            inherit json;
            passAsFile = [ "json" ];
        } /*sh*/ ''
            ${lnyExe} --validate --new-blueprint "$jsonPath"
            cp "$jsonPath" "$out"
        '';

in {

    options.users.users = mkOption {
        type = types.attrsOf <| types.submodule ( { config, ... } @ user: {
            options.lny = mkOption {
                type = types.nullOr (mkLnyMod user.config);
                default = null;
            };
            config.packages =
                lib.mkIf (config.lny != null) config.lny.packages;
        } );
    };

    config.systemd.user = {
        units    = systemdUserFrom "units"    false;
        services = systemdUserFrom "services" true;
        timers   = systemdUserFrom "timers"   true;
        sockets  = systemdUserFrom "sockets"  true;
        paths    = systemdUserFrom "paths"    true;
        targets  = systemdUserFrom "targets"  true;
    };

    config.systemd.services =
        usersWithLny
        |> mapAttrs' (username: userCfg: let
            blueprint = mkBlueprint username userCfg.lny;
        in nameValuePair "lny-${username}" {
            description = "lny symlink manager for ${username}";
            wantedBy = [ "multi-user.target" ];
            before = [ "systemd-user-sessions.service" ];
            after = [ "local-fs.target" ];
            stopIfChanged = false;
            serviceConfig = {
                Type = "oneshot";
                User = username;
                WorkingDirectory = "~";
                StateDirectory = "lny/${username}";
                StateDirectoryMode = "0700";
                TimeoutStartSec = "1m";
                RemainAfterExit = true;
                ExecStart = utils.escapeSystemdExecArgs [
                    lnyExe
                    "--new-blueprint" "${blueprint}"
                    "--state" "/var/lib/lny/${username}/state.json"
                ];
            };
        });

}
