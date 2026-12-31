{ pkgs, ... }:

{

    packages = with pkgs; [
        tsuki.zed
        package-version-server
    ];

    xdg.config."zed".live = ./.;

}
