{ lib }:
inventory:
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
  }) inventory.tags;

  clashes = lib.attrNames (lib.intersectAttrs builtin declared);

  errors = lib.concatLists (
    lib.mapAttrsToList (
      name: machine:
      map (
        tag:
        "flops: machine ${name} lists ${if builtin ? ${tag} then "built-in" else "undeclared"} tag ${tag}"
      ) (lib.filter (tag: !(declared ? ${tag})) machine.tags)
    ) inventory.machines
  );
in
if clashes != [ ] then
  throw "flops: built-in tags cannot be declared: ${lib.concatStringsSep ", " clashes}"
else if errors != [ ] then
  throw (lib.concatStringsSep "\n" errors)
else
  lib.mapAttrs (_: tag: {
    inherit (tag) description;
    machines = lib.attrNames (lib.filterAttrs (_: tag.selects) inventory.machines);
  }) (builtin // declared)
