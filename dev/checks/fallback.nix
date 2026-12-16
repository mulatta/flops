{
  pkgs,
  lib,
  flops,
  nixpkgs,
}:
let
  inherit (pkgs.stdenv.hostPlatform) system;
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;
  worker = flops.packages.${system}.flops-worker;
  protocol = lib.head (
    builtins.match ".*pub const PROTOCOL: u32 = ([0-9]+);.*" (
      builtins.readFile "${flops}/flops-protocol/src/lib.rs"
    )
  );
  link = "/var/lib/flops/fallback-worker-${protocol}";
  cli = lib.getExe' flops.packages.${system}.default ".flops-wrapped";
  driftedWorker = worker.overrideAttrs {
    pname = "flops-worker-drifted";
    postPatch = ''
      sed -i -E 's/^(pub const PROTOCOL: u32 = )[0-9]+;/\11000;/' flops-protocol/src/lib.rs
      grep -q 'PROTOCOL: u32 = 1000;' flops-protocol/src/lib.rs
    '';
    doCheck = false;
  };
  olderWorker = worker.overrideAttrs {
    pname = "flops-worker-older";
    postPatch = ''
      substituteInPlace flops-worker/src/lib.rs --replace-fail \
        'pub const RECORD_FORMATS: [u32; 2] = [RECORD_FORMAT, UNMANAGED_BOOT_FORMAT];' \
        'pub const RECORD_FORMATS: [u32; 1] = [RECORD_FORMAT];'
    '';
    doCheck = false;
  };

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
  name = "flops-fallback";

  nodes.target =
    { extendModules, ... }:
    let
      hangBoot = ''
        if [ "$2" = boot ] && [ -f /run/hang-boot ]; then
          ${pkgs.coreutils}/bin/touch /run/hung-boot
          while [ -f /run/hang-boot ]; do ${pkgs.coreutils}/bin/sleep 1; done
        fi
      '';
    in
    {
      virtualisation.memorySize = 2048;
      services.openssh.enable = true;
      networking.firewall.allowedUDPPorts = [ 68 ];
      users.users.root.openssh.authorizedKeys.keys = [ keys.snakeOilPublicKey ];
      system.switch.enable = true;
      boot.loader.grub.devices = lib.mkForce [ "nodev" ];
      nix.settings.substituters = lib.mkForce [ "http://deployer:8080?trusted=true" ];
      nix.settings.narinfo-cache-negative-ttl = 0;
      system.extraDependencies = [
        worker
        flops.outPath
        nixpkgs.outPath
      ];
      system.preSwitchChecks.failRestore = ''
        if [ "$2" = boot ] && [ "$(${pkgs.coreutils}/bin/cat /run/fail-restore 2>/dev/null)" = "$1" ]; then
          exit 1
        fi
      '';

      system.build.other =
        (extendModules {
          modules = [ { environment.etc.flops-other.text = "other"; } ];
        }).config.system.build.toplevel;

      system.build.drifted =
        (extendModules {
          modules = [
            ../../nix/module/nixos.nix
            {
              flops.flake.outPath = ../fixtures/a;
              system.systemBuilderCommands = lib.mkAfter ''
                ln -sfn ${lib.getExe driftedWorker} $out/flops/worker
              '';
            }
          ];
        }).config.system.build.toplevel;

      system.build.managed =
        (extendModules {
          modules = [
            ../../nix/module/nixos.nix
            {
              flops.flake.outPath = ../fixtures/a;
              system.preSwitchChecks.failBoot = ''
                if [ "$2" = boot ] && [ -f /run/fail-boot ]; then
                  ${pkgs.coreutils}/bin/rm /run/fail-boot
                  exit 1
                fi
              '';
              system.preSwitchChecks.hangBoot = hangBoot;
            }
          ];
        }).config.system.build.toplevel;

      system.build.older =
        (extendModules {
          modules = [
            ../../nix/module/nixos.nix
            {
              flops.flake.outPath = ../fixtures/a;
              system.preSwitchChecks.hangBoot = hangBoot;
              system.systemBuilderCommands = lib.mkAfter ''
                ln -sfn ${lib.getExe olderWorker} $out/flops/worker
              '';
              systemd.services.flops-recover.serviceConfig.ExecStart =
                lib.mkForce "${lib.getExe olderWorker} recover";
            }
          ];
        }).config.system.build.toplevel;

      system.build.broken =
        (extendModules {
          modules = [
            ../../nix/module/nixos.nix
            {
              flops.flake.outPath = ../fixtures/a;
              systemd.services.broken = {
                wantedBy = [ "multi-user.target" ];
                serviceConfig = {
                  Type = "oneshot";
                  ExecStart = "${pkgs.coreutils}/bin/false";
                };
              };
            }
          ];
        }).config.system.build.toplevel;
    };

  nodes.deployer =
    { nodes, ... }:
    let
      inherit (nodes.target.system.build)
        managed
        drifted
        broken
        older
        other
        ;
      iets = pkgs.writeShellScriptBin "iets" ''
        system=${managed}
        if [ -e /root/drifted ]; then
          system=${drifted}
        fi
        if [ -e /root/broken ]; then
          system=${broken}
        fi
        if [ -e /root/older ]; then
          system=${older}
        fi
        case "$*" in
        *"#.flops.data") cat ${inventory} ;;
        *".toplevel.outPath") echo "\"$system\"" ;;
        *".config.flops.model") cat "$system/flops/model.json" ;;
        *) echo "unexpected iets $*" >&2; exit 1 ;;
        esac
      '';
    in
    {
      environment.systemPackages = [
        iets
        pkgs.git
      ];
      environment.variables.FLOPS_WORKER_FLAKE = "path:${flops.outPath}";
      system.extraDependencies = [
        managed
        drifted
        broken
        older
        other
      ];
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
      inherit (nodes.target.system.build)
        managed
        drifted
        broken
        older
        other
        ;
    in
    ''
      import json

      start_all()
      deployer.wait_for_open_port(22, addr="target")
      deployer.wait_for_open_port(8080)
      deployer.succeed("nix --extra-experimental-features nix-command copy --to 'file:///var/cache/flops?compression=zstd' ${managed} ${drifted} ${broken} ${older} ${other}")
      deployer.succeed("install -Dm600 ${keys.snakeOilPrivateKey} /root/.ssh/id_ecdsa")
      deployer.succeed("printf 'StrictHostKeyChecking no\nUserKnownHostsFile /dev/null\n' > /root/.ssh/config")
      deployer.succeed("git init /root/inventory")
      git = "git -C /root/inventory -c user.name=test -c user.email=test@example.invalid "
      deployer.succeed(git + "commit --allow-empty -m main")
      deployer.succeed(git + "update-ref refs/remotes/origin/main HEAD")
      deployer.succeed(git + "remote add origin .")
      cli = "${cli} --flake /root/inventory --json "
      fallback = "${worker}/bin/flops-worker"
      before = target.succeed("readlink /run/current-system").strip()

      target.fail("test -e /run/current-system/flops")

      with subtest("status reads a machine without the flops module"):
          status, reply = deployer.execute(cli + "status target 2>/tmp/stderr")
          note = deployer.succeed("cat /tmp/stderr")
          machine = json.loads(reply)["machines"][0]
          assert status == 0 and machine["error"] is None, (status, reply, note)
          assert machine["worker"] == fallback, machine
          assert "no worker of protocol" in note, note
          assert target.succeed("readlink ${link}").strip() == "${worker}"
          target.succeed("nix-store --gc --print-roots | grep -F ${link}")
          target.succeed("nix-store --gc")
          target.succeed("nix-store --check-validity ${worker}")

      with subtest("show reads through the same worker"):
          show = json.loads(deployer.succeed(cli + "show target"))
          assert show["worker"] == fallback, show

      with subtest("generations and plan read through the built worker"):
          history = json.loads(deployer.succeed(cli + "generations target"))
          assert history["generations"]["value"] == [], history
          plan = json.loads(deployer.succeed(cli + "plan target"))
          entry = plan["machines"]["target"]
          assert entry["bound"]["target"] == "${managed}", entry
          assert entry["bound"]["current"] == before, entry
          assert target.succeed("readlink -e /run/current-system").strip() == before

      def boot_default():
          entry = target.succeed("grep -m1 -o 'init=[^ ]*' /boot/grub/grub.cfg").strip()
          return entry.removeprefix("init=").removesuffix("/init")

      def check_restored(profile, boot, current=before):
          assert target.succeed("readlink -e /run/current-system").strip() == current
          if profile is None:
              target.fail("test -e /nix/var/nix/profiles/system")
          else:
              assert target.succeed("readlink -e /nix/var/nix/profiles/system").strip() == profile
          assert target.succeed("readlink /var/lib/flops/boot").strip() == boot
          assert boot_default() == boot
          target.fail("test -e /var/lib/flops/pending")

      with subtest("a failed restore of the boot entry keeps the record for the next run"):
          target.succeed("touch /run/fail-boot")
          target.succeed(f"printf %s {before} > /run/fail-restore")
          status, reply = deployer.execute(cli + "apply target")
          outcome = json.loads(reply)["machines"][0]
          assert status == 1 and outcome["result"] == "failed", (status, reply)
          target.fail("test -e /run/fail-boot")
          target.wait_until_fails("systemctl list-units --no-legend 'flops-recover-*' | grep -q .")
          target.succeed("test -e /var/lib/flops/pending")
          target.succeed("rm /run/fail-restore")
          status, reply = deployer.execute(cli + "apply target")
          error = json.loads(reply)["machines"][0]["error"]
          assert status == 2 and "recovered an interrupted trial" in error["message"], (status, reply)
          check_restored(None, before)

      with subtest("a failed first install on a machine without a profile restores it"):
          target.succeed("touch /run/fail-boot")
          status, reply = deployer.execute(cli + "apply target")
          outcome = json.loads(reply)["machines"][0]
          assert status == 1 and outcome["result"] == "rolled-back", (status, reply)
          target.fail("test -e /run/fail-boot")
          check_restored(None, before)

      target.succeed("nix-store --realise ${other}")
      target.succeed("nix-env -p /nix/var/nix/profiles/system --set ${other}")
      target.succeed("${other}/bin/switch-to-configuration boot")
      assert boot_default() == "${other}"

      with subtest("a failed first install restores the boot entry of the profile"):
          target.succeed("touch /run/fail-boot")
          status, reply = deployer.execute(cli + "apply target")
          outcome = json.loads(reply)["machines"][0]
          assert status == 1 and outcome["result"] == "rolled-back", (status, reply)
          check_restored("${other}", "${other}")
          assert target.succeed("readlink /nix/var/nix/profiles/system").strip() == "system-1-link"

      with subtest("a trial that fails to activate restores the running system"):
          deployer.succeed("touch /root/broken")
          status, reply = deployer.execute(cli + "apply target")
          deployer.succeed("rm /root/broken")
          outcome = json.loads(reply)["machines"][0]
          assert status == 1 and outcome["result"] == "rolled-back", (status, reply)
          check_restored("${other}", "${other}")

      with subtest("the recovery service restores a first install that a reboot interrupted"):
          target.succeed("touch /run/hang-boot")
          deployer.succeed(cli + "apply target >/tmp/interrupted 2>&1 &")
          target.wait_for_file("/run/hung-boot")
          target.succeed("systemctl kill --signal=KILL 'flops-recover-*.service'")
          target.succeed("systemctl kill --signal=KILL 'flops-session-*.service'")
          target.succeed("rm /run/hang-boot /run/hung-boot /run/nixos/switch-to-configuration.lock")
          record = json.loads(target.succeed("cat /var/lib/flops/pending"))
          assert record["phase"]["phase"] == "installing", record
          target.succeed("systemctl start flops-recover.service")
          target.wait_until_fails("test -e /var/lib/flops/pending", timeout=120)
          check_restored("${other}", "${other}")
          assert target.succeed("readlink /nix/var/nix/profiles/system").strip() == "system-1-link"

      with subtest("an older target leaves an interrupted first install to the next apply"):
          deployer.succeed("touch /root/older")
          target.succeed("touch /run/hang-boot")
          deployer.succeed(cli + "apply target >/tmp/interrupted 2>&1 &")
          target.wait_for_file("/run/hung-boot")
          target.succeed("systemctl kill --signal=KILL 'flops-recover-*.service'")
          target.succeed("systemctl kill --signal=KILL 'flops-session-*.service'")
          target.succeed("rm /run/hang-boot /run/hung-boot /run/nixos/switch-to-configuration.lock")
          deployer.succeed("rm /root/older")
          target.succeed("${older}/bin/switch-to-configuration boot")
          target.succeed("rm -f /run/nixos/switch-to-configuration.lock")
          assert boot_default() == "${older}"
          assert target.succeed("readlink /var/lib/flops/boot").strip() == "${older}"
          record = json.loads(target.succeed("cat /var/lib/flops/pending"))
          assert record["trial"]["format"] == 2 and record["boot"] == "${other}", record
          target.succeed("systemctl start flops-recover.service")
          target.wait_until_succeeds("systemctl is-failed flops-recover.service")
          target.succeed("journalctl -u flops-recover.service | grep -F unknown-record-format")
          target.succeed("test -e /var/lib/flops/pending")
          assert target.succeed("readlink -e /run/current-system").strip() == "${older}"
          assert target.succeed("readlink /var/lib/flops/boot").strip() == "${older}"
          status, reply = deployer.execute(cli + "apply target 2>/tmp/stderr")
          note = deployer.succeed("cat /tmp/stderr")
          error = json.loads(reply)["machines"][0]["error"]
          assert status == 2 and "recovered an interrupted trial" in error["message"], (status, reply, note)
          assert "cannot read the trial record" in note, note
          check_restored("${other}", "${other}")
          assert target.succeed("readlink /nix/var/nix/profiles/system").strip() == "system-1-link"

      with subtest("the first apply writes the boot record"):
          status, reply = deployer.execute(cli + "apply target")
          outcome = json.loads(reply)["machines"][0]
          assert status == 0 and outcome["result"] == "confirmed", (status, reply)
          assert target.succeed("readlink -e /run/current-system").strip() == "${managed}"
          assert target.succeed("readlink /var/lib/flops/boot").strip() == "${managed}"
          target.fail("test -e ${link}")

      with subtest("status then reads through the worker of the running system"):
          machine = json.loads(deployer.succeed(cli + "status target"))["machines"][0]
          assert "worker" not in machine, machine

      with subtest("rollback refuses a generation without the flops module"):
          status, reply = deployer.execute(cli + "rollback target")
          error = json.loads(reply)["machines"][0]["error"]
          assert status == 2 and error["code"] == "unmanaged-generation", (status, reply)
          assert target.succeed("readlink -e /run/current-system").strip() == "${managed}"
          assert target.succeed("readlink /nix/var/nix/profiles/system").strip() == "system-2-link"

      def apply(system):
          deployer.succeed(("touch" if system == "${drifted}" else "rm -f") + " /root/drifted")
          status, reply = deployer.execute(cli + "apply target 2>/tmp/stderr")
          outcome = json.loads(reply)["machines"][0]
          assert status == 0 and outcome["result"] == "confirmed", (status, reply)
          assert target.succeed("readlink -e /run/current-system").strip() == system
          return deployer.succeed("cat /tmp/stderr")

      with subtest("a worker of another protocol is replaced by the built worker"):
          apply("${drifted}")
          target.fail("test -e ${link}")
          machine = json.loads(deployer.succeed(cli + "status target"))["machines"][0]
          assert machine["error"] is None and machine["worker"] == fallback, machine

      with subtest("the built worker stays while the new system's worker does not match"):
          note = apply("${drifted}")
          assert "Update the flops input" in note, note
          assert target.succeed("readlink ${link}").strip() == "${worker}"

      with subtest("a matching worker in the new system removes the built worker"):
          target.succeed("ln -s ${worker} /var/lib/flops/fallback-worker-1000")
          note = apply("${managed}")
          assert "Update the flops input" not in note, note
          target.fail("test -e ${link}")
          assert target.succeed("readlink /var/lib/flops/fallback-worker-1000").strip() == "${worker}"
          target.succeed("rm /var/lib/flops/fallback-worker-1000")
          machine = json.loads(deployer.succeed(cli + "status target"))["machines"][0]
          assert "worker" not in machine, machine

      with subtest("a failed install after a manual switch away from the module restores that system"):
          target.succeed("nix-env -p /nix/var/nix/profiles/system --set ${other}")
          target.succeed("${other}/bin/switch-to-configuration switch")
          assert target.succeed("readlink /var/lib/flops/boot").strip() == "${managed}"
          target.succeed("touch /run/fail-boot")
          status, reply = deployer.execute(cli + "apply target")
          outcome = json.loads(reply)["machines"][0]
          assert status == 1 and outcome["result"] == "rolled-back", (status, reply)
          check_restored("${other}", "${other}", "${other}")

      with subtest("a failed install restores the loader default that a profile switch left"):
          apply("${managed}")
          managed_generation = target.succeed("readlink /nix/var/nix/profiles/system").strip()
          target.succeed("nix-env -p /nix/var/nix/profiles/system --set ${other}")
          target.succeed("${other}/bin/switch-to-configuration switch")
          number = managed_generation.removeprefix("system-").removesuffix("-link")
          target.succeed(f"nix-env -p /nix/var/nix/profiles/system --switch-generation {number}")
          assert target.succeed("readlink /var/lib/flops/boot").strip() == "${managed}"
          assert boot_default() == "${other}"
          target.succeed("touch /run/fail-boot")
          status, reply = deployer.execute(cli + "apply target")
          outcome = json.loads(reply)["machines"][0]
          assert status == 1 and outcome["result"] == "rolled-back", (status, reply)
          check_restored("${managed}", "${other}", "${other}")
          assert target.succeed("readlink /nix/var/nix/profiles/system").strip() == managed_generation
    '';
}
