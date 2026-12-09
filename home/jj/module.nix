{ lib, nixosCfg, pkgs, ... }:

let

    allowedSigners =
        pkgs.writeText "jj-allowed-signers" ''
            me@418.im ${nixosCfg.almanac.pubkeys.teapot}
        '';

in {

    packages = [ pkgs.jujutsu ];

    xdg.config."jj/config.toml".live = ./config.toml;

    xdg.config."jj/conf.d/nix.toml".text = /* toml */ ''
        [signing]
        backends.ssh.allowed-signers = "${allowedSigners}"

        [ui]
        pager = "${lib.getExe pkgs.delta}"
    '';

}
