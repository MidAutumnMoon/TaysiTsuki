{ lib, modulesPath, ... }:

{

    imports = [
        (modulesPath + "/profiles/qemu-guest.nix")
        ./boot.nix
        ./filesystem.nix
        ./networking.nix
        ./services/caddy.nix
        ./services/dufs.nix
        ./services/qbittorrent.nix
        ./services/slskd.nix
        ./services/tailscale.nix
        ./services/userborn.nix
    ];

    fonts.fontconfig.enable = false;
    documentation.man.enable = false;

    boot.machineId = "76b74e865ccb465e97070c85bf39b1c2";
    system.etc.overlay.mutable = lib.mkForce true;

}
