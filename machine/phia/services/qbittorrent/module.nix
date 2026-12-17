{ config, lib, pkgs, utils, almanac, ... }:

let

    torrentDir =
        config.fileSystems."/srv/torrent".mountPoint;

    torrentDirMountUnit =
        "${utils.escapeSystemdPath torrentDir}.mount";

    fileshareUser =
        config.users.users."fileshare".name;

    torrentPort = 9094;
    webuiPort = 9095;
    fqdn = "qbit.${almanac.zones.im418}";

in

{

    systemd.services."qbittorrent" = {
        description = "qbittorrent daemon";
        after = [
            "network-online.target"
            "nss-lookup.target"
            torrentDirMountUnit
        ];
        wants = [
            "network-online.target"
            torrentDirMountUnit
        ];
        wantedBy = [ "multi-user.target" ];
        serviceConfig = rec {
            Type = "simple";
            User = fileshareUser;
            Group = "users";
            ExecStart = /*bash*/ ''
                "${lib.getExe pkgs.qbittorrent-nox}" \
                    --confirm-legal-notice \
                    --torrenting-port="${toString torrentPort}" \
                    --webui-port="${toString webuiPort}" \
                    --profile="${WorkingDirectory}"
            '';
            StateDirectory = "qbittorrent";
            WorkingDirectory = "%S/${StateDirectory}";
            SystemCallFilter = "@system-service ~@privileged";
            AmbientCapabilities = [ "CAP_NET_RAW" ];
            ReadWritePaths = [ torrentDir ];
        };
        useHardening = true;
    };

    networking.firewall = {
        allowedTCPPorts = [ torrentPort ];
        allowedUDPPorts = [ torrentPort ];
    };

    services.caddy.routes.${fqdn} = ''
        reverse_proxy http://localhost:${toString webuiPort}
    '';

    systemd.services."empty-torrent-recycle-bin" = {
        description = "Empty ${torrentDir} recycle bin";
        script = /* bash */ ''
            declare -r RecycleBin="${torrentDir}/.recycle"
            declare -r EmptyDir="$( mktemp -d )"
            echo "Start empty recycle bin"
            if [[ -d "$RecycleBin" ]]; then
                # N.B. / after dirs
                rsync -rvP --delete "$EmptyDir/" "$RecycleBin/"
            fi
            echo "Finish empty recycle bin"
        '';
        startAt = "daily";
        path = [ pkgs.rsync ];
    };

    systemd.timers."empty-torrent-recycle-bin" = {
        timerConfig.Persistent = true;
    };

}
