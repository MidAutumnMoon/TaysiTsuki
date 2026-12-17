{ config, lib, pkgs, almanac, ... }:

let

    inherit (almanac) zones cidrs;

    policy = {
        log = {
            level = "info";
            timestamp = true;
        };
        http_clients = [
            { tag = "direct-http"; }
        ];
        dns = {
            servers = [
                {
                    tag = "local";
                    type = "https";
                    server = "223.5.5.5";
                }
                {
                    tag = "remote";
                    type = "https";
                    server = "1.1.1.1";
                    detour = "home-proxy";
                }
                {
                    tag = "ts-dns";
                    type = "tailscale";
                    endpoint = "ts-ep";
                    accept_default_resolvers = false;
                    accept_search_domain = true;
                }
            ];
            rules = [
                {
                    preferred_by = "ts-dns";
                    server = "ts-dns";
                }
                {
                    domain_suffix = [
                        zones.tailnet
                        zones.im418
                    ];
                    server = "ts-dns";
                }
                {
                    rule_set = "geosite-cn";
                    server = "local";
                }
            ];
            final = "remote";
            optimistic = true;
        };
        endpoints = [
            {
                type = "tailscale";
                tag = "ts-ep";
                hostname = "iphone-sfi";
                accept_routes = true;
                advertise_tags = [ "tag:phone" ];
            }
        ];
        inbounds = [
            {
                type = "tun";
                tag = "tun-in";
                address = [
                    "172.19.0.1/30"
                    "fdfe:dcba:9876::1/126"
                ];
                auto_route = true;
            }
        ];
        outbounds = [
            {
                type = "socks";
                tag = "home-proxy";
                server = almanac.hosts.umi.ipv4;
                server_port = almanac.ports.umi.proxy;
                udp_over_tcp = true;
                detour = "ts-ep";
            }
            {
                type = "direct";
                tag = "direct";
            }
        ];
        route = {
            rules = [
                { action = "sniff"; }
                {
                    protocol = "dns";
                    action = "hijack-dns";
                }
                {
                    ip_cidr = [
                        cidrs.tailnet4
                        cidrs.tailnet6
                        cidrs.lan4
                        cidrs.lan6
                    ];
                    outbound = "ts-ep";
                }
                {
                    ip_is_private = true;
                    outbound = "direct";
                }
                {
                    rule_set = [
                        "geosite-cn"
                        "geoip-cn"
                    ];
                    outbound = "direct";
                }
            ];
            rule_set = [
                {
                    tag = "geosite-cn";
                    type = "remote";
                    format = "binary";
                    url = "https://testingcf.jsdelivr.net/gh/SagerNet/sing-geosite@rule-set/geosite-cn.srs";
                }
                {
                    tag = "geoip-cn";
                    type = "remote";
                    format = "binary";
                    url = "https://testingcf.jsdelivr.net/gh/SagerNet/sing-geoip@rule-set/geoip-cn.srs";
                }
            ];
            final = "home-proxy";
            default_domain_resolver = "local";
        };
        experimental = {
            cache_file.enabled = true;
        };
    };

    sfiWebroot = pkgs.linkFarm "sfi-webroot" {
        "sfi.json" = config.passthru.sfi-config;
    };

in {

    passthru.sfi-config =
        pkgs.runCommandLocal "sfi-config.json" {
            json = builtins.toJSON policy;
            passAsFile = [ "json" ];
        } /*sh*/ ''
            ${lib.getExe pkgs.jq} . "$jsonPath" > "$out"
            ${lib.getExe pkgs.tsuki.sing-box} check --config "$out"
        '';

    services.caddy.routes.${almanac.sites.proxy.fqdn} = ''
        handle /sfi.json {
            root * ${sfiWebroot}
            header Content-Type "application/json; charset=utf-8"
            file_server
        }
        handle {
            respond 404
        }
    '';

}
