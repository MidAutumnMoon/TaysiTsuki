{ config, ... }:

let

    inherit (config.almanac) network;

in {

    networking = with config; {
        hostName = almanac.machines.umi.hostname;
        proxy.default = "http://localhost:${toString almanac.ports.proxy}";
        useDHCP = false;
        resolvconf.enable = false;

        firewall.extraInputRules =
            let
                inherit (network) lan4 lan6 tailnet4 tailnet6;
                tsIface = services.tailscale.interfaceName;
                # tcp only for proxy: SOCKS5 UDP associate stays unexposed
                tcpPorts = "22, 53, 80, 443, ${toString almanac.ports.proxy}";
            in ''
                iifname "enp2s0" ip saddr ${lan4} tcp dport { ${tcpPorts} } counter accept
                iifname "enp2s0" ip6 saddr ${lan6} tcp dport { ${tcpPorts} } counter accept
                iifname "enp2s0" ip saddr ${lan4} udp dport 53 counter accept
                iifname "enp2s0" ip6 saddr ${lan6} udp dport 53 counter accept

                iifname "${tsIface}" ip saddr ${tailnet4} tcp dport { ${tcpPorts} } counter accept
                iifname "${tsIface}" ip6 saddr ${tailnet6} tcp dport { ${tcpPorts} } counter accept
                iifname "${tsIface}" ip saddr ${tailnet4} udp dport 53 counter accept
                iifname "${tsIface}" ip6 saddr ${tailnet6} udp dport 53 counter accept
            '';
    };

    environment.etc."resolv.conf".text = ''
        nameserver 127.0.0.1
        nameserver ::1
        options edns0
    '';

    services.resolved.enable = false;

    systemd.network.networks."10-enp2s0" = {
        name = "enp2s0";
        DHCP = "yes";
        dhcpV4Config.UseDNS = false;
        dhcpV6Config.UseDNS = false;
        ipv6AcceptRAConfig.UseDNS = false;
    };

    services.caddy.openFirewall = false;
    services.openssh.openFirewall = false;

}
