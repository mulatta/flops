{
  config,
  options,
  lib,
  pkgs,
  ...
}:
let
  enabled = config.flops.flake != null;
  worker = lib.getExe (pkgs.callPackage ../worker.nix { });
  inherit (config.boot.loader) grub systemd-boot efi;
  loader =
    if grub.enable && grub.mirroredBoots != [ ] then
      { grub.config = "${(lib.head grub.mirroredBoots).path}/grub/grub.cfg"; }
    else if systemd-boot.enable then
      {
        systemd-boot = {
          loader = "${efi.efiSysMountPoint}/loader/loader.conf";
          entries = "${
            if systemd-boot.xbootldrMountPoint != null then
              systemd-boot.xbootldrMountPoint
            else
              efi.efiSysMountPoint
          }/loader/entries";
        };
      }
    else
      null;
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
          ${pkgs.coreutils}/bin/install -dm700 /var/lib/flops
          ${pkgs.coreutils}/bin/ln -sfn "$1" /var/lib/flops/boot.new
          ${pkgs.coreutils}/bin/mv -Tf /var/lib/flops/boot.new /var/lib/flops/boot
        '';
  };

  config = lib.mkIf enabled {
    assertions = [
      {
        assertion = options.system.stateVersion.highestPrio < (lib.mkOptionDefault { }).priority;
        message = "system.stateVersion is not set. flops requires it, because the default follows the nixpkgs release and an update of nixpkgs then changes the data formats that some services choose by it. Set it to the release that first ran on this machine.";
      }
    ];

    system.systemBuilderCommands = ''
      mkdir -p $out/flops
      ln -s ${worker} $out/flops/worker
    ''
    + lib.optionalString (loader != null) ''
      printf '%s' ${lib.escapeShellArg (builtins.toJSON loader)} > $out/flops/loader.json
    '';

    systemd.tmpfiles.rules = [
      "d /var/lib/flops 0700 root root -"
      "d /run/flops 0700 root root -"
      "d /run/flops/sessions 0700 root root -"
    ];

    systemd.services.flops-recover = {
      description = "Recover an interrupted flops deployment";
      wantedBy = [ "multi-user.target" ];
      after = [
        "local-fs.target"
        "nix-daemon.socket"
      ];
      unitConfig = {
        ConditionPathExists = [
          "/var/lib/flops/pending"
          "!/run/nixos/switch-to-configuration.lock"
        ];
        X-StopOnRemoval = false;
      };
      restartIfChanged = false;
      environment.PATH = lib.mkForce "/run/current-system/sw/bin";
      serviceConfig.ExecStart = "${worker} recover";
    };
  };
}
