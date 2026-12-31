{

    imports = [
        ./fish/nixos.nix
        ./helix.nix
        ./less.nix
        ./ssh.nix
        ./zoxide.nix
    ];

    programs = {
        command-not-found.enable = false;
    };

}
