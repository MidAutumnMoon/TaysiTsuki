{ pkgs, ... }:

{

    packages = with pkgs; [
        tsuki.monstar
    ];

    xdg.config."monstar/config".live = ./config.ini;

}
