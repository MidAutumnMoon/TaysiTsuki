{ config, almanac, ... }:

{

    imports = [
        ./fcitx5/nixos.nix
        ./fish/nixos.nix
        ./niri/nixos.nix
        ./pipewire/nixos.nix
        ./psd/nixos.nix
        ./steam/nixos.nix
        ./xremap/nixos.nix
    ];

    #
    # Programs
    #

    programs.direnv = {
        enable = true;
        settings = {
            global.warn_timeout = "10s";
            global.strict_env = true;
        };
    };

    #
    # Users
    #

    users.users."teapot" = {
        isNormalUser = true;
        extraGroups = [
            "wheel"
            config.hardware.i2c.group
        ];
        uid = 1000;
        password = "Moon";
        openssh.authorizedKeys.keys = [ almanac.keys.teapot ];
        lny = { imports = [ ./user.nix ]; };
    };

    nix.settings.trusted-users = [
        config.users.users."teapot".name
    ];

    system = {
        tools.nixos-rebuild = {
            enable = true;
            enableRun0Elevation = true;
        };
    };

}
