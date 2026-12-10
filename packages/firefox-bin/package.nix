{
    firefox-bin-unwrapped,
    wrapFirefox,
    ...
} @ args:

let

    unwrapped = firefox-bin-unwrapped.override {
        generated = builtins.fromJSON (builtins.readFile ./release.json);
    };

    wrapperArgs = removeAttrs args [
        "firefox-bin-unwrapped"
        "wrapFirefox"
    ];

in

wrapFirefox unwrapped ({
    pname = "firefox-bin";
} // wrapperArgs)
