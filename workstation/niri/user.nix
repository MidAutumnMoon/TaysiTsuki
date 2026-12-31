{ lib, pkgs, ... }:

{
    # ref: https://gist.github.com/linhusp/05f8f7e0af3fa0fbb944dec17a75aa78
    packages = with pkgs; [
        kdePackages.dolphin
        kdePackages.ffmpegthumbs
        kdePackages.kded
        kdePackages.qt6ct
        kdePackages.kservice
        kdePackages.konsole
        kdePackages.ark
        ffmpegthumbnailer
        # xwayland-satellite
        luciole
    ];

    envvars = {
        XDG_MENU_PREFIX = "plasma-";
        QT_QPA_PLATFORM = "wayland";
        QT_QPA_PLATFORMTHEME = "qt6ct";
        QT_QPA_PLATFORMTHEME_QT6 = "qt6ct";
        GTK_DECORATION_LAYOUT = "";
        QT_WAYLAND_DISABLE_WINDOWDECORATION = "1";
    };

    xdg.config."niri".live = ./.;

    systemd.services."system76-scheduler-niri" = {
        description = "Niri integration for system76-scheduler";
        after = [ "niri.service" ];
        requires = [ "niri.service" ];
        wantedBy = [ "default.target" ];
        serviceConfig = {
            Type = "simple";
            ExecStart = lib.getExe pkgs.tsuki.system76-scheduler-niri;
            Restart = "on-failure";
        };
    };

}
