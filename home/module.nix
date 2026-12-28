{ lib, pkgs, user, ... }:

{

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
        # Keep lsp-plugins (Equalizer) and libbs2b (Crossfeed); drop unused plugin packs.
        (easyeffects.override {
            calf = emptyDirectory;
            deepfilternet = emptyDirectory;
            mda_lv2 = emptyDirectory;
            x42-plugins = emptyDirectory;
            zam-plugins = emptyDirectory;
        })
        age
        # tsuki.feishin
        uv
        tsuki.omp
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
