{
  config,
  lib,
  pkgs,
  ...
}:
let
  enabled = config.flops.flake != null;
  deploy = pkgs.writeShellScript "flops-deploy" ''
    export PATH=/run/current-system/sw/bin
    exec ${pkgs.python3}/bin/python3 -I ${./deploy.py} "$@"
  '';
in
{
  options.system.build.installBootLoader = lib.mkOption {
    apply =
      installer:
      if !enabled then
        installer
      else
        pkgs.writeShellScript "flops-install-boot-loader" ''
          set -eu
          ${lib.escapeShellArgs (lib.splitString " " (toString installer))} "$@"
          ${pkgs.coreutils}/bin/install -d /var/lib/flops
          ${pkgs.coreutils}/bin/ln -sfn "$1" /var/lib/flops/boot.new
          ${pkgs.coreutils}/bin/mv -Tf /var/lib/flops/boot.new /var/lib/flops/boot
        '';
  };

  config = lib.mkIf enabled {
    system.systemBuilderCommands = ''
      mkdir -p $out/flops
      ln -s ${deploy} $out/flops/deploy
    '';

    systemd.services.flops-recover = {
      description = "Recover an interrupted flops deployment";
      wantedBy = [ "multi-user.target" ];
      after = [
        "local-fs.target"
        "nix-daemon.socket"
      ];
      unitConfig.ConditionPathExists = [
        "/var/lib/flops/pending"
        "!/run/nixos/switch-to-configuration.lock"
      ];
      restartIfChanged = false;
      serviceConfig.ExecStart = "${deploy} recover";
    };
  };
}
