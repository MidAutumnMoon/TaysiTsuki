{ pkgs, ... }:

{

    packages = with pkgs; [
        tsuki.helix
        ripgrep
        fd
        nixd
    ];

    xdg.config."helix".live = ./.;

}
