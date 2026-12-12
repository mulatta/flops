{
  config,
  lib,
  inputs,
  ...
}:
let
  inventory = import ./default.nix { inherit lib; } {
    inherit inputs;
    modules = [ config.flops.inventory ];
  };
in
{
  options.flops.inventory = lib.mkOption {
    type = lib.types.deferredModule;
    default = { };
    description = "The inventory declaration, a module of class `flops.inventory`.";
  };

  options.flake.darwinConfigurations = lib.mkOption {
    type = lib.types.lazyAttrsOf lib.types.raw;
  };

  options.flake.flops = lib.mkOption {
    type = lib.types.lazyAttrsOf lib.types.raw;
    description = "The inventory data, external machine modules, and checks.";
  };

  config = {
    flake = {
      inherit (inventory) nixosConfigurations darwinConfigurations flops;
    };
    perSystem =
      { system, ... }:
      {
        checks = inventory.flops.checks.${system} or { };
      };
  };
}
