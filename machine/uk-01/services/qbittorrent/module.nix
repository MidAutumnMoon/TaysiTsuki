{ config, lib, pkgs, almanac, ... }:

let

    ports = almanac.ports.uk-01;

    downloadDir = "/srv/download";

    usersCfg = config.users.users;
    groupsCfg = config.users.groups;

in {

    users = {
        users."qbit" = {
            group = groupsCfg.qbit.name;
            isSystemUser = true;
        };
        groups."qbit" = {};
    };

    systemd.services."mkdir-torrent" = {
        unitConfig = {
            ConditionPathExists = "!${downloadDir}";
        };
        serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
        };
        script = ''
            mkdir -pv -m 0755 ${downloadDir}
            chown -R \
                ${usersCfg.qbit.name}:${groupsCfg.qbit.name} \
                ${downloadDir}
        '';
    };

    systemd.services."qbittorrent" = {
        description = "qbittorrent daemon";
        after = [
            "network-online.target"
            "nss-lookup.target"
            "mkdir-torrent.service"
        ];
        requires = [ "mkdir-torrent.service" ];
        wants = [ "network-online.target" ];
        wantedBy = [ "multi-user.target" ];
        serviceConfig = rec {
            Type = "simple";
            User = usersCfg.qbit.name;
            Group = groupsCfg.qbit.name;
            ExecStart = ''
                "${lib.getExe pkgs.qbittorrent-nox}" \
                    --confirm-legal-notice \
                    --torrenting-port="${toString ports.qbittorrent}" \
                    --webui-port="${toString ports.qbittorrentWebui}" \
                    --profile="${WorkingDirectory}"
            '';
            StateDirectory = "qbittorrent";
            WorkingDirectory = "%S/${StateDirectory}";
            SystemCallFilter = "@system-service";
            AmbientCapabilities = [ "CAP_NET_RAW" ];
            ReadWritePaths = [ downloadDir ];
            UMask = lib.mkForce "0007";
        };
        useHardening = true;
    };

    networking.firewall = {
        allowedTCPPorts = [ ports.qbittorrent ];
        allowedUDPPorts = [ ports.qbittorrent ];
    };

    services.caddy.routes.${almanac.sites.qbittorrent.fqdn} = ''
        basic_auth {
            {env.DOWNLOAD_AUTH_NAME} {env.DOWNLOAD_AUTH_PASSWD}
        }
        reverse_proxy http://localhost:${toString ports.qbittorrentWebui}
    '';

    sops.secrets = {
        "qbittorrent--basicauth_name" = { };
        "qbittorrent--basicauth_passwd" = { };
    };

    sops.templates."download-auth-creds".content =
        let
            ph = config.sops.placeholder;
        in
        ''
            DOWNLOAD_AUTH_NAME=${ph."qbittorrent--basicauth_name"}
            DOWNLOAD_AUTH_PASSWD=${ph."qbittorrent--basicauth_passwd"}
        '';

    systemd.services.caddy = {
        serviceConfig = {
            EnvironmentFile =
                config.sops.templates."download-auth-creds".path;
        };
    };
}
