{ flops, nixpkgs }:
let
  inputs = {
    self = {
      outPath = flops;
      sourceInfo = { };
    };
    nixpkgs = (import (nixpkgs + "/flake.nix")).outputs { self.outPath = nixpkgs; };
  };
  inherit (inputs.nixpkgs) lib;

  packages =
    system: name:
    import nixpkgs {
      inherit system;
      overlays = [
        (_: prev: { hello = prev.hello.overrideAttrs { inherit name; }; })
      ];
    };

  probe = { pkgs, ... }: {
    options.seen = lib.mkOption { type = lib.types.str; };
    config.seen = pkgs.hello.name;
  };

  linux = {
    system = "x86_64-linux";
    modules = [ probe ];
  };

  inventory = import (flops + "/nix/inventory") { inherit lib; } {
    inherit inputs;
    modules = [
      {
        pkgs = lib.genAttrs [ "x86_64-linux" "aarch64-linux" "i686-linux" ] (
          system: builtins.trace "pkgs ${system}" (packages system "shared-${system}")
        );
        machines = {
          alpha = linux;
          beta = linux;
          gamma = {
            system = "aarch64-linux";
            modules = [ probe ];
          };
          delta = {
            system = "i686-linux";
            external = true;
          };
        };
      }
    ];
  };

  external = lib.nixosSystem {
    modules = [
      inventory.flops.externalModules.delta
      probe
      {
        nixpkgs.hostPlatform = "i686-linux";
        nixpkgs.pkgs = packages "i686-linux" "external";
      }
    ];
  };
  names = lib.mapAttrs (_: machine: machine.config.seen) (
    inventory.nixosConfigurations // { delta = external; }
  );
in
assert
  names == {
    alpha = "shared-x86_64-linux";
    beta = "shared-x86_64-linux";
    gamma = "shared-aarch64-linux";
    delta = "external";
  };
names
