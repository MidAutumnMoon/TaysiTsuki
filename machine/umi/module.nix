{ lib, config, pkgs, ... }:

{

    #
    # Services
    #

    services.tailscale = {
        enable = true;
        openFirewall = true;
        useRoutingFeatures = "server";
        extraSetFlags = with config.almanac.network; [
            "--advertise-exit-node=false"
            "--advertise-routes=${lan4},${lan6}"
            "--accept-dns=false"
        ];
    };

    # upstream oneshot lacks RemainAfterExit and multi-user.target,
    # causing nixos-rebuild switch to skip extraSetFlags updates
    systemd.services.tailscaled-set = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.RemainAfterExit = true;
    };

    services.caddy.enable = true;
    services.avahi.enable = true;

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
        openssh.authorizedKeys.keys = [ config.almanac.pubkeys.teapot ];
        lny = { imports = lib.listAllModules ../../home; };
    };

    nix.settings.trusted-users = [
        config.users.users."teapot".name
    ];

    nix.settings.substituters = lib.mkAfter [
        "https://cache.numtide.com"
    ];

    nix.settings.trusted-public-keys = lib.mkAfter [
        "niks3.numtide.com-1:DTx8wZduET09hRmMtKdQDxNNthLQETkc/yaX7M4qK0g="
    ];

    security.pam.u2f = {
        enable = true;
        settings = {
            # interactive = true;
            cue = true;
            origin = "pam://tsuki";
            authfile = pkgs.copyPathToStore ./secrets/u2f_keys;
        };
    };

    security.pam.services = {
        login.u2fAuth = true;
        sudo.u2fAuth = true;
    };

    system = {
        tools.nixos-rebuild = {
            enable = true;
            enableRun0Elevation = true;
        };
    };

    #
    # Desktop
    #

    boot.machineId = "4918e038ffe84b618de01b10861eca7f";

    nixpkgs.hostPlatform = "x86_64-linux";

}
