{
    # :: path
    # :: path
    almanacFile,
    secretsFile,
}:

# plaintext policy; the encrypted secrets file carries the
# commercial outbounds and the clash api secret. node tags are
# duplicated between the two on purpose: `sing-box check`
# validates schema only, and the nodeTags lookups make tag drift
# fail at evaluation

let

    inherit (builtins)
        attrValues
        listToAttrs
    ;

    almanac = import almanacFile;
    secrets = import secretsFile;

    # :: string -> ( string -> path ) -> string -> rule_set object
    mkRuleset = prefix: dataOf: name: {
        tag = "${prefix} ${name}";
        type = "local";
        format = "binary";
        path = dataOf name;
    };

    # :: string -> ( string -> path ) -> [ string ] -> [ rule_set object ]
    mkRulesets = prefix: dataOf: names:
        map (mkRuleset prefix dataOf) names;

    # :: { tag :: string } -> string
    getTags = map (o: o.tag);

    flatten = val: with builtins;
        if isList val
        then concatMap (v: flatten v) val
        else [ val ];

    __nodes = secrets.outbounds;
    nodeByName = listToAttrs <| map (o: { name = o.tag; value = o; }) __nodes;

    # :: [ string ] -> [ tag ]
    nodeTags = names: map (name: nodeByName.${name}.tag) names;

in rec {

    log = {
        level = "info";
        timestamp = false;
    };

    experimental = {
        cache_file.enabled = true;
        clash_api = {
            external_controller = almanac.clashApiAddr;
            secret = secrets.clash_api_secret;
        };
    };

    __dnsServers = {
        local = {
            tag = "DNS Local";
            type = "udp";
            server = "127.0.0.1";
            server_port = 53;
        };
        cloudflare = {
            tag = "DNS Cloudflare";
            type = "https";
            server = "cloudflare-dns.com";
            domain_resolver.server = __dnsServers.local.tag;
            detour = __groups.proxy.tag;
        };
    };

    dns.servers = attrValues __dnsServers;

    dns.rules = [
        {
            domain_suffix = almanac.noproxyDomains;
            rule_set = getTags <| __geositeRuleset.china;
            disable_cache = true;
            server = __dnsServers.local.tag;
        }
    ];

    dns.final = __dnsServers.cloudflare.tag;

    __inbounds = {
        main = {
            type = "mixed";
            tag = "Inbound Main";
            listen = "::";
            listen_port = almanac.listenPort;
            reuse_addr = true;
        };
    };

    inbounds = attrValues __inbounds;

    __outs = {
        direct = {
            type = "direct";
            tag = "Outbound Direct";
            domain_resolver = {
                server = __dnsServers.local.tag;
                strategy = "prefer_ipv4";
                disable_cache = true;
            };
        };
    } // nodeByName;

    __groups = {
        proxy = {
            type = "selector";
            tag = "Proxy";
            outbounds = with __groups; getTags [
                proxy_japan
                proxy_europe
                proxy_us
                proxy_all_outbounds
                proxy_hz_upload
            ];
        };

        proxy_japan = {
            type = "selector";
            tag = "Proxy JP";
            outbounds = nodeTags [
                "Backwave JP"
                "Backwave JP Naive"
                "Backwave JP IPv4"
                "Backwave JP Naive IPv4"
            ];
        };

        proxy_europe = {
            type = "selector";
            tag = "Proxy EU";
            outbounds = nodeTags [
                "Nube DE Opt"
                "Nube DE Opt IPv4"
                "Nube DE Opt IPv4 Hy2"
            ];
        };

        proxy_us = {
            type = "selector";
            tag = "Proxy US";
            # the first member is the selector default and must be
            # dual-stack: an ipv6-only default cannot dial ipv4
            outbounds = nodeTags [
                "Backwave US Lax"
                "Backwave US Lax Hy2"
                "Backwave US Lax IPv4 Hy2"
                "Backwave US IPv6 Only"
                "Backwave US IPv6 Only Hy2"
                "NNC US"
                "NNC US Naive"
            ];
        };

        proxy_hz_upload = {
            type = "selector";
            tag = "Proxy Storage Box Upload";
            outbounds = (nodeTags [
                "Backwave US Lax"
                "Backwave US Lax Hy2"
                "Backwave JP"
                "Backwave JP Naive"
                "Backwave JP IPv4"
                "Backwave JP Naive IPv4"
            ]) ++ [ "Outbound Direct" ];
        };

        proxy_all_outbounds = {
            type = "selector";
            tag = "Proxy All Outbounds";
            outbounds = getTags __nodes;
        };
    };

    outbounds = attrValues <| __outs // __groups;

    # rule-set downloads ride the proxy because github raw is
    # unreachable directly from cn
    __ruleSetHttp = {
        detour = __groups.proxy.tag;
    };

    __3pRuleset = {
        skk = {
            tag = "Ruleset SKK Blocklist";
            type = "remote";
            url = "https://ruleset.skk.moe/sing-box/domainset/reject.json";
            http_client = __ruleSetHttp;
        };
        antiAD = {
            tag = "Ruleset anti-AD Blocklist";
            type = "remote";
            url = "https://raw.githubusercontent.com/privacy-protection-tools/anti-ad.github.io/master/docs/anti-ad-sing-box.srs";
            http_client = __ruleSetHttp;
        };
    };

    __geositeRuleset = {
        china = mkRulesets "Geosite" almanac.geositeDataOf [
            "alibaba"
            "baidu"
            "bilibili"
            "jd"
            "smzdm"
            "steam@cn"
            "tencent"
            "qiniu"
            "zhihu"
            "volcengine"
            "lark"
            "qcloud"
            "ucloud"
            "category-netdisk-cn"
            "category-cdn-cn"
            "huaweicloud"
        ];
        japan = mkRulesets "Geosite" almanac.geositeDataOf [
            "dlsite"
            "pixiv"
            "dmm"
        ];
        manual_select = mkRulesets "Geosite" almanac.geositeDataOf [
            "ehentai"
        ];
    };

    __geoipRuleset = {
        cn = mkRuleset "Geoip" almanac.geoipDataOf "cn";
    };

    route = {
        final = __groups.proxy.tag;
        # outbound server addresses must never resolve through a
        # detoured server. a node domain resolved by the doh that
        # detours through that node is a cycle sing-box rejects
        # on every cold dial ("DNS query loopback in transport"),
        # so the default is the plain local server
        default_domain_resolver = __dnsServers.local.tag;
    };

    route.rule_set =
        flatten ( attrValues <| __3pRuleset // __geositeRuleset )
        ++ attrValues __geoipRuleset;

    route.rules = [
        {
            action = "sniff";
            timeout = "1s";
        }

        {
            rule_set = [
                __3pRuleset.skk.tag
                __3pRuleset.antiAD.tag
            ];
            domain_suffix = [
                "jddebug.com"
            ];
            action = "reject";
        }

        {
            ip_cidr = [
                "fd7a:115c:a1e0::/48"
                "100.64.0.0/10"
            ];
            outbound = __outs.direct.tag;
        }
        {
            ip_is_private = true;
            outbound = __outs.direct.tag;
        }
        {
            domain_suffix = almanac.noproxyDomains;
            outbound = __outs.direct.tag;
        }

        {
            rule_set = getTags <| __geositeRuleset.manual_select;
            outbound = __groups.proxy_all_outbounds.tag;
        }
        {
            domain_suffix = [
                "your-storagebox.de"
            ];
            outbound = __groups.proxy_hz_upload.tag;
        }

        {
            rule_set = getTags <| __geositeRuleset.china;
            domain_suffix = [
                ".cn"
                "xiachufang.com"
                "chiphell.com"
                "modelscope.net"
                "zkobjects.com"
                "antdigital.com"
            ];
            outbound = __outs.direct.tag;
        }

        {
            rule_set = getTags <| __geositeRuleset.japan;
            domain_suffix = [ ".jp" ];
            outbound = __groups.proxy_japan.tag;
        }

        # bare-ip flows belong on the dual-stack default (final)
        {
            domain_suffix = [
                "f95zone.to"
                "coverartarchive.org"
            ];
            outbound = __groups.proxy_us.tag;
        }

        {
            rule_set = [ __geoipRuleset.cn.tag ];
            outbound = __outs.direct.tag;
        }
    ];

}
|> (val: with builtins; {
    attr = val;
    names =
        filter ( n: ( match "^__.*" n ) == [] )
        <| attrNames val;
})
|> (val: with val;
    builtins.removeAttrs attr names)

# vim: ft=nix:nowrap:
