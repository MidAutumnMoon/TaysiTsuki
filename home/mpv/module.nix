{ pkgs, ... }:

{

    packages = with pkgs; [
        mpv
        mpvScripts.mpris
    ];

    xdg.config."mpv".live = ./.;

}
