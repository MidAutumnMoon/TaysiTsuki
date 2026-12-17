{ config, lib, almanac, ... }:

let

    for = hostNames:
        assert lib.assertMsg (lib.all (hostName: almanac.hosts ? ${hostName}) hostNames)
            "sops: unknown host in ${builtins.toJSON hostNames}";
        lib.mkIf (lib.elem config.networking.hostName hostNames);

    teapot = config.users.users.teapot.name;

in

lib.mkMerge [

    {
        sops.age.keyFile = "/var/lib/age.txt";
    }

    (for [ "umi" ] {
        sops.defaultSopsFile = ./umi/main.yml;
    })

    (for [ "uk-01" ] {
        sops.defaultSopsFile = ./uk-01/main.yml;
    })

    (for [ "umi" "uk-01" ] {
        sops.secrets = {
            ssh_ed25519_key = { };
            ssh_ed25519_pub = { };
        };
    })

    (for [ "umi" ] {
        sops.secrets = {
            "key--ssh--teapot".owner = teapot;
            "token--github--me".owner = teapot;
            "conf--ssh" = {
                sopsFile = ./umi/conf--ssh.sops;
                owner = teapot;
                format = "binary";
            };
            "rclone.conf" = {
                sopsFile = ./umi/rclone.sops;
                format = "binary";
                # insecure, but only on machiens in the lan
                mode = "0644";
            };
        };
        environment.etc."rclone.conf".source =
            config.sops.secrets."rclone.conf".path;
    })

    (for [ "umi" "uk-01" ] {
        sops.secrets."token--cloudflare" = {
            sopsFile = ./shared/token--cloudflare.sops.yml;
            key = "api_token";
        };
    })

]
