{ config, lib, ... }:
let
  cfg = config.flops;

  lock =
    if builtins.pathExists "${cfg.flake}/flake.lock" then
      lib.importJSON "${cfg.flake}/flake.lock"
    else
      throw "flops.inputs.enable: ${cfg.flake} has no flake.lock. Commit flake.lock or set flops.inputs.enable = false.";

  resolve =
    ref:
    if builtins.isList ref then
      lib.foldl' (node: name: resolve lock.nodes.${node}.inputs.${name}) lock.root ref
    else
      ref;

  locked =
    node:
    {
      inherit (node.locked) type;
      rev = node.locked.rev or null;
      narHash = node.locked.narHash or null;
      lastModified = node.locked.lastModified or null;
    }
    // lib.optionalAttrs (node ? parent) { inherit (node.locked) path; };

  inputs = lib.mapAttrs (_: node: locked lock.nodes.${node}) (
    lib.filterAttrs (_: node: node != lock.root) (
      lib.mapAttrs (_: resolve) lock.nodes.${lock.root}.inputs
    )
  );
in
{
  options.flops = {
    flake = lib.mkOption {
      type = lib.types.nullOr lib.types.raw;
      default = null;
      description = "The flake that builds this system. While it is `null`, the module changes nothing.";
    };
    source.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Link the source of `flops.flake` at `$out/flake` in the system.";
    };
    inputs.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Write `$out/flops/inputs.json` from the `flake.lock` of `flops.flake`.";
    };
  };

  config = lib.mkIf (cfg.flake != null) {
    system.systemBuilderCommands = lib.mkMerge [
      (lib.mkIf cfg.source.enable "ln -s ${cfg.flake} $out/flake")
      (lib.mkIf cfg.inputs.enable ''
        mkdir -p $out/flops
        printf '%s\n' ${
          lib.escapeShellArg (
            builtins.toJSON {
              version = 1;
              inherit inputs;
            }
          )
        } > $out/flops/inputs.json
      '')
    ];
  };
}
