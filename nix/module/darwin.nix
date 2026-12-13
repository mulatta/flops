{
  config,
  lib,
  pkgs,
  ...
}:
{
  _class = "darwin";
  imports = [ ./common.nix ];

  config = {
    flops.model.class = "darwin";

    system.systemBuilderCommands = lib.mkIf (config.flops.flake != null) ''
      mkdir -p $out/flops
      ln -s ${lib.getExe (pkgs.callPackage ../worker.nix { })} $out/flops/worker
    '';
  };
}
