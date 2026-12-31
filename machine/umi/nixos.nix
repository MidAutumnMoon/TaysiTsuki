{ lib, pkgs, ... }:

{

    imports = [
        ./boot.nix
        ./environment.nix
        ./filesystems.nix
        ./hardware.nix
        ./networking/nixos.nix
        ./programs/nix-ld.nix
        ./services/flatpak.nix
        ./services/magpie.nix
        ./services/navidrome.nix
        # ./services/peerbanhelper.nix
        ./services/rclone.nix
        ./services/scx.nix
        ./services/sillytavern.nix
        ./services/tailscale.nix
        ./services/udev.nix
        ./services/userborn.nix
        ./systemd.nix
    ];

    services.caddy.enable = true;
    services.avahi.enable = true;

    nix.settings.substituters = lib.mkAfter [
        "https://cache.numtide.com?priority=41"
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

    #
    # Desktop
    #

    boot.machineId = "4918e038ffe84b618de01b10861eca7f";

    nixpkgs.hostPlatform = "x86_64-linux";

}
