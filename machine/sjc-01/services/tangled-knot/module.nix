{ flakes, config, almanac, ... }:

{

    # imports = [ flakes.tangled.nixosModules.knot ];

    # services.tangled.knot = {
    #     enable = true;
    #     server = {
    #         listenAddr = "localhost:9104";
    #         internalListenAddr = "localhost:9105";
    #         owner = "did:plc:a4xfuo6ypcagbiiqocyhgklv";
    #         hostname = "knot.${almanac.zones.im418}";
    #     };
    #     git = {
    #         userName = "tangled0nTeapot";
    #         userEmail = "noreply@418.m";
    #     };
    # };

    # services.caddy.routes.${config.services.tangled.knot.server.hostname} = ''
    #     reverse_proxy http://${config.services.tangled.knot.server.listenAddr}
    # '';

}
