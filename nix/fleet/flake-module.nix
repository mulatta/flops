{
  config,
  lib,
  inputs,
  ...
}:
let
  fleet = import ./default.nix { inherit lib; } {
    inherit inputs;
    modules = [ config.flops ];
  };
in
{
  options.flops = lib.mkOption {
    type = lib.types.deferredModule;
    default = { };
    description = "The fleet declaration, a module of class `flops.fleet`.";
  };

  options.flake.darwinConfigurations = lib.mkOption {
    type = lib.types.lazyAttrsOf lib.types.raw;
  };

  config = {
    flake = {
      inherit (fleet) nixosConfigurations darwinConfigurations flops;
    };
    perSystem =
      { system, ... }:
      {
        checks = fleet.flops.checks.${system} or { };
      };
  };
}
