{ config, lib, almanac, ... }:

let

    port = 9103;
    domain = almanac.zones.im418;
    fqdn = "pds.${domain}";

in

{

    services.bluesky-pds = {
        enable = true;
        settings = {
            PDS_PORT = port;
            PDS_HOSTNAME = fqdn;
            PDS_CRAWLERS = lib.concatStringsSep "," [
                "https://bsky.network"
                "https://relay.fire.hose.cam"
                "https://relay.upcloud.world"
            ];

        };
        environmentFiles = [ config.sops.secrets.pds.path ];
    };

    sops.secrets."pds" = {
        sopsFile = ./pds;
        format = "binary";
    };

    systemd.services.bluesky-pds =
        let
            sops = config.systemd.services
                .sops-install-secrets.name;
        in {
            bindsTo = [ sops ];
            after = [ sops ];
            serviceConfig.Environment = [
                # N.B. Reading through pds source code,
                # multiple domains can be set, separated by commas.
                #
                # N.B. Each domain start with ".", may change in future.
                "PDS_SERVICE_HANDLE_DOMAINS=.${domain}"
            ];
        };

    # TODO: better handle username
    services.caddy.routes.${fqdn} = ''
        reverse_proxy http://localhost:${toString port}
    '';
}
