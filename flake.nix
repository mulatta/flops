{
  description = "flops: Ops for Flake";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    iets = {
      url = "github:numtide/iets";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];

      inherit (nixpkgs) lib;

      eachSystem = lib.genAttrs systems;

      pkgsFor = eachSystem (system: import nixpkgs { inherit system; });

      formatter = eachSystem (system: pkgsFor.${system}.treefmt.withConfig ./nix/treefmt.nix);

      devShells = eachSystem (system: {
        default = import ./nix/devshell.nix {
          pkgs = pkgsFor.${system};
          inherit self;
          formatter = formatter.${system};
        };
      });
      nix-darwin =
        let
          lock = lib.importJSON ./dev/flake.lock;
          source = builtins.fetchTree lock.nodes.${lock.nodes.root.inputs.nix-darwin}.locked;
          flake =
            source
            // (import "${source}/flake.nix").outputs {
              self = flake;
              inherit nixpkgs;
            };
        in
        flake;
    in
    {
      inherit devShells formatter;

      nixosModules.default = ./nix/module/nixos.nix;
      darwinModules.default = ./nix/module/darwin.nix;

      checks = eachSystem (
        system:
        {
          devshell-default = devShells.${system}.default;
          formatting = formatter.${system}.check self;
        }
        // import ./dev/checks {
          flops = self;
          inherit nix-darwin system;
        }
      );
    };
}
