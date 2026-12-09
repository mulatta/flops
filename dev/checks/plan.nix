{
  pkgs,
  lib,
  flops,
}:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;

  fleet = pkgs.writeText "fleet.json" (
    builtins.toJSON {
      machines.target = {
        attrPath = [
          "nixosConfigurations"
          "target"
        ];
        class = "nixos";
        targetHost = "root@target";
      };
      tags.all.machines = [ "target" ];
    }
  );
in
pkgs.testers.runNixOSTest {
  name = "flops-plan";

  nodes.target =
    { extendModules, ... }:
    {
      services.openssh.enable = true;
      users.users.root.openssh.authorizedKeys.keys = [ keys.snakeOilPublicKey ];
      system.switch.enable = true;
      nix.settings.substituters = lib.mkForce [ ];

      systemd.services.hello = {
        wantedBy = [ "multi-user.target" ];
        stopIfChanged = false;
        script = "echo 1; exec sleep infinity";
      };

      system.build.changed =
        (extendModules {
          modules = [ { systemd.services.hello.script = lib.mkForce "echo 2; exec sleep infinity"; } ];
        }).config.system.build.toplevel;
    };

  nodes.deployer =
    { nodes, ... }:
    let
      changed = nodes.target.system.build.changed;
      iets = pkgs.writeShellScriptBin "iets" ''
        case "$*" in
        *"#.flops.data") cat ${fleet} ;;
        *".toplevel.outPath") echo '"${changed}"' ;;
        *".toplevel.drvPath") echo '"${builtins.unsafeDiscardStringContext changed.drvPath}"' ;;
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
    };

  testScript =
    { nodes, ... }:
    let
      changed = nodes.target.system.build.changed;
      flopsBin = lib.getExe' flops ".flops-wrapped";
    in
    ''
      import json
      import time

      start_all()
      target.wait_for_unit("hello.service")
      target.wait_for_open_port(22)
      deployer.succeed("install -Dm600 ${keys.snakeOilPrivateKey} /root/.ssh/id_ecdsa")
      deployer.succeed("printf 'StrictHostKeyChecking no\nUserKnownHostsFile /dev/null\n' > /root/.ssh/config")
      deployer.succeed("mkdir /root/fleet")

      before = target.succeed("readlink /run/current-system").strip()
      invocation = target.succeed("systemctl show -P InvocationID hello.service")
      target.fail("nix-store --check-validity ${changed}")
      root = "/nix/var/nix/gcroots/flops/${baseNameOf changed}"

      target.succeed("mkdir -p /run/nixos")
      target.succeed("systemd-run --unit hold-switch ${lib.getExe' pkgs.util-linux "flock"} /run/nixos/switch-to-configuration.lock ${lib.getExe' pkgs.coreutils "sleep"} 600")
      target.wait_until_fails("flock -n /run/nixos/switch-to-configuration.lock true", timeout=30)
      status, reply = deployer.execute("${flopsBin} --flake /root/fleet --json plan target --to wt -o /root/failed.plan")
      error = json.loads(reply)["error"]
      assert status == 2 and error["code"] == "tool-failed", (status, error)
      assert "Could not acquire lock" in error["message"], error
      deployer.fail("test -e /root/failed.plan")
      target.fail(f"test -L {root}")
      target.succeed("systemctl stop hold-switch")

      started = time.monotonic()
      reply = deployer.succeed("${flopsBin} --flake /root/fleet --json plan target --to wt -o /root/target.plan")
      print(f"flops plan took {time.monotonic() - started:.2f} s")
      plan = json.loads(reply)["result"]
      assert plan == json.loads(deployer.succeed("cat /root/target.plan")), plan

      predict = plan["predict"]["value"]
      assert predict["restart"] == ["hello.service"], predict
      assert predict["stop"] == predict["start"] == predict["reload"] == [], predict

      key = target.succeed("ssh-keygen -l -E sha256 -f /etc/ssh/ssh_host_ed25519_key.pub").split()[1]
      target.fail("test -e /nix/var/nix/profiles/system")
      assert plan["bound"] == {
          "hostKey": key,
          "current": before,
          "profile": None,
          "gcRoot": root,
      }, plan["bound"]
      assert plan["to"]["out"] == "${changed}", plan["to"]
      assert plan["model"]["reason"] == "unresolved", plan["model"]

      assert target.succeed("readlink /run/current-system").strip() == before
      assert target.succeed("systemctl show -P InvocationID hello.service") == invocation

      target.succeed(f"test \"$(readlink {root})\" = ${changed}")
      target.fail("nix-store --delete ${changed}")
      again = json.loads(deployer.succeed("${flopsBin} --flake /root/fleet --json plan target --to wt"))["result"]
      assert again["bound"] == plan["bound"], again["bound"]

      target.succeed(f"rm {root}")
      target.succeed("nix-store --delete ${changed}")
    '';
}
