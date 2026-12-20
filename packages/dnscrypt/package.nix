{
    lib,
    buildGoLatestModule,
    fetchFromGitHub,
}:

buildGoLatestModule rec {

    pname = "dnscrypt-proxy";
    version = "2.1.22";

    src = fetchFromGitHub {
        owner = "DNSCrypt";
        repo = "dnscrypt-proxy";
        rev = version;
        sha256 = "sha256-3iW+DVsd4/BtahRaUsSJF9xEH6kPvxXxT6cPrwupUA4=";
    };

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
