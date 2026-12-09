{ lib, config, ... }:

let

    inherit ( lib )
        mkOption
        types
    ;

    subdirs = config.xdg.subdirs;

    mkSubdirOption = name: default:
        mkOption {
            type = types.addCheck types.str lib.path.subpath.isValid;
            inherit default;
            apply = value:
                value
                |> lib.path.subpath.normalise
                |> lib.removePrefix "./";
            description = ''
                Path relative to $HOME for $XDG_${lib.toUpper name}_HOME.
            '';
        };

    mkUserXdgOption = name: homeDir:
        mkOption {
            type = types.str;
            default = "${homeDir}/${subdirs.${name}}";
            readOnly = true;
            description = ''
                Concrete $XDG_${lib.toUpper name}_HOME path for this user.
            '';
        };

in {

    options.xdg.subdirs = {
        config = mkSubdirOption "config" ".config";
        data = mkSubdirOption "data" ".local/share";
        state = mkSubdirOption "state" ".local/state";
        cache = mkSubdirOption "cache" ".cache";
    };

    options.users.users = mkOption {
        type = types.attrsOf <| types.submodule ( { config, ... }: let
            homeDir = lib.removeSuffix "/" config.home;
        in {
            options.xdg = {
                config = mkUserXdgOption "config" homeDir;
                data = mkUserXdgOption "data" homeDir;
                state = mkUserXdgOption "state" homeDir;
                cache = mkUserXdgOption "cache" homeDir;
            };
        } );
    };

    config.environment.sessionVariables = {
        XDG_CONFIG_HOME = "$HOME/${subdirs.config}";
        XDG_DATA_HOME = "$HOME/${subdirs.data}";
        XDG_STATE_HOME = "$HOME/${subdirs.state}";
        XDG_CACHE_HOME = "$HOME/${subdirs.cache}";
    };

}
