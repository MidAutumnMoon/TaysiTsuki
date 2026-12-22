Use `stdenv.mkDerivation` + `autoPatchelfHook`:

```nix
{ lib, stdenv, pin, autoPatchelfHook }:

stdenv.mkDerivation {
    pname = "example";
    inherit (pin) version src;
    nativeBuildInputs = [ autoPatchelfHook ];
}
```
