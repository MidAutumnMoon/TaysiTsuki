{ pkgs, config, lib, almanac, ... }:

let

    caddyCfg = config.services.caddy;
    hostName = config.networking.hostName;

    hostSites =
        almanac.sites
        |> lib.attrValues
        |> builtins.filter (site: site.host == hostName)
        |> map (site: lib.nameValuePair site.fqdn site)
        |> lib.listToAttrs;

    parentZone = fqdn:
        let
            minSubdomainLabels = 3;
            labels = lib.splitString "." fqdn;
        in
        assert lib.assertMsg (builtins.length labels >= minSubdomainLabels)
            "services.caddy.routes: `${fqdn}` must be a subdomain";
        labels |> lib.tail |> lib.concatStringsSep ".";

    renderRoute = fqdn: handlerConfig:
        let
            matcher = "route_${lib.replaceStrings [ "." "-" ] [ "_" "_" ] fqdn}";
            site = hostSites.${fqdn} or { public = false; };
            clientIp = lib.optionalString (!site.public)
                "\n    client_ip private_ranges ${almanac.cidrs.tailnet4}";
        in ''
            @${matcher} {
                host ${fqdn}${clientIp}
            }
            handle @${matcher} {
                ${handlerConfig}
            }
        '';

    routesByZone =
        caddyCfg.routes
        |> lib.attrsToList
        |> lib.groupBy (route: parentZone route.name);

in

{

    options.services.caddy.routes = lib.mkOption {
        type = with lib.types; attrsOf lines;
        default = {};
    };

    config = lib.mkMerge [
        {
            assertions = [
                {
                    assertion = caddyCfg.routes == {} || caddyCfg.enable;
                    message = "services.caddy.routes requires services.caddy.enable = true";
                }
                {
                    assertion = lib.attrNames caddyCfg.routes == lib.attrNames hostSites;
                    message = "services.caddy.routes on ${hostName} (${builtins.toJSON (lib.attrNames caddyCfg.routes)}) must match almanac.sites for ${hostName} (${builtins.toJSON (lib.attrNames hostSites)})";
                }
            ];
        }

        (lib.mkIf caddyCfg.enable {

            # trusted-only machines set this to false and write
            # their own firewall rules
            services.caddy.openFirewall = lib.mkDefault true;

            services.caddy = {
                logFormat = "output stderr";
                package = pkgs.tsuki.caddy;

                globalConfig = ''
                    email acme@418.im

                    # h3 deliberately off: multi-address listeners fail
                    # the quic handshake and append per-address Alt-Svc.
                    # ios caches it, races dead QUIC against working h2,
                    # cancels h2 and renders a blank page
                    servers {
                        protocols h1 h2
                    }
                '';

                # the cloudflare dns plugin resolves via raw cloudflare
                # IPs, so the router firewall must let caddy through.
                # if certs fail to obtain, check for poisoned DNS
                extraConfig = ''
                    (tls_cloudflare) {
                        tls {
                            dns cloudflare {env.CLOUDFLARE_API_TOKEN}
                            # le doesn't support it
                            # key_type ed25519
                        }
                    }
                    (common) {
                        encode zstd gzip
                    }
                '';

                virtualHosts =
                    routesByZone
                    |> lib.mapAttrs' (zone: routes:
                        lib.nameValuePair "*.${zone}" {
                            listenAddresses = [ "::" ];
                            extraConfig = lib.mkMerge [
                                (lib.mkBefore ''
                                    import common
                                    import tls_cloudflare
                                '')
                                (routes
                                    |> map (route: renderRoute route.name route.value)
                                    |> lib.concatStringsSep "\n")
                                # a final handle so an unmatched hostname gets an
                                # explicit 404 instead of the implicit empty 200
                                (lib.mkAfter ''
                                    handle {
                                        respond 404
                                    }
                                '')
                            ];
                        });
            };

            sops.templates."cf-token-envfile".content = ''
                CLOUDFLARE_API_TOKEN=${config.sops.placeholder.token--cloudflare}
            '';

            systemd.services.caddy = {
                wants = [ "network-online.target" ];
                requires = [ "sops-install-secrets.service" ];
                after = [
                    "network-online.target"
                    "sops-install-secrets.service"
                ];
                useHardening = true;
                serviceConfig = {
                    EnvironmentFile =
                        config.sops.templates."cf-token-envfile".path;
                };
                environment =
                    with config.networking.proxy;
                    lib.mkIf ( envVars != {} ) envVars;
            };

        })
    ];

}
