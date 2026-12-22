{
    lib,
    buildGoLatestModule,
    pin,
}:

buildGoLatestModule {

    pname = "dnscrypt-proxy";
    inherit (pin) version src;

    vendorHash = null;

    doCheck = false;

    env.GOAMD64 = "v3";
    env.CGO_ENABLED = 0;

    meta = with lib; {
        description = "Tool that provides secure DNS resolution";
        license = licenses.isc;
        homepage = "https://dnscrypt.info/";
        mainProgram = "dnscrypt-proxy";
        platforms = with platforms; unix;
    };
}
