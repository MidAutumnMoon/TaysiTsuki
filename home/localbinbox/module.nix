{ pkgs, ... }:

{

    packages = with pkgs; [
        _7zip-zstd
        jq
        tsuki.localbinbox
    ];

    home.".local/bin".live = ./scripts;

}
