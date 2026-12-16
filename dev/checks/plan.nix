{
  pkgs,
  lib,
  flops,
  previous-flops,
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
  probe = pkgs.writeText "prepare-probe.nix" ''
    { name, bashPath, coreutilsPath }:
    let
      bash = builtins.storePath bashPath;
      coreutils = builtins.storePath coreutilsPath;
    in
    derivation {
      name = "flops-prepare-" + name;
      system = "${pkgs.stdenv.hostPlatform.system}";
      builder = bash + "/bin/bash";
      # Nix kills a builder whose last command closes its log before exiting (NixOS/nix#2176).
      args = [
        "-c"
        ("${"$"}{coreutils}/bin/mkdir -p \"$out/bin\"; "
          + "printf '#!%s\nexit 0\n' ${"$"}{bash}/bin/bash > \"$out/bin/switch-to-configuration\"; "
          + "${"$"}{coreutils}/bin/chmod +x \"$out/bin/switch-to-configuration\"; exit")
      ];
    }
  '';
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
      networking.firewall.allowedUDPPorts = [ 68 ];
      users.users.root.openssh.authorizedKeys.keys = [ keys.snakeOilPublicKey ];
      users.users.reader = {
        isNormalUser = true;
        openssh.authorizedKeys.keys = [ keys.snakeOilPublicKey ];
      };
      environment.systemPackages = [
        pkgs.bash
        pkgs.coreutils
      ];
      system.switch.enable = true;
      boot.loader.grub.devices = lib.mkForce [ "nodev" ];
      nix.settings.substituters = lib.mkForce [ "http://deployer:8080?trusted=true" ];
      nix.settings.narinfo-cache-negative-ttl = 0;

      systemd.services.hello = {
        wantedBy = [ "multi-user.target" ];
        stopIfChanged = false;
        preStart = "test ! -e /run/hello-fail";
        script = "echo 1; exec sleep infinity";
      };

      system.preSwitchChecks.failBoot = ''
        if [ "$2" = boot ] && [ -f /run/fail-boot ]; then
          ${pkgs.coreutils}/bin/rm /run/fail-boot
          exit 1
        fi
      '';

      system.preSwitchChecks.failAll = ''
        test ! -e /var/lib/fail-switch
      '';

      system.build.previous =
        (extendModules {
          modules = [
            {
              disabledModules = [ ../../nix/module/deploy.nix ];
              imports = [ "${previous-flops}/nix/module/deploy.nix" ];
            }
          ];
        }).config.system.build.toplevel;

      system.build.changed =
        (extendModules {
          modules = [
            {
              systemd.services.hello.preStart = lib.mkForce "";
              systemd.services.hello.script = lib.mkForce "echo 2; exec sleep infinity";
              system.preSwitchChecks.failAll = lib.mkForce "";
            }
          ];
        }).config.system.build.toplevel;
    };

  nodes.deployer =
    { nodes, ... }:
    let
      changed = nodes.target.system.build.changed;
      prepareProbe = pkgs.writeShellScriptBin "prepare-probe" ''
        exec nix-instantiate ${probe} --argstr name "$1" \
          --argstr bashPath ${pkgs.bash} --argstr coreutilsPath ${pkgs.coreutils}
      '';
      iets = pkgs.writeShellScriptBin "iets" ''
        probe=target
        if [ -e /root/relay-probe ]; then
          probe=relay
        fi
        case "$*" in
        *git+file*"rev=$(cat /root/pr)"*"#.flops.data")
          if [ -e /root/disconnect ]; then
            sed 's/root@target/root@flops-disconnected/g' ${inventory}
          else
            cat ${inventory}
          fi ;;
        *"#.flops.data")
          if [ -e /root/fleet-probe ]; then
            ${pkgs.jq}/bin/jq '.machines.unprivileged.targetHost = "root@deployer"' ${inventory}
          elif [ -e /root/relay-probe ]; then
            ${pkgs.jq}/bin/jq '.machines.target.buildHost = "root@deployer"' ${inventory}
          else
            cat ${inventory}
          fi ;;
        *".toplevel.drvPath")
          drv=$(${lib.getExe prepareProbe} "$probe") || exit
          printf '"%s"\n' "$drv" ;;
        *"path:/nix/store/"*".toplevel.outPath") echo '"${nodes.target.system.build.toplevel}"' ;;
        *".toplevel.outPath")
          if [ -e /root/relay-probe ] || [ -e /root/target-probe ]; then
            drv=$(${lib.getExe prepareProbe} "$probe") || exit
            out=$(nix-store --query --outputs "$drv") || exit
            printf '"%s"\n' "$out"
          else
            echo '"${changed}"'
          fi ;;
        *git+file*"rev="*".config.flops.model") cat ${changed}/flops/model.json ;;
        *"path:/nix/store/"*".config.flops.model") cat ${nodes.target.system.build.toplevel}/flops/model.json ;;
        diff*git+file*"rev="*) cat ${../../tests/fixtures/diff/input-drv.json} ;;
        diff*) cat ${../../tests/fixtures/diff/equal.json} ;;
        *) echo "unexpected iets $*" >&2; exit 1 ;;
        esac
      '';
    in
    {
      environment.systemPackages = [
        iets
        prepareProbe
        pkgs.git
        pkgs.bash
        pkgs.coreutils
      ];
      system.extraDependencies = [
        changed
        nodes.target.system.build.previous
      ];
      nix.settings.substituters = lib.mkForce [ ];
      networking.firewall.allowedTCPPorts = [ 8080 ];
      services.openssh.enable = true;
      users.users.root.openssh.authorizedKeys.keys = [ keys.snakeOilPublicKey ];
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
      changed = nodes.target.system.build.changed;
      flopsBin = lib.getExe' flops ".flops-wrapped";
      oldBin =
        lib.getExe' previous-flops.packages.${pkgs.stdenv.hostPlatform.system}.default
          ".flops-wrapped";
      previous = nodes.target.system.build.previous;
    in
    ''
      import json
      import time
      import shlex

      target.start(allow_reboot=True)
      deployer.start()
      target.wait_for_unit("hello.service")
      deployer.wait_for_open_port(22, addr="target")
      deployer.wait_for_open_port(22)
      deployer.wait_for_open_port(8080)
      deployer.succeed("nix --extra-experimental-features nix-command copy --to 'file:///var/cache/flops?compression=zstd' ${changed}")
      deployer.succeed("install -Dm600 ${keys.snakeOilPrivateKey} /root/.ssh/id_ecdsa")
      deployer.succeed("printf 'StrictHostKeyChecking no\nUserKnownHostsFile /dev/null\n' > /root/.ssh/config")
      deployer.succeed("printf 'Host flops-disconnected\n  HostName 127.0.0.1\n  Port 1\n' >> /root/.ssh/config")
      deployer.succeed("git init /root/inventory")
      git = "git -C /root/inventory -c user.name=test -c user.email=test@example.invalid "
      deployer.succeed(git + "commit --allow-empty -m first")
      deployer.succeed(git + "update-ref refs/pull/12/head HEAD")
      deployer.succeed(git + "rev-parse HEAD > /root/pr")
      deployer.succeed(git + "commit --allow-empty -m main")
      deployer.succeed(git + "update-ref refs/remotes/origin/main HEAD")
      deployer.succeed(git + "remote add origin .")
      head = deployer.succeed(git + "rev-parse HEAD").strip()
      cli = "${flopsBin} --flake /root/inventory --json "

      before = target.succeed("readlink /run/current-system").strip()
      status, reply = deployer.execute(cli + "diff target")
      assert status == 1, (status, reply)
      assert "hello.service" in json.loads(reply)["machines"][0]["model"]["value"]["units"]["changed"], reply
      invocation = target.succeed("systemctl show -P InvocationID hello.service")
      target.fail("nix-store --check-validity ${changed}")

      status, reply = deployer.execute(cli + "plan unprivileged")
      assert status == 2 and "needs root" in json.loads(reply)["error"]["message"], (status, reply)
      target.fail("nix-store --check-validity ${changed}")

      switch_lock = "/run/nixos/switch-to-configuration.lock"
      def hold_switch():
          target.succeed(f"systemd-run --unit hold-switch ${lib.getExe' pkgs.util-linux "flock"} {switch_lock} ${lib.getExe' pkgs.coreutils "sleep"} 600")
          target.wait_until_fails(f"flock -n {switch_lock} true", timeout=30)

      target.succeed("mkdir -p /run/nixos")
      hold_switch()
      status, reply = deployer.execute(cli + "plan target")
      error = json.loads(reply)["error"]
      assert status == 2 and error["code"] == "tool-failed", (status, error)
      assert "Could not acquire lock" in error["message"], error
      target.succeed("systemctl stop hold-switch")
      target.succeed("nix-store --delete ${changed}")

      started = time.monotonic()
      reply = deployer.succeed(cli + "plan target")
      print(f"flops plan took {time.monotonic() - started:.2f} s")
      plan = json.loads(reply)

      assert plan["to"] == {"ref": "HEAD", "rev": head}, plan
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
      assert set(entry) == {"bound", "predict", "preparation"}, entry
      assert entry["preparation"] == {"source": "cache"}, entry

      assert target.succeed("readlink /run/current-system").strip() == before
      assert target.succeed("systemctl show -P InvocationID hello.service") == invocation

      target.succeed("nix-store --check-validity ${changed}")
      target.succeed("nix-store --delete ${changed}")
      again = json.loads(deployer.succeed(cli + "plan target"))
      assert again["machines"]["target"]["bound"] == entry["bound"], again
      with subtest("the target builds locally or imports a build from buildHost"):
          for mode in ["target", "relay"]:
              output = deployer.succeed(f"nix-store --query --outputs $(prepare-probe {mode})").strip()
              marker = "/root/" + mode + "-probe"
              deployer.succeed("touch " + marker)
              target.fail("nix-store --check-validity " + output)
              deployer.fail("nix-store --check-validity " + output)
              result = json.loads(deployer.succeed(cli + "plan target"))
              expected = {"source": "target", "derivations": 1}
              if mode == "relay":
                  expected = {"source": "build-host", "host": "root@deployer", "derivations": 1}
                  deployer.succeed("nix-store --check-validity " + output)
              assert result["machines"]["target"]["preparation"] == expected, result
              target.succeed("nix-store --check-validity " + output)
              deployer.succeed("rm " + marker)

      target.wait_until_fails("test -d /run/user/$(id -u reader)", timeout=30)
      target.succeed("nix-env -p /nix/var/nix/profiles/system --set " + before)
      target.succeed(before + "/bin/switch-to-configuration boot")
      target.succeed("test $(readlink /var/lib/flops/boot) = " + before)

      with subtest("a failed preparation aborts the whole selection"):
          deployer_before = deployer.succeed("readlink /run/current-system")
          deployer.succeed("touch /root/fleet-probe")
          status, reply = deployer.execute(cli + "apply --all")
          deployer.succeed("rm /root/fleet-probe")
          rows = {row["name"]: row for row in json.loads(reply)["machines"]}
          assert status != 0 and rows["target"]["error"]["code"] == "preparation-aborted", reply
          assert rows["unprivileged"]["error"]["code"] == "protocol-mismatch", reply
          assert deployer.succeed("readlink /run/current-system") == deployer_before
          target.succeed("test $(readlink /run/current-system) = " + before)
          target.succeed("test $(readlink /var/lib/flops/boot) = " + before)
          target.succeed("test -z \"$(ls -A /run/flops/sessions)\"")
      current = json.loads(deployer.succeed(cli + "diff target --to gen:1"))
      assert current["machines"][0]["change"] == "same", current
      worker = "/run/current-system/flops/worker"
      profile = "/nix/var/nix/profiles/system"
      def check_links(current, expected_profile, boot):
          assert target.succeed("readlink -e /run/current-system").strip() == current
          assert target.succeed("readlink -e " + profile).strip() == expected_profile
          assert target.succeed("readlink /var/lib/flops/boot").strip() == boot

      def check_paths(current, expected_profile, boot):
          check_links(current, expected_profile, boot)
          target.succeed("test ! -e /var/lib/flops/pending && test ! -e /var/lib/flops/ledger.jsonl")

      def check_generation(number):
          link = target.succeed("readlink " + profile).strip()
          assert link == f"system-{number}-link", link

      def generations():
          links = target.succeed(f"ls -d {profile}-*-link").split()
          menu = target.succeed("grep -oE 'Configuration [0-9]+' /boot/grub/grub.cfg")
          return links, menu

      with subtest("prepare roots survive GC and a later session cleans up after a dead worker"):
          stage = json.dumps({"type": "stage", "target": "${changed}"})
          target.succeed("mkfifo /run/prepare-input")
          reader = "exec 3<>/run/prepare-input; exec " + worker + " session <&3 >/run/prepare-output"
          target.succeed("systemd-run --quiet --unit prepare-driver sh -c " + shlex.quote(reader))
          target.succeed("printf '%s\n' " + shlex.quote(stage) + " > /run/prepare-input")
          target.wait_until_succeeds("grep -q staged /run/prepare-output")
          old_root = target.succeed("ls -d /run/flops/sessions/*/roots/system").strip()
          target.succeed("nix-store --gc")
          target.succeed("nix-store --check-validity ${changed}")
          unit = target.succeed("systemctl list-units --plain --no-legend 'flops-session-*.service' | awk '{print $1}'").strip()
          target.succeed("systemctl kill --signal=SIGKILL " + unit)
          target.wait_until_fails("systemctl is-active " + unit)
          target.succeed("test -L " + old_root)
          target.succeed("printf '%s\n' " + shlex.quote(stage) + " | " + worker + " session")
          target.fail("test -L " + old_root)
          target.succeed("test -z \"$(ls -A /run/flops/sessions)\"")

      paths = {"current": before, "profile": before, "hostKey": key}
      request = json.dumps({
          "type": "prepare",
          "bound": {**paths, "target": "${changed}"},
          "timeout": 4, "mode": "switch",
          "predict": {"restart": ["hello.service"], "reload": [], "start": [], "stop": [], "other": []},
      })
      def session_command(request):
          return (
              "printf '%s\\n' " + shlex.quote(request) + " " + shlex.quote(json.dumps({"type": "go"}))
              + " | " + worker + " session"
          )

      start = "systemd-run --collect --quiet --unit trial sh -c " + shlex.quote(session_command(request))
      stale = json.loads(request)
      stale["bound"]["profile"] = None
      refused = target.succeed(session_command(json.dumps(stale))).splitlines()
      assert json.loads(refused[-1]) == {"type": "refused", "error": {"kind": "binding-changed"}}, refused
      check_paths(before, before, before)

      def start_trial():
          target.succeed(start)
          target.wait_until_succeeds("test -s /run/flops/token", timeout=30)
          target.succeed("test $(readlink /run/current-system) = ${changed}")

      start_trial()
      locked = [json.loads(line) for line in target.succeed(worker + " session").splitlines()]
      assert locked == [{"type": "hello", "protocol": 3}, {"type": "refused", "error": {"kind": "locked"}}], locked
      plan_probe = json.dumps({"type": "plan-probe"})
      plan_request = json.dumps({"type": "plan", "target": "${changed}", "current": "${changed}"})
      exit_code, reply = target.execute(
          "printf '%s\\n' " + shlex.quote(plan_probe) + " " + shlex.quote(plan_request) + " | " + worker + " plan"
      )
      assert exit_code == 1, reply
      assert json.loads(reply.splitlines()[-1]) == {"type": "refused", "error": {"kind": "locked"}}, reply
      roots = target.succeed("nix-store --gc --print-roots | grep /var/lib/flops/roots/")
      rooted = {line.split(" -> ", 1)[1] for line in roots.splitlines()}
      assert {"${changed}", before} <= rooted, roots
      target.succeed("echo stale > /run/flops/confirmation")
      target.wait_until_fails("test -e /var/lib/flops/pending", timeout=30)
      check_paths(before, before, before)

      def check_recovery(original):
          check_paths(before, before, before)
          check_generation(1)
          assert generations() == original
          target.fail("test -e /run/flops/token")

      with subtest("recovery finishes if the operator already removed pending"):
          start_trial()
          target.succeed("rm /var/lib/flops/pending")
          target.wait_until_fails("systemctl is-active trial.service", timeout=30)
          check_paths(before, before, before)
          target.fail("test -L /var/lib/flops/roots/0")

      with subtest("recovery can be retried after the switch lock times out"):
          original = generations()
          start_trial()
          hold_switch()
          target.succeed("systemctl kill --signal=KILL flops-session-'*'.service")
          target.wait_until_fails("systemctl is-active 'flops-recover*'", timeout=30)
          target.succeed("test -s /var/lib/flops/pending && test -L /var/lib/flops/roots/0")
          target.succeed("systemctl stop hold-switch")
          outcome = json.loads(target.succeed(worker + " recover").splitlines()[-1])
          assert outcome["result"] == "rolled-back", outcome
          assert json.loads(target.succeed(worker + " recover")) == {"type": "hello", "protocol": 3}
          check_recovery(original)

      with subtest("recovery waits for the switch lock after the worker dies"):
          original = generations()
          start_trial()
          token = target.succeed("cat /run/flops/token").strip()
          target.succeed(
              f"flock {switch_lock} sh -ec 'systemctl kill --signal=KILL flops-session-*.service; "
              f"echo {token} > /run/flops/confirmation; sleep 3'"
          )
          target.wait_until_fails("test -e /var/lib/flops/pending", timeout=14)
          check_recovery(original)
          target.fail("test -e /run/flops/confirmation")

      start_trial()
      target.reboot()
      target.wait_for_unit("multi-user.target")
      target.wait_until_fails("test -e /var/lib/flops/pending", timeout=30)
      check_paths(before, before, before)

      deployer.wait_for_open_port(22, addr="target")
      def deploy(command, expected_status=0):
          status, reply = deployer.execute(cli + command + " > /root/result")
          outcome = json.loads(deployer.succeed("cat /root/result"))["machines"][0]
          assert status == expected_status, (status, reply, outcome)
          assert outcome["result"] == ("confirmed" if status == 0 else "rolled-back"), outcome
          return outcome["verification"]

      def fail_recovery():
          target.succeed("touch /var/lib/fail-switch /run/fail-boot")
          status, reply = deployer.execute(cli + "apply target")
          outcome = json.loads(reply)["machines"][0]
          assert status == 1 and outcome["result"] == "failed", outcome
          target.wait_until_fails("systemctl is-active 'flops-recover*'", timeout=30)
          status, reply = deployer.execute(cli + "apply target")
          message = json.loads(reply)["machines"][0]["error"]["message"]
          assert status == 2 and "failed to recover an interrupted trial" in message, reply
          target.succeed("test -s /var/lib/flops/pending")

      invocation = target.succeed("systemctl show -P InvocationID hello.service")
      checked = deploy("apply target --test --to '#12'")
      assert checked["restarts"] == {"hello.service": "match"}, checked
      check_paths("${changed}", before, before)
      assert target.succeed("systemctl show -P InvocationID hello.service") != invocation
      target.succeed(before + "/bin/switch-to-configuration test")

      with subtest("a switch leaves a pending trial for boot recovery"):
          fail_recovery()
          target.succeed("rm /var/lib/fail-switch")
          target.succeed(f"nix-env -p {profile} --set ${changed}")
          target.succeed("${changed}/bin/switch-to-configuration switch")
          target.wait_until_fails("systemctl is-active flops-recover.service", timeout=30)
          target.succeed("test -s /var/lib/flops/pending && test -s /var/lib/flops/activation")
          check_generation(2)
          target.reboot()
          target.wait_for_unit("multi-user.target")
          target.wait_until_fails("test -e /var/lib/flops/pending", timeout=30)
          target.fail("test -e /var/lib/flops/activation")
          check_paths(before, before, before)
          check_generation(1)
          deployer.wait_for_open_port(22, addr="target")

      with subtest("after a fix the first retry recovers and the second deploys"):
          original = generations()
          fail_recovery()
          target.succeed("rm /var/lib/fail-switch")
          status, reply = deployer.execute(cli + "apply target")
          message = json.loads(reply)["machines"][0]["error"]["message"]
          assert status == 2 and "recovered an interrupted trial" in message, reply
          check_recovery(original)
          checked = deploy("apply target")
          assert checked["restarts"] == {"hello.service": "match"}, checked
          assert checked["result"] == "match", checked
          check_paths("${changed}", "${changed}", "${changed}")
          check_generation(2)

      with subtest("a failed rollback restores generation 2"):
          target.succeed("touch /run/fail-boot")
          assert deploy("rollback target", 1)["result"] == "match"
          check_paths("${changed}", "${changed}", "${changed}")
          check_generation(2)

      with subtest("rollback selects generation 1 without creating a generation"):
          assert deploy("rollback target")["result"] == "match"
          check_paths(before, before, before)
          check_generation(1)
          target.fail("test -L " + profile + "-3-link")

      with subtest("generation 1 has no previous generation"):
          status, reply = deployer.execute(cli + "rollback target")
          assert status == 2, (status, reply)
          assert "no previous generation" in json.loads(reply)["machines"][0]["error"]["message"], reply
          check_generation(1)

      with subtest("manual repair survives a switch and a reboot"):
          fail_recovery()
          target.succeed("rm /var/lib/flops/pending")
          target.succeed("rm /var/lib/fail-switch")
          target.succeed(f"nix-env -p {profile} --set ${changed}")
          target.succeed("${changed}/bin/switch-to-configuration switch")
          target.succeed("rm /var/lib/flops/roots/*")
          check_paths("${changed}", "${changed}", "${changed}")
          repaired = target.succeed("readlink " + profile)
          target.reboot()
          target.wait_for_unit("multi-user.target")
          assert target.succeed("readlink " + profile) == repaired
          check_paths(before, "${changed}", "${changed}")
          deployer.wait_for_open_port(22, addr="target")
          deploy("apply target")
          check_paths("${changed}", "${changed}", "${changed}")
          deploy("rollback target")
          check_paths(before, before, before)

      target.succeed("touch /run/fail-boot")
      assert deploy("apply target", 1)["result"] == "match"
      check_paths(before, before, before)
      check_generation(1)

      target.succeed("systemd-run --collect --unit unexpected ${pkgs.python3}/bin/python3 -m http.server 8888")
      target.wait_for_open_port(8888)
      checked = deploy("apply target --confirm-timeout 3", 1)
      assert checked["ports"]["unexpected"] == ["tcp/8888"], checked
      target.succeed("systemctl stop unexpected")
      check_paths(before, before, before)

      deployer.succeed("touch /root/disconnect")
      assert deploy("apply target --to '#12' --confirm-timeout 3", 75) is None
      check_paths(before, before, before)

      with subtest("a failed rollback restores the generation even when both paths match"):
          for number in (10, 11):
              target.succeed(f"ln -s {before} {profile}-{number}-link")
          target.succeed(f"nix-env -p {profile} --switch-generation 11")
          target.succeed("touch /run/fail-boot")
          assert deploy("rollback target", 1)["result"] == "match"
          check_generation(11)
          check_paths(before, before, before)

      with subtest("a failed apply removes the new generation from the profile and GRUB"):
          original = generations()
          target.succeed("touch /run/fail-boot")
          assert deploy("apply target", 1)["result"] == "match"
          check_generation(11)
          check_paths(before, before, before)
          restored = generations()
          assert restored == original, restored

      with subtest("a failed unit of the restored system leaves a degraded rollback"):
          original = generations()
          target.succeed("touch /run/fail-boot /run/hello-fail")
          status, reply = deployer.execute(cli + "apply target")
          outcome = json.loads(reply)["machines"][0]
          assert status == 1 and outcome["result"] == "rolled-back", outcome
          assert "failBoot" in outcome["error"]["message"], outcome
          assert "hello.service" in outcome["error"]["message"], outcome
          target.succeed("systemctl is-failed hello.service")
          check_generation(11)
          check_paths(before, before, before)
          assert generations() == original
          target.fail("test -e /var/lib/flops/activation")
          deploy("apply target")
          check_paths("${changed}", "${changed}", "${changed}")
          check_generation(12)
          target.succeed("systemctl is-active hello.service")
          target.succeed("rm /run/hello-fail")

      with subtest("the previous CLI can upgrade a machine after the new CLI refuses"):
          deployer.succeed("nix --extra-experimental-features nix-command copy --no-check-sigs --to ssh-ng://root@target ${previous}")
          target.succeed(f"nix-env -p {profile} --set ${previous}")
          target.succeed("${previous}/bin/switch-to-configuration switch")
          target.succeed("test -x /run/current-system/flops/deploy")
          status, reply = deployer.execute(cli + "apply target")
          error = json.loads(reply)["machines"][0]["error"]
          assert status == 2 and error["code"] == "protocol-mismatch", (status, reply)
          assert "flops that built the running system" in error["message"], error
          assert "nixos-rebuild switch --target-host" in error["message"], error
          deployer.succeed("${oldBin} --flake /root/inventory --json apply target")
          check_paths("${changed}", "${changed}", "${changed}")
          target.succeed("test -x /run/current-system/flops/worker")
          deploy("apply target --test --to " + before)
          check_paths(before, "${changed}", "${changed}")
    '';
}
