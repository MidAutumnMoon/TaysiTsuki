{ pkgs, almanac, ... }:

{

    services.caddy.routes.${almanac.sites.clashDashboard.fqdn} = ''
        handle_path /api* {
            reverse_proxy http://127.0.0.1:${toString almanac.ports.umi.clashApi}
        }
        root * ${pkgs.tsuki.metacubexd}
        file_server
    '';

}
