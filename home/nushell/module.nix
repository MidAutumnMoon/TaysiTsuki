{ pkgs, ... }:

{

    packages = with pkgs; [
        tsuki.nushell
    ];

    xdg.config."nushell".live = ./.;

}
