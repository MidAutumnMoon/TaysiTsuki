{ lib, config, pkgs, ... }:

let

    umi = config.almanac.machines.umi;
    umiFqdn = with config.almanac.domains; "${umi.hostname}.${im_418}";

    cloakRules =
        let
            localApps = with config.almanac.apps; homelab // tailnet;
            line = app: addr: "=${app.fqdn} ${addr}";
            # umi-aliased apps carry umi's addresses directly:
            # upstream resolvers cannot see umi's names
            appLines = app:
                if app.cname == umiFqdn then
                    map (line app) [ umi.static_ip umi.static_ip6 ]
                else
                    lib.optional (app.ip != null) (line app app.ip)
                    ++ lib.optional (app.ip6 != null) (line app app.ip6);
            machineLines =
                map (ip: "=${umiFqdn} ${ip}") [ umi.static_ip umi.static_ip6 ];
            lines = machineLines ++ (
                localApps
                |> lib.attrValues
                |> map appLines
                |> lib.concatLists);
        in pkgs.writeText "cloaking-rules" ''
            ${lib.join "\n" lines}
        '';

    forwardingRules = pkgs.writeText "forwarding-rules" ''
        ${config.almanac.domains.tailnet} 100.100.100.100
    '';

in

{

    services.dnscrypt-proxy = {
        enable = true;
        upstreamDefaults = false;
        package = pkgs.tsuki.dnscrypt;
        settings = rec {
            listen_addresses = [ "[::]:53" ];
            server_names = lib.attrNames static;
            static = {
                "doh-pub".stamp =
                    "sdns://AgcAAAAAAAAAAAAHZG9oLnB1YgovZG5zLXF1ZXJ5";
                "alidns".stamp =
                    "sdns://AgcAAAAAAAAAAAAOZG5zLmFsaWRucy5jb20KL2Rucy1xdWVyeQ";
            };
            bootstrap_resolvers = [ "223.5.5.5:53" ];
            netprobe_address = "223.5.5.5:53";
            blocked_names.blocked_names_file =
                "${pkgs.tsuki.adblocklist}/blocklist-dnscrypt.txt";
            # cloak_ttl is top-level, unlike
            # blocked_names' nesting
            cloaking_rules = "${cloakRules}";
            cloak_ttl = 60;
            forwarding_rules = "${forwardingRules}";
            # sinks .local etc.; the Go default is false and
            # upstreamDefaults = false skips the example config
            block_undelegated = true;
        };
    };

}
