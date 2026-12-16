{
  pkgs,
  lib,
  flops,
  nixpkgs,
  machine,
  darwin,
  source,
}:
let
  with' = modules: machine.extendModules { inherit modules; };

  model = modules: (with' modules).config.flops.model;

  hashes = units: lib.mapAttrs (_: unit: unit.textHash) units;

  probe = command: {
    systemd.services.probe = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig.ExecStart = command;
    };
  };

  hello = package: { pkgs, ... }: probe "${package pkgs}/bin/hello";

  tainted = with' [
    (
      { pkgs, ... }:
      let
        mark = builtins.substring 0 0 "${pkgs.hello}";
      in
      {
        systemd.services.probe = {
          wantedBy = [ "multi-user.target${mark}" ];
          serviceConfig = {
            ExecStart = "${pkgs.hello}/bin/hello";
            StateDirectory = "probe${mark}";
          };
        };
        services.nginx = {
          enable = true;
          virtualHosts."a.example".serverAliases = [ "www.a.example${mark}" ];
        };
        networking.firewall.trustedInterfaces = [ "eth1${mark}" ];
      }
    )
  ];

  contextFree =
    value:
    if builtins.isString value then
      !builtins.hasContext value
    else if builtins.isList value then
      lib.all contextFree value
    else if builtins.isAttrs value then
      lib.all contextFree (lib.attrValues value)
    else
      true;

  base = model [ ];

  firewall = model [
    {
      networking.firewall = {
        allowedTCPPorts = [ 22 ];
        allowedTCPPortRanges = [
          {
            from = 8000;
            to = 8010;
          }
        ];
        allowedUDPPortRanges = [
          {
            from = 60000;
            to = 60010;
            extra = 1;
          }
        ];
        interfaces.eth0.allowedUDPPorts = [ 53 ];
        trustedInterfaces = [ "eth1" ];
      };
    }
  ];

  unmodeled =
    settings:
    (model [
      {
        networking.nftables.enable = true;
        networking.firewall = settings;
      }
    ]).firewall.unmodeled;

  state = model [
    {
      systemd.services.probe = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig = {
          ExecStart = "/bin/true";
          StateDirectory = "probe probe/nested source:alias";
        };
      };
      systemd.services.masked = {
        enable = false;
        serviceConfig.StateDirectory = "masked";
      };
      systemd.tmpfiles.settings.probe = {
        "/var/lib/probe-tmp".d.mode = "0750";
        "/run/probe".d.mode = "0750";
      };
    }
  ];

  vhosts = model [
    {
      services.nginx = {
        enable = true;
        virtualHosts."a.example".serverAliases = [ "www.a.example" ];
        virtualHosts.b = {
          serverName = "b.example";
        };
      };
    }
  ];

  nixInstantiate =
    name: module: script:
    pkgs.runCommand name { nativeBuildInputs = [ pkgs.nix ]; } ''
      export HOME=$TMPDIR NIX_STATE_DIR=$TMPDIR/state NIX_LOG_DIR=$TMPDIR/log
      evaluate() {
        nix-instantiate --store dummy:// --option allow-import-from-derivation false \
          --eval --strict --json --expr ${lib.escapeShellArg ''
            ((import ${source}/flake.nix).outputs {
              self.outPath = ${source};
              flops.nixosModules.default = {
                imports = [
                  ${flops}/nix/module/nixos.nix
                  ${module}
                ];
              };
              nixpkgs.lib.nixosSystem = args: import ${nixpkgs}/nixos/lib/eval-config.nix ({ system = null; } // args);
            }).nixosConfigurations.machine.config.flops.model
          ''}
      }
      ${script}
      touch $out
    '';
in
{
  model-units =
    let
      a = model [ (probe "/bin/true a") ];
      b = model [ (probe "/bin/true b") ];
    in
    assert a.units ? "probe.service";
    assert a.units."probe.service".textHash != b.units."probe.service".textHash;
    assert removeAttrs (hashes a.units) [ "probe.service" ] == hashes base.units;
    assert removeAttrs (hashes b.units) [ "probe.service" ] == hashes base.units;
    assert a.units."probe.service".restartIfChanged;
    assert !a.units."probe.service".reloadIfChanged;
    assert a.units."probe.service".stopIfChanged;
    assert a.units."probe.service".wantedBy == [ "multi-user.target" ];
    assert a.units."multi-user.target".restartIfChanged == null;
    assert !(model [ { systemd.services.probe.enable = false; } ]).units ? "probe.service";
    assert base.class == "nixos";
    assert contextFree base;
    assert builtins.hasContext (lib.head tainted.config.systemd.services.probe.wantedBy);
    assert contextFree tainted.config.flops.model;
    pkgs.runCommand "model-units" { } "touch $out";

  model-stdenv =
    let
      gcc = model [ (hello (pkgs: pkgs.hello)) ];
      clang = model [ (hello (pkgs: pkgs.hello.override { stdenv = pkgs.clangStdenv; })) ];
    in
    assert gcc.units."probe.service".textHash != clang.units."probe.service".textHash;
    assert removeAttrs (hashes gcc.units) [ "probe.service" ] == hashes base.units;
    assert removeAttrs (hashes clang.units) [ "probe.service" ] == hashes base.units;
    pkgs.runCommand "model-stdenv" { } "touch $out";

  model-no-build =
    nixInstantiate "model-no-build"
      (builtins.toFile "probe.nix" ''
        { systemd.services.probe.serviceConfig.ExecStart = "/bin/true"; }
      '')
      ''
        evaluate > model.json
        grep -qF '"probe.service"' model.json
        grep -qF '"class":"nixos"' model.json
        grep -qF '"stateVersion":"26.05"' model.json
      '';

  model-no-build-guard =
    nixInstantiate "model-no-build-guard"
      (builtins.toFile "ifd.nix" ''
        { pkgs, ... }:
        {
          systemd.services.probe.serviceConfig.ExecStart = builtins.readFile (pkgs.writeText "command" "/bin/true");
        }
      '')
      ''
        if evaluate 2> error; then
          echo "evaluation succeeded" >&2
          exit 1
        fi
        grep -F -- "-command.drv" error
      '';

  model-firewall =
    assert firewall.firewall.enable;
    assert firewall.firewall.tcp == [ 22 ];
    assert
      firewall.firewall.tcpRanges == [
        {
          from = 8000;
          to = 8010;
        }
      ];
    assert
      firewall.firewall.udpRanges == [
        {
          from = 60000;
          to = 60010;
        }
      ];
    assert
      firewall.firewall.interfaces.eth0 == {
        tcp = [ ];
        udp = [ 53 ];
        tcpRanges = [ ];
        udpRanges = [ ];
      };
    assert
      lib.sort lib.lessThan firewall.firewall.trustedInterfaces == [
        "eth1"
        "lo"
      ];
    assert firewall.firewall.unmodeled == [ ];
    assert
      (model [
        {
          networking.nat = {
            enable = true;
            externalInterface = "eth0";
            forwardPorts = [
              {
                destination = "10.0.0.2:80";
                sourcePort = 8080;
              }
            ];
          };
        }
      ]).firewall.unmodeled == [ "networking.firewall.extraCommands" ];
    assert unmodeled { } == [ ];
    assert
      (model [
        {
          networking.nftables = {
            enable = true;
            tables.probe = {
              family = "inet";
              content = "chain input { }";
            };
            tables.off = {
              enable = false;
              family = "inet";
              content = "chain input { }";
            };
          };
        }
      ]).firewall.unmodeled == [ "networking.nftables.tables.probe" ];
    assert
      (model [
        {
          networking.nftables.enable = true;
          networking.nat = {
            enable = true;
            externalInterface = "eth0";
            forwardPorts = [
              {
                destination = "10.0.0.2:80";
                sourcePort = 8080;
              }
            ];
          };
        }
      ]).firewall.unmodeled == [ "networking.nftables.tables.nixos-nat" ];
    assert
      unmodeled { extraInputRules = "tcp dport 9 accept"; } == [ "networking.firewall.extraInputRules" ];
    assert unmodeled { extraForwardRules = "accept"; } == [ "networking.firewall.extraForwardRules" ];
    assert
      (model [ { networking.firewall.extraCommands = "iptables -A INPUT -j ACCEPT"; } ])
      .firewall.unmodeled == [ "networking.firewall.extraCommands" ];
    assert
      (model [
        {
          networking.firewall.enable = false;
          networking.nftables = {
            enable = true;
            ruleset = "table inet probe { }";
          };
        }
      ]).firewall.unmodeled == [ "networking.nftables.ruleset" ];
    assert
      (model [
        {
          networking.nftables.enable = true;
          networking.firewall.enable = false;
          networking.nftables.tables.nixos-fw = {
            family = "inet";
            content = "chain input { }";
          };
        }
      ]).firewall.unmodeled == [ "networking.nftables.tables.nixos-fw" ];
    assert
      (model [
        {
          networking.nftables.enable = true;
          networking.nftables.tables.nixos-fw.content = "chain probe { }";
        }
      ]).firewall.unmodeled == [ "networking.nftables.tables.nixos-fw" ];
    assert
      (model [
        {
          networking.firewall.enable = false;
          networking.nftables = {
            enable = true;
            rulesetFile = builtins.toFile "ruleset.nft" "table inet probe { }";
          };
        }
      ]).firewall.unmodeled == [ "networking.nftables.rulesetFile" ];
    pkgs.runCommand "model-firewall" { } "touch $out";

  model-state =
    assert
      lib.subtractLists base.stateDirs state.stateDirs == [
        "/var/lib/probe"
        "/var/lib/probe/nested"
        "/var/lib/source"
        "/var/lib/probe-tmp"
      ];
    assert lib.all (lib.hasPrefix "/var/lib/") base.stateDirs;
    pkgs.runCommand "model-state" { } "touch $out";

  model-vhosts =
    assert base.vhosts == [ ];
    assert
      lib.sort lib.lessThan vhosts.vhosts == [
        "a.example"
        "b.example"
        "www.a.example"
      ];
    pkgs.runCommand "model-vhosts" { } "touch $out";

  model-darwin =
    assert
      darwin.config.flops.model == {
        class = "darwin";
        stateVersion = null;
        units = { };
        firewall = {
          enable = false;
          tcp = [ ];
          udp = [ ];
          tcpRanges = [ ];
          udpRanges = [ ];
          interfaces = { };
          trustedInterfaces = [ ];
          unmodeled = [ ];
        };
        vhosts = [ ];
        stateDirs = [ ];
      };
    pkgs.runCommand "model-darwin" { } "touch $out";
}
