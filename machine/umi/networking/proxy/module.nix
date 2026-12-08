{ lib, pkgs, config, flakes, ... }:

let

    inherit (config.almanac)
        ports
        domains
        apps
    ;

    clashApiAddr = "127.0.0.1:${toString ports.clashApi}";

in {

    disabledModules = [
        "services/networking/sing-box.nix"
    ];

    imports = [
        ./dashboard.nix
        ./sfi.nix
    ];

    sops.secrets =
        let singService = config.systemd.services."sing-box".name; in
        {
            secrets--sing = {
                sopsFile = flakes.self + "/sops/umi/secrets--sing.nix.sops";
                format = "binary";
                restartUnits = [ singService ];
            };
        };

    passthru.singboxAlmanac =
        let
            umiFqdn = "${config.almanac.machines.umi.hostname}.${domains.im_418}";
            noproxy = with lib;
                (apps.homelab // apps.tailnet)
                |> attrValues |> map (val: val.fqdn)
                |> (list: [ umiFqdn ] ++ list ++ [ domains.tailnet "local" ])
                |> concatMapStringsSep " " (v: "\"${v}\"")
                |> (v: "[ ${v} ]");
        in pkgs.writeText "sing-box-almanac.nix" ''
            {
                listenPort = ${toString ports.proxy};
                noproxyDomains = ${noproxy};
                clashApiAddr = "${clashApiAddr}";

                # :: string -> path
                geositeDataOf = name:
                    let pkg = "${pkgs.sing-geosite}"; in
                    let dir = "''${pkg}/share/sing-box/rule-set"; in
                    "''${dir}/geosite-''${name}.srs";

                # :: string -> path
                geoipDataOf = name:
                    let pkg = "${pkgs.sing-geoip}"; in
                    let dir = "''${pkg}/share/sing-box/rule-set"; in
                    "''${dir}/geoip-''${name}.srs";
            }
            # vim: ft=nix:
        '';

    systemd.services."sing-box" = {
        path = [
            config.nix.package
            pkgs.tsuki.sing-box
        ];
        script = /* sh */ ''
            conf="$RUNTIME_DIRECTORY/config.json"
            nix-instantiate \
                --eval --strict --json \
                --arg "almanacFile" "${config.passthru.singboxAlmanac}" \
                --arg "secretsFile" "$CREDENTIALS_DIRECTORY/private_secrets" \
                "${./policy.nix}" \
            > "$conf"
            # restart stops the old listener before the new
            # ExecStart, so this cannot prevent downtime; it turns
            # config errors into a clean unit failure instead of an
            # exec crash-loop
            sing-box check --config "$conf"
            exec sing-box run \
                --directory "$STATE_DIRECTORY" \
                --config "$conf"
        '';
        serviceConfig = {
            StateDirectory = "sing-box";
            RuntimeDirectory = "sing-box";
            CacheDirectory = "sing-box";
            LoadCredential =
                let inherit (config.sops) secrets; in
                [ "private_secrets:${secrets.secrets--sing.path}" ];
            DynamicUser = true;
            Nice = -10;
            Restart = "on-failure";
            RestartSec = "2s";
        };
        # nss-systemd synthesizes the DynamicUser's passwd entry only
        # while the unit is registered, so home lookups race it and
        # intermittently fail ("cannot determine user's home
        # directory"): explicit homes skip the lookup
        environment = {
            HOME = "%S/sing-box";
            XDG_CACHE_HOME = "%C";
            XDG_STATE_HOME = "%S/sing-box";
        };
        wantedBy = [ "multi-user.target" ];
        requires = [ "sops-install-secrets.service" ];
        after = [
            "network-online.target"
            "dnscrypt-proxy.service"
            "sops-install-secrets.service"
        ];
        wants = [ "network-online.target" ];
    };

}
