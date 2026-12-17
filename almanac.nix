{ lib }:

let

    zones = {
        im418   = "418.im";
        tailnet = "fin-orfe.ts.net";
    };

    im418Fqdn = subdomain: "${subdomain}.${zones.im418}";
    private   = host: fqdn: { inherit host fqdn; public = false; };
    public    = host: fqdn: { inherit host fqdn; public = true;  };

    keys.teapot =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEyX4qdUuwPEqQa+QaR8/0MubpfB9rHbpGAH+yEM9kxM me@418.im";

    cidrs = {
        lan4     = "10.0.1.0/24";
        lan6     = "fda1:ac04:d4f6::/64";
        tailnet4 = "100.64.0.0/10";
        tailnet6 = "fd7a:115c:a1e0::/48";
    };

    hosts = {
        # OpenWrt gateway; declared here for private DNS cloaking.
        router = {
            fqdn = im418Fqdn "router";
            ipv4 = "10.0.1.1";
        };
        umi = {
            fqdn = im418Fqdn "umi";
            ipv4 = "10.0.1.30";
            ipv6 = "fda1:ac04:d4f6:0:4af3:17ff:fe19:6f16";
        };
        uk-01 = {
            ipv4 = "100.111.77.92";
            ipv6 = "fd7a:115c:a1e0::c201:4d60";
        };
    };

    ports = {
        umi = {
            magpieGateway = 3425;
            magpieWeb     = 3430;
            proxy         = 7890;
            clashApi      = 9097;
            navidrome     = 9100;
            sillytavern   = 9108;
        };
        uk-01 = {
            qbittorrent      = 9094;
            qbittorrentWebui = 9095;
            slskd            = 9106;
            slskdWebui       = 9107;
            dufs             = 9109;
        };
    };

    sites = {
        proxy          = private "umi"   (im418Fqdn "proxy");
        clashDashboard = private "umi"   (im418Fqdn "clash");
        navidrome      = private "umi"   (im418Fqdn "music");
        sillytavern    = private "umi"   (im418Fqdn "tv");
        magpie         = private "umi"   (im418Fqdn "gate");
        slskd          = private "uk-01" (im418Fqdn "slskd");

        dufs           = public  "uk-01" (im418Fqdn "td");
        qbittorrent    = public  "uk-01" (im418Fqdn "2qbit");
    };

    duplicatesBy = keyOf: valueOf: items:
        items
        |> lib.groupBy keyOf
        |> lib.filterAttrs (_: entries: builtins.length entries > 1)
        |> lib.mapAttrs (_: map valueOf);

    duplicatePorts =
        ports
        |> lib.mapAttrs (_: portMap:
            duplicatesBy (entry: toString entry.value) (entry: entry.name) (lib.attrsToList portMap)
        )
        |> lib.filterAttrs (_: duplicates: duplicates != {});

    unknownHosts =
        (lib.attrNames ports ++ map (site: site.host) (lib.attrValues sites))
        |> builtins.filter (hostName: !(hosts ? ${hostName}));

    duplicateFqdns =
        (hosts
            |> lib.filterAttrs (_: host: host ? fqdn)
            |> lib.mapAttrsToList (name: host: { owner = "hosts.${name}"; inherit (host) fqdn; }))
        ++ (sites
            |> lib.mapAttrsToList (name: site: { owner = "sites.${name}"; inherit (site) fqdn; }))
        |> duplicatesBy (entry: entry.fqdn) (entry: entry.owner);

    addressesOf = host: [ host.ipv4 ] ++ lib.optional (host ? ipv6) host.ipv6;

    privateDnsRecords =
        (hosts
            |> lib.filterAttrs (_: host: host ? fqdn)
            |> lib.mapAttrs' (_: host: lib.nameValuePair host.fqdn (addressesOf host)))
        // (sites
            |> lib.filterAttrs (_: site: !site.public)
            |> lib.mapAttrs' (_: site: lib.nameValuePair site.fqdn (addressesOf hosts.${site.host})));

in

assert lib.assertMsg (duplicatePorts == {})
    "almanac: duplicate ports: ${builtins.toJSON duplicatePorts}";
assert lib.assertMsg (unknownHosts == [])
    "almanac: unknown hosts referenced: ${builtins.toJSON unknownHosts}";
assert lib.assertMsg (duplicateFqdns == {})
    "almanac: duplicate FQDNs: ${builtins.toJSON duplicateFqdns}";

{
    inherit
        keys
        zones
        cidrs
        hosts
        ports
        sites
        privateDnsRecords
    ;
}
