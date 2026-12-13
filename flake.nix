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

      packages = eachSystem (system: {
        default = pkgsFor.${system}.callPackage ./nix/package.nix {
          iets = self.inputs.iets.packages.${system}.default;
        };
        flops-worker = pkgsFor.${system}.callPackage ./nix/worker.nix { };
      });

      formatter = eachSystem (system: pkgsFor.${system}.treefmt.withConfig ./nix/treefmt.nix);

      devShells = eachSystem (system: {
        default = import ./nix/devshell.nix {
          pkgs = pkgsFor.${system};
          inherit self;
          formatter = formatter.${system};
        };
      });

      dev = import ./dev/lock.nix { inherit lib nixpkgs; };
    in
    {
      inherit packages devShells formatter;

      lib.inventory = import ./nix/inventory { inherit lib; };
      flakeModules.default = ./nix/inventory/flake-module.nix;
      nixosModules.default = ./nix/module/nixos.nix;
      darwinModules.default = ./nix/module/darwin.nix;

      checks = eachSystem (
        system:
        {
          package = packages.${system}.default;
          inherit (packages.${system}) flops-worker;
          devshell-default = devShells.${system}.default;
          formatting = formatter.${system}.check self;
        }
        // import ./dev/checks {
          flops = self;
          inherit dev system;
        }
      );
    };
}
