{
  pkgs,
  lib,
  flops,
}:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;

  inventory = pkgs.writeText "inventory.json" (
    builtins.toJSON {
      machines.target = {
        attrPath = [
          "nixosConfigurations"
          "target"
        ];
        class = "nixos";
        targetHost = "root@target";
      };
      tags = { };
    }
  );
in
pkgs.testers.runNixOSTest {
  name = "flops-systemd-boot";

  nodes.target =
    { config, extendModules, ... }:
    let
      variant =
        text:
        (extendModules {
          modules = [
            {
              environment.etc.variant.text = text;
              system.extraDependencies = lib.mkForce [ ];
            }
          ];
        }).config.system.build.toplevel;
    in
    {
      imports = [ ../../nix/module/nixos.nix ];
      flops.flake.outPath = ../fixtures/a;

      virtualisation.useBootLoader = true;
      virtualisation.useEFIBoot = true;
      boot.loader.systemd-boot.enable = true;
      boot.loader.efi.canTouchEfiVariables = true;
      system.switch.enable = true;

      services.openssh.enable = true;
      networking.firewall.allowedUDPPorts = [ 68 ];
      users.users.root.openssh.authorizedKeys.keys = [ keys.snakeOilPublicKey ];
      nix.settings.substituters = lib.mkForce [ "http://deployer:8080?trusted=true" ];
      nix.settings.narinfo-cache-negative-ttl = 0;

      system.preSwitchChecks.failBoot = ''
        if [ "$2" = boot ] && [ -f /run/fail-boot ]; then
          ${pkgs.coreutils}/bin/rm /run/fail-boot
          exit 1
        fi
      '';

      system.build.older = variant "older";
      system.build.changed = variant "changed";
      system.extraDependencies = [ config.system.build.older ];
    };

  nodes.deployer =
    { nodes, ... }:
    let
      changed = nodes.target.system.build.changed;
      iets = pkgs.writeShellScriptBin "iets" ''
        case "$*" in
        *"#.flops.data") cat ${inventory} ;;
        *".toplevel.outPath") echo '"${changed}"' ;;
        *".config.flops.model") cat ${changed}/flops/model.json ;;
        *) echo "unexpected iets $*" >&2; exit 1 ;;
        esac
      '';
    in
    {
      environment.systemPackages = [
        iets
        pkgs.git
      ];
      system.extraDependencies = [ changed ];
      nix.settings.substituters = lib.mkForce [ ];
      networking.firewall.allowedTCPPorts = [ 8080 ];
      systemd.services.test-cache = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig = {
          ExecStart = "${pkgs.python3}/bin/python -m http.server 8080 --directory /var/cache/flops";
          CacheDirectory = "flops";
        };
      };
    };

  testScript =
    { nodes, ... }:
    let
      inherit (nodes.target.system.build) older changed toplevel;
    in
    ''
      import json

      target.start(allow_reboot=True)
      deployer.start()
      target.wait_for_unit("multi-user.target")
      deployer.wait_for_open_port(22, addr="target")
      deployer.wait_for_open_port(8080)
      deployer.succeed("nix --extra-experimental-features nix-command copy --to 'file:///var/cache/flops?compression=zstd' ${changed}")
      deployer.succeed("install -Dm600 ${keys.snakeOilPrivateKey} /root/.ssh/id_ecdsa")
      deployer.succeed("printf 'StrictHostKeyChecking no\nUserKnownHostsFile /dev/null\n' > /root/.ssh/config")
      deployer.succeed("git init /root/inventory")
      deployer.succeed("git -C /root/inventory -c user.name=test -c user.email=test@example.invalid commit --allow-empty -m first")
      deployer.succeed("git -C /root/inventory update-ref refs/remotes/origin/main HEAD")
      cli = "${lib.getExe' flops ".flops-wrapped"} --flake /root/inventory --json "

      older = "${older}"
      current = "${toplevel}"
      profile = "/nix/var/nix/profiles/system"
      target.succeed(f"nix-env -p {profile} --set {older}")
      target.succeed(f"nix-env -p {profile} --set {current}")
      target.succeed(f"{current}/bin/switch-to-configuration boot")

      def entry_of(system):
          files = target.succeed(f"grep -l 'init={system}/init' /boot/loader/entries/*.conf").split()
          return [name.rsplit("/", 1)[1] for name in files]

      older_entry, = entry_of(older)

      def loader_default():
          default = target.succeed("sed -n 's/^default //p' /boot/loader/loader.conf").strip()
          assert default in entry_of(current), default
          return default

      configured = loader_default()

      def efi_variable(name):
          path = f"/sys/firmware/efi/efivars/{name}-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"
          status, value = target.execute(f"test -e {path} && tail -c +5 {path} | tr -d '\\0'")
          return value if status == 0 else None

      def failed_apply():
          running = target.succeed("readlink /run/current-system").strip()
          target.succeed("touch /run/fail-boot")
          status, reply = deployer.execute(cli + "apply target")
          assert status == 1, (status, reply)
          outcome = json.loads(reply)["machines"][0]
          assert outcome["result"] == "rolled-back", outcome
          assert "failBoot" in outcome["error"]["message"], outcome
          target.succeed(f"test $(readlink /run/current-system) = {running}")
          target.succeed(f"test $(readlink -e {profile}) = {current}")
          assert loader_default() == configured

      def reboot_into(system):
          target.reboot()
          target.wait_for_unit("multi-user.target")
          target.succeed(f"test $(readlink /run/booted-system) = {system}")
          deployer.wait_for_open_port(22, addr="target")

      with subtest("without a firmware entry the loader.conf default boots"):
          failed_apply()
          assert efi_variable("LoaderEntryDefault") is None
          reboot_into(current)

      with subtest("a failed install leaves the firmware default entry alone"):
          target.succeed(f"bootctl set-default {older_entry}")
          failed_apply()
          assert efi_variable("LoaderEntryDefault") == older_entry
          reboot_into(older)
          target.succeed("bootctl set-default '''")
          assert efi_variable("LoaderEntryDefault") is None

      with subtest("a failed install leaves the one-shot entry alone"):
          target.succeed(f"bootctl set-oneshot {older_entry}")
          failed_apply()
          assert efi_variable("LoaderEntryOneShot") == older_entry
          reboot_into(older)
          assert efi_variable("LoaderEntryOneShot") is None
          reboot_into(current)
    '';
}
