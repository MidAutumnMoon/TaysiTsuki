{ pkgs, ... }:

{

    packages = with pkgs; [
        fish
        yt-dlp
    ];

    xdg.config."fish/functions".live = ./functions;
    xdg.config."fish/conf.d".live = ./conf.d;

}
