{ config, ... }:

let

    btrfsOption =
         subvol: [
            "subvol=${subvol}"
            "compress-force=zstd:1"
            "noatime"
        ];

    luksDeviceName = "minato";
    luksDevice = "/dev/mapper/${luksDeviceName}";

    myUser = config.users.users."teapot".name;

    rootSubvol = "/btrfs";
    volatileSubvol = "/volatile";

in

{

    zramSwap = {
        enable = true;
        memoryPercent = 100;
    };

    boot.initrd.luks.devices = {
        "${luksDeviceName}" = {
            device = "/dev/disk/by-uuid/95591c3a-d3ed-4870-947b-15339527c596";
            allowDiscards = true;
            bypassWorkqueues = true;
            crypttabExtraOpts = [ "fido2-device=auto" ];
        };
    };

    fileSystems = {
        "/" = {
            device = "none";
            fsType = "tmpfs";
            options = [ "defaults,mode=755,nosuid,nodev,size=100%" ];
        };
        "${rootSubvol}" = {
            device = luksDevice;
            fsType = "btrfs";
            options = [ "subvolid=5" "compress=zstd:1" "noatime" ];
        };
        "/boot" = {
            device = "/dev/disk/by-uuid/3603-DD8C";
            fsType = "vfat";
            options = [ "fmask=0022" "dmask=0022" ];
        };
        "/nix" = {
            device = luksDevice;
            fsType = "btrfs";
            options = btrfsOption "nix";
        };
        "/var/lib" = {
            device = luksDevice;
            fsType = "btrfs";
            options = btrfsOption "var-lib";
        };
        "/persist" = {
            device = luksDevice;
            fsType = "btrfs";
            options = btrfsOption "persist";
            neededForBoot = true;
        };
        "${volatileSubvol}" = {
            device = luksDevice;
            fsType = "btrfs";
            options = btrfsOption "volatile";
            neededForBoot = true;
        };
        "/srv" = {
            device = luksDevice;
            fsType = "btrfs";
            options = btrfsOption "srv";
        };
        "/home" = {
            device = luksDevice;
            fsType = "btrfs";
            options = btrfsOption "home";
        };
        # scratchpad, save nvme rw
        "/home/${myUser}/z" = {
            device = "none";
            fsType = "tmpfs";
            options = [ "defaults,mode=777,size=100%,noatime,noswap" ];
        };
    };

    services = {
        btrfs.autoScrub.enable = true;
    };

    services.udev.extraRules = ''
        ACTION=="add|change", KERNEL=="nvme[0-9]*n[0-9]*", ATTR{queue/scheduler}="none"
    '';

    preservation.enable = true;

    preservation.preserveAt."/volatile" = {
        directories = [
            "/var/log"
        ];
        users.${myUser} = {
            directories = [
                { directory = config.xdg.subdirs.cache; mode = "0700"; }
            ];
        };
    };

    systemd.tmpfiles.rules = [
        "d /${rootSubvol}/snapshots 0750 root btrbk -"
    ];

    services.btrbk.instances.local = {
        onCalendar = "hourly";
        settings = {
            timestamp_format = "long";

            snapshot_preserve_min = "4d";
            snapshot_preserve = "no";

            volume."${rootSubvol}" = {
                snapshot_dir = "snapshots";
                subvolume.home = {};
                subvolume.srv = {};
                subvolume.var-lib = {};
            };
        };
    };

}
