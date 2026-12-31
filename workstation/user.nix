{ lib, pkgs, user, ... }:

{

    imports = [
        ./agents/user.nix
        ./bash/user.nix
        ./firefox/user.nix
        ./fish/user.nix
        ./git/user.nix
        ./helix/user.nix
        ./htop/user.nix
        ./jj/user.nix
        ./localbinbox/user.nix
        ./monstar/user.nix
        ./mpv/user.nix
        ./niri/user.nix
        ./nushell/user.nix
        ./pi/user.nix
        ./pipewire/user.nix
        ./psd/user.nix
        ./rust/user.nix
        ./ssh/user.nix
        # ./swayimg/user.nix
        ./xremap/user.nix
        ./zed/user.nix
    ];

    checkout = "${user.home}/TaysiTsuki";

    packages = with pkgs; [
        fuc
        (lib.getOutput "out" pkgs.tsuki.inori)
        # tsuki.opentofu
        libtree
        # picard
        sops
        # TODO: remove
        imagemagick
        # TODO: remove
        restic
        # rsgain
        # harper
        mtr
        ncdu
        # shellcheck
        gh
        age
        # tsuki.feishin
        uv
        tsuki.zcode
        pi
        # tsuki.lingo-studio
        tsuki.cryslen
        just
        dix
        rom
        rclone
        moonlight-qt
        dufs

        microfetch
        wl-clipboard
        telegram-desktop
        unrar
        numbat
        nix-tree

        elan

        nodejs
        pnpm_12
    ];

    envvars = {
        HISTFILE = "${user.xdg.state}/bash_history";
        LESSHISTFILE = "${user.xdg.state}/less_history";
        GTK2_RC_FILES = "${user.xdg.config}/gtk-2.0/gtkrc";
        CARGO_BUILD_JOBS = "-2";
    };

}
