{ config, pkgs, ... }:

{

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

}
