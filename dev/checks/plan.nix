{
  pkgs,
  lib,
  flops,
}:
let
  keys = import "${pkgs.path}/nixos/tests/ssh-keys.nix" pkgs;

  machine = user: {
    attrPath = [
      "nixosConfigurations"
      "target"
    ];
    class = "nixos";
    targetHost = "${user}@target";
  };
  inventory = pkgs.writeText "inventory.json" (
    builtins.toJSON {
      machines = {
        target = machine "root";
        unprivileged = machine "reader";
      };
      tags = { };
    }
  );
in
pkgs.testers.runNixOSTest {
  name = "flops-plan";

  nodes.target =
    { extendModules, ... }:
    {
      imports = [ ../../nix/module/nixos.nix ];
      flops.flake.outPath = ../fixtures/a;
      flops.source.enable = true;

      services.openssh.enable = true;
      users.users.root.openssh.authorizedKeys.keys = [ keys.snakeOilPublicKey ];
      users.users.reader = {
        isNormalUser = true;
        openssh.authorizedKeys.keys = [ keys.snakeOilPublicKey ];
      };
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
        *"#.flops.data") cat ${inventory} ;;
        *"path:/nix/store/"*".toplevel.outPath") echo '"${nodes.target.system.build.toplevel}"' ;;
        *".toplevel.outPath") echo '"${changed}"' ;;
        *"path:/root/inventory#"*".config.flops.model") cat ${changed}/flops/model.json ;;
        diff*"path:/root/inventory#"*) cat ${../../tests/fixtures/diff/input-drv.json} ;;
        diff*) cat ${../../tests/fixtures/diff/equal.json} ;;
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
      deployer.wait_for_open_port(22, addr="target")
      deployer.succeed("install -Dm600 ${keys.snakeOilPrivateKey} /root/.ssh/id_ecdsa")
      deployer.succeed("printf 'StrictHostKeyChecking no\nUserKnownHostsFile /dev/null\n' > /root/.ssh/config")
      deployer.succeed("mkdir /root/inventory")

      before = target.succeed("readlink /run/current-system").strip()
      current = json.loads(deployer.succeed("${flopsBin} --flake /root/inventory --json diff target --to current"))
      assert current["machines"][0]["change"] == "same", current
      status, reply = deployer.execute("${flopsBin} --flake /root/inventory --json diff target --to wt")
      assert status == 1, (status, reply)
      assert "hello.service" in json.loads(reply)["machines"][0]["model"]["value"]["units"]["changed"], reply
      invocation = target.succeed("systemctl show -P InvocationID hello.service")
      target.fail("nix-store --check-validity ${changed}")

      status, reply = deployer.execute("${flopsBin} --flake /root/inventory --json plan unprivileged --to wt")
      assert status == 2 and "needs root" in json.loads(reply)["error"]["message"], (status, reply)
      target.fail("nix-store --check-validity ${changed}")

      target.succeed("mkdir -p /run/nixos")
      target.succeed("systemd-run --unit hold-switch ${lib.getExe' pkgs.util-linux "flock"} /run/nixos/switch-to-configuration.lock ${lib.getExe' pkgs.coreutils "sleep"} 600")
      target.wait_until_fails("flock -n /run/nixos/switch-to-configuration.lock true", timeout=30)
      status, reply = deployer.execute("${flopsBin} --flake /root/inventory --json plan target --to wt -o /root/failed.plan")
      error = json.loads(reply)["error"]
      assert status == 2 and error["code"] == "tool-failed", (status, error)
      assert "Could not acquire lock" in error["message"], error
      deployer.fail("test -e /root/failed.plan")
      target.succeed("systemctl stop hold-switch")

      started = time.monotonic()
      reply = deployer.succeed("${flopsBin} --flake /root/inventory --json plan target --to wt -o /root/target.plan")
      print(f"flops plan took {time.monotonic() - started:.2f} s")
      plan = json.loads(reply)
      assert plan == json.loads(deployer.succeed("cat /root/target.plan")), plan

      assert plan["to"] == {"ref": "wt", "rev": None}, plan
      assert list(plan["machines"]) == ["target"], plan
      entry = plan["machines"]["target"]
      predict = entry["predict"]["value"]
      assert predict["restart"] == ["hello.service"], predict
      assert predict["stop"] == predict["start"] == predict["reload"] == [], predict

      key = target.succeed("ssh-keygen -l -E sha256 -f /etc/ssh/ssh_host_ed25519_key.pub").split()[1]
      target.fail("test -e /nix/var/nix/profiles/system")
      assert entry["bound"] == {
          "target": "${changed}",
          "hostKey": key,
          "current": before,
          "profile": None,
      }, entry["bound"]
      assert set(entry) == {"bound", "predict"}, entry

      assert target.succeed("readlink /run/current-system").strip() == before
      assert target.succeed("systemctl show -P InvocationID hello.service") == invocation

      target.succeed("nix-store --check-validity ${changed}")
      target.succeed("nix-store --delete ${changed}")
      again = json.loads(deployer.succeed("${flopsBin} --flake /root/inventory --json plan target --to wt"))
      assert again["machines"]["target"]["bound"] == entry["bound"], again
      target.succeed("nix-store --delete ${changed}")
    '';
}
