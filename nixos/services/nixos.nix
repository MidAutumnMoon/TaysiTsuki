{

    imports = [
        ./avahi.nix
        ./caddy.nix
        ./journald.nix
        ./openssh.nix
        ./resolved.nix
        ./tailscale.nix
        ./udev.nix
    ];

    services = {
        dbus.implementation = "broker";
        vnstat.enable = true;
        userborn.enable = true;
    };

}
