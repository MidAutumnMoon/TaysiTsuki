{ lib, ... }:

{
    imports = [
        ./sudo.nix
    ];

    security.pam.services.su.forwardXAuth = lib.mkForce false;
}
