{ pkgs, ... }:

{

    packages = with pkgs; [
        # Keep lsp-plugins (Equalizer) and libbs2b (Crossfeed); drop unused plugin packs.
        (easyeffects.override {
            calf = emptyDirectory;
            deepfilternet = emptyDirectory;
            mda_lv2 = emptyDirectory;
            x42-plugins = emptyDirectory;
            zam-plugins = emptyDirectory;
        })
    ];

}
