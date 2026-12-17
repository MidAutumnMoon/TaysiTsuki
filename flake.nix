{

    inputs = {

        nixpkgs.url =
            "https://channels.nixos.org/nixos-unstable-small/nixexprs.tar.zst";

        # Some modules

        preservation.url = "github:nix-community/preservation";

        sops-nix = {
            url = "github:Mic92/sops-nix";
            inputs.nixpkgs.follows = "nixpkgs";
        };

        disko = {
            url = "github:nix-community/disko";
            inputs.nixpkgs.follows = "nixpkgs";
        };

        xremap = {
            url = "github:xremap/nix-flake";
            inputs.nixpkgs.follows = "nixpkgs";
            inputs.flake-parts.follows = "flake-parts";
            inputs.crane.follows = "";
            inputs.xremap.follows = "";
        };

        # Some packages

        helix-of-mine = {
            url = "github:MidAutumnMoon/helix-of-mine";
            inputs.nixpkgs.follows = "";
            inputs.rust-overlay.follows = "";
        };

        luciole = {
            url = "github:noctalia-dev/luciole";
            inputs.nixpkgs.follows = "nixpkgs";
        };

        pi = {
            url = "github:earendil-works/pi/stable";
            inputs.nixpkgs.follows = "nixpkgs";
            inputs.nixpkgs-darwin-x64.follows = "";
        };

        # Some toolchains

        rust-overlay = {
            url = "github:oxalica/rust-overlay";
            inputs.nixpkgs.follows = "nixpkgs";
        };

        # Follows

        flake-utils = {
            url = "github:numtide/flake-utils";
        };

        flake-parts = {
            url = "github:hercules-ci/flake-parts";
        };
    };

    outputs = { self, nixpkgs, ... } @ flakes: let

        lib = nixpkgs.lib.extend (import ./lib);

        pkgsBrew = lib.brewNixpkgs nixpkgs {
            config = { allowUnfree = true; };
            overlays = [
                self.overlays.nuclage
            ];
        };

        almanac = import ./almanac.nix { inherit lib; };

    in {

        /*
         * My cute lib
         */

        inherit lib flakes almanac;

        /*
         * Overlays & packages
         */

        overlays.nuclage =
            import ./packages { inherit lib flakes; };

        inherit pkgsBrew;

        packages = self.pkgsBrew lib.id;

        /*
         * Machines
         */

        nixosConfigurations = let
            modules =
                with flakes; [
                    sops-nix.nixosModules.default
                    preservation.nixosModules.default
                ]
                ++ (lib.listAllModules ./nixos)
                ++ (lib.listAllModules ./sops);
            nixos = lib.brewOS {
                inherit pkgsBrew modules;
                arguments = {
                    inherit flakes almanac;
                    repoRoot = ./.;
                };
            };
        in {
            umi = nixos "x86_64-linux" <| (
                lib.listAllModules ./machine/umi
                ++ (with flakes; [
                    xremap.nixosModules.default
                ]));
            # phia = nixos "x86_64-linux" <| lib.listAllModules ./machine/phia;
            uk-01 = nixos "x86_64-linux" <| (
                lib.listAllModules ./machine/uk-01
                ++ [ flakes.disko.nixosModules.default ]
            );
        };
    };

}
