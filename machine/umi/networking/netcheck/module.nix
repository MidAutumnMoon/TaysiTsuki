{ lib, config, pkgs, ... }:

let

    inherit (config.almanac)
        apps
        machines
        domains
        network
    ;

    umi = machines.umi;
    umiFqdn = "${umi.hostname}.${domains.im_418}";
    umiTailnetFqdn = "${umi.hostname}.${domains.tailnet}";

    expected =
        let
            appAddr = app:
                if app.cname == umiFqdn then umi.static_ip else app.ip;
        in
            [
                "${umiFqdn} ${umi.static_ip}"
                "${umiTailnetFqdn} ${umi.tailnet_ip}"
            ]
            ++ (
                ( with apps; homelab // tailnet )
                |> lib.attrValues
                |> lib.map (app: "${app.fqdn} ${appAddr app}")
            );

    netcheck = pkgs.writeShellApplication {
        name = "netcheck";
        runtimeInputs = with pkgs; [
            gawk
            jq
            tailscale
        ];
        text = /*sh*/ ''
            fail=0

            check() {
                local name=$1 detail=$2
                shift 2
                if "$@" >/dev/null 2>&1; then
                    echo "PASS: $name ($detail)"
                else
                    echo "FAIL: $name ($detail)"
                    fail=1
                fi
            }

            ns=$(
                { awk '/^nameserver[[:space:]]+/ { print $2 }' /etc/resolv.conf || true; } \
                    | xargs
            )
            check "resolv.conf points to loopback only" "got: ''${ns:-none}" \
                [ "$ns" = "127.0.0.1 ::1" ]

            while read -r fqdn ip; do
                [ -n "$fqdn" ] || continue
                got=$(
                    { getent ahostsv4 "$fqdn" || true; } \
                        | awk 'NR == 1 { print $1 }'
                )
                check "$fqdn resolves" "expected $ip, got ''${got:-none}" \
                    [ "$got" = "$ip" ]
            done <<EOF
            ${lib.join "\n" expected}
            EOF

            # Self.AllowedIPs is this node's routes in the netmap;
            # this tailscale version has no AdvertisedRoutes field
            ts=$(tailscale status --json || true)
            state=$(jq -r '.BackendState // empty' <<<"$ts" || true)
            check "tailscale backend is running" "state: $state" \
                [ "$state" = "Running" ]
            allowed=$(jq -r '.Self.AllowedIPs // [] | join(", ")' <<<"$ts")
            check "lan4 subnet route approved" "Self.AllowedIPs: $allowed" \
                jq -e '(.Self.AllowedIPs // []) | index("${network.lan4}")' <<<"$ts"
            check "lan6 subnet route approved" "Self.AllowedIPs: $allowed" \
                jq -e '(.Self.AllowedIPs // []) | index("${network.lan6}")' <<<"$ts"
            check "exit node disabled" "Self.AllowedIPs: $allowed" \
                jq -e '((.Self.AllowedIPs // []) | index("0.0.0.0/0") == null) and ((.Self.AllowedIPs // []) | index("::/0") == null)' <<<"$ts"

            if getent ahostsv4 something-invalid.local >/dev/null 2>&1; then
                echo "FAIL: invalid .local name fails (getent returned an address)"
                fail=1
            else
                echo "PASS: invalid .local name fails (no address returned)"
            fi

            exit "$fail"
        '';
    };

in {

    environment.systemPackages = [ netcheck ];

}
