{ pkgs, ... }:

{

    packages = with pkgs; [
        tsuki.helix
        ripgrep
        fd
        # Temporarily disabled: broken against LLVM 23 (nix-community/nixd#948, NixOS/nixpkgs#606829).
        # nixd
    ];

    xdg.config."helix".live = ./.;

}
