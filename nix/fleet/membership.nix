{ lib }:
fleet:
let
  builtin = {
    all = {
      description = "Every machine";
      selects = _: true;
    };
    nixos = {
      description = "Every machine with class nixos";
      selects = machine: machine.class == "nixos";
    };
    darwin = {
      description = "Every machine with class darwin";
      selects = machine: machine.class == "darwin";
    };
  };

  declared = lib.mapAttrs (tag: description: {
    inherit description;
    selects = machine: lib.elem tag machine.tags;
  }) fleet.tags;

  clashes = lib.attrNames (lib.intersectAttrs builtin declared);
in
if clashes != [ ] then
  throw "flops: built-in tags cannot be declared: ${lib.concatStringsSep ", " clashes}"
else
  lib.mapAttrs (_: tag: {
    inherit (tag) description;
    machines = lib.attrNames (lib.filterAttrs (_: tag.selects) fleet.machines);
  }) (builtin // declared)
