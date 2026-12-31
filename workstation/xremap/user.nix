{ lib, pkgs, ... }:

let

    settingsFormat = pkgs.formats.yaml { };

    configFile = settingsFormat.generate "xremap-config.yml" {
        keymap = [
            # Exclude apps where C-w has special meaning.
            {
                name = "C-w delete words";
                application.not = [
                    "foot"
                    "dev.rockorager.monstar"
                    # dolphin has embedded terminal.
                    # A bit leaky, but better than ruining C-w completely.
                    "org.kde.dolphin"
                    "dev.zed.Zed"
                ];
                remap = { "C-w" = "C-Backspace"; };
            }
            # C-w deletes words now, so A-w restores the original shortcut.
            {
                name = "A-w closes";
                application.only = [
                    "firefox"
                    "org.kde.dolphin"
                ];
                remap = {
                    "A-w" = "C-w";
                };
            }
        ];
    };

in {

    systemd.services.xremap = {
        description = "xremap user service";
        path = [ pkgs.xremap-niri ];
        after = [ "graphical-session.target" ];
        wantedBy = [ "graphical-session.target" ];
        serviceConfig = {
            KeyringMode = "private";
            SystemCallArchitectures = [ "native" ];
            RestrictRealtime = true;
            ProtectSystem = true;
            SystemCallFilter = map (x: "~@${x}") [
                "clock"
                "debug"
                "module"
                "reboot"
                "swap"
                "cpu-emulation"
                "obsolete"
            ];
            LockPersonality = true;
            UMask = "077";
            RestrictAddressFamilies = "AF_UNIX";
            ExecStart = "${lib.getExe pkgs.xremap-niri} ${configFile}";
        };
    };

}
