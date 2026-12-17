{ lib, pkgs, almanac, ... }:

let

    tailscaleMagicDns = "100.100.100.100";

    cloakRules =
        almanac.privateDnsRecords
        |> lib.mapAttrsToList (fqdn: addresses: map (address: "=${fqdn} ${address}") addresses)
        |> lib.concatLists
        |> lib.join "\n"
        |> (body: pkgs.writeText "cloaking-rules" "${body}\n");

    forwardingRules = pkgs.writeText "forwarding-rules" ''
        ${almanac.zones.tailnet} ${tailscaleMagicDns}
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
