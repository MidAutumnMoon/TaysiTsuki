{ config, almanac, ... }:

let

    ports = almanac.ports.umi;
    
    srvMnt = config.fileSystems."/srv".mountPoint;
    srvPool = "${srvMnt}/Pool";

in {

    services.navidrome = {
        enable = true;
        openFirewall = false;
        settings = {
            # seems reasonable
            EnableInsightsCollector = true;
            Address = "127.0.0.1";
            Port = ports.navidrome;
            MusicFolder = "${srvPool}/Music";
            # default but without "albumartistid"
            PID.Album = "musicbrainz_albumid|album,albumversion,releasedate";
            Plugins.Enabled = false;
        };
    };

    systemd.services.navidrome = {
        unitConfig.WantsMountsFor = [ srvMnt ];
        # For multi-library setup
        serviceConfig.BindReadOnlyPaths = [ srvMnt ];
    };

    services.caddy.routes.${almanac.sites.navidrome.fqdn} = ''
        reverse_proxy http://127.0.0.1:${toString ports.navidrome}
    '';

}
