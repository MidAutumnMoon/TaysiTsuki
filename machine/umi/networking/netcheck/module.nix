{ lib, pkgs, almanac, ... }:

let

    umiTailnetFqdn = "umi.${almanac.zones.tailnet}";

    expectedPrivateIps =
        almanac.privateDnsRecords
        |> lib.mapAttrsToList (fqdn: addresses: "${fqdn} ${lib.head addresses}");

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

            check_resolve() {
                local fqdn=$1 expected_ip=$2 actual_ip
                actual_ip=$(
                    { getent ahostsv4 "$fqdn" || true; } \
                        | awk 'NR == 1 { print $1 }'
                )
                if [ -n "$expected_ip" ] && [ "$actual_ip" = "$expected_ip" ]; then
                    echo "PASS: $fqdn resolves (expected $expected_ip, got $actual_ip)"
                else
                    echo "FAIL: $fqdn resolves (expected ''${expected_ip:-none}, got ''${actual_ip:-none})"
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
                check_resolve "$fqdn" "$ip"
            done <<EOF
            ${lib.join "\n" expectedPrivateIps}
            EOF

            # Self.AllowedIPs is this node's routes in the netmap;
            # this tailscale version has no AdvertisedRoutes field
            ts=$(tailscale status --json || true)
            state=$(jq -r '.BackendState // empty' <<<"$ts" || true)
            check "tailscale backend is running" "state: $state" \
                [ "$state" = "Running" ]
            tailscale_ipv4=$(jq -r '(.Self.TailscaleIPs // []) | map(select(contains("."))) | .[0] // empty' <<<"$ts")
            check_resolve "${umiTailnetFqdn}" "$tailscale_ipv4"
            allowed=$(jq -r '.Self.AllowedIPs // [] | join(", ")' <<<"$ts")
            check "lan4 subnet route approved" "Self.AllowedIPs: $allowed" \
                jq -e '(.Self.AllowedIPs // []) | index("${almanac.cidrs.lan4}")' <<<"$ts"
            check "lan6 subnet route approved" "Self.AllowedIPs: $allowed" \
                jq -e '(.Self.AllowedIPs // []) | index("${almanac.cidrs.lan6}")' <<<"$ts"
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
