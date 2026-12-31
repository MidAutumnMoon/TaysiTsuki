{ lib, almanac, ... }:

{

    imports = [
        ./lny/nixos.nix
    ];

    users.mutableUsers = lib.mkForce false;

    # sops.secrets."passwd--root" = {
    #     sopsFile = ./passwd--root.sops.yml;
    #     neededForUsers = true;
    # };

    users.users."root" = {
        hashedPassword = lib.fileContents ./passwd;
        openssh.authorizedKeys.keys = [ almanac.keys.teapot ];
    };

}
