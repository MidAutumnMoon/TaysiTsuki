{ pkgs, lib, ... }:

{

    nixpkgs.overlays = lib.singleton (final: prev: {
        qt6Packages = prev.qt6Packages.overrideScope (self: super: {
            fcitx5-with-addons = super.fcitx5-with-addons.override {
                libsForQt5 = prev.libsForQt5 // {
                    fcitx5-qt = final.emptyDirectory;
                };
            };
        });
    });

    i18n.inputMethod = {
        enable = true;
        type = "fcitx5";
        fcitx5 = {
            addons = with pkgs; [
                fcitx5-mozc
                kdePackages.fcitx5-chinese-addons
            ];
            waylandFrontend = true;
        };
    };

}
