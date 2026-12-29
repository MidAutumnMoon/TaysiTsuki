{
    niri,
}:

niri.overrideAttrs (old: {
    patches = old.patches ++ [ ./squircle.patch ];
})
