{ pkgs, ... }:

{
    systemd.services.tailscaled = {
        environment = {
            TS_DEBUG_FIREWALL_MODE = "auto";
        };
        path = [ pkgs.nftables ];
    };
}
