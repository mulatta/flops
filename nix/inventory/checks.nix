{
  lib,
  inventory,
  self,
}:
let
  problems = lib.mapAttrs (
    name: machine:
    let
      configuration = lib.attrByPath machine.attrPath null self;
      platform = configuration.config.nixpkgs.hostPlatform.system;
      found = configuration.config.flops.machine or null;
    in
    if configuration == null then
      [ "${name} has no configuration at ${lib.showAttrPath machine.attrPath}" ]
    else
      lib.optional (found == null) "${name} does not import flops.externalModules.${name}"
      ++ lib.optional (
        found != null && found != name
      ) "${name} imports flops.externalModules.${found}, not flops.externalModules.${name}"
      ++ lib.optional (
        configuration.class != machine.class
      ) "${name} has class ${configuration.class}, but the inventory declares ${machine.class}"
      ++ lib.optional (
        platform != machine.system
      ) "${name} has hostPlatform ${platform}, but the inventory declares ${machine.system}"
  ) inventory.machines;
in
lib.genAttrs lib.systems.flakeExposed (
  system:
  lib.mapAttrs' (
    name: found:
    lib.nameValuePair "flops-${name}" (
      inventory.nixpkgs.legacyPackages.${system}.runCommand "flops-${name}" { } (
        if found == [ ] then
          "touch $out"
        else
          ''
            printf 'flops: machine %s\n' ${lib.escapeShellArgs found} >&2
            exit 1
          ''
      )
    )
  ) problems
  // lib.mapAttrs' (
    name: machine:
    lib.nameValuePair "toplevel-${name}" (lib.getAttrFromPath machine.attrPath self)
    .config.system.build.toplevel
  ) (lib.filterAttrs (_: machine: machine.system == system) inventory.machines)
)
