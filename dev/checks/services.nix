{
  pkgs,
  lib,
  flops,
  nixpkgs,
  nix-darwin,
}:
let
  source = builtins.path {
    path = ../fixtures/fleet;
    name = "source";
  };

  services = ../fixtures/services;

  fleet =
    modules:
    flops.lib.fleet {
      inputs = {
        inherit nixpkgs nix-darwin;
        self = {
          outPath = source;
          sourceInfo = { };
        };
      };
      modules = [ ../fixtures/fleet/flops.nix ] ++ modules;
    };

  evalError = import ./eval-error.nix {
    inherit
      pkgs
      lib
      flops
      nixpkgs
      source
      ;
  };

  evaluates = value: (builtins.tryEval (builtins.deepSeq value true)).success;

  pass =
    name: checks:
    pkgs.runCommand name { } ''
      ${lib.concatMapStrings (check: ": ${check}\n") checks}
      touch $out
    '';

  linux = {
    class = "nixos";
    system = "x86_64-linux";
    modules = [ ../fixtures/fleet/nixos.nix ];
  };

  external =
    configurations: name:
    nixpkgs.lib.nixosSystem {
      modules = [
        ../fixtures/fleet/nixos.nix
        configurations.flops.externalModules.${name}
        { nixpkgs.hostPlatform = "x86_64-linux"; }
      ];
    };

  probes = configuration: configuration.config.probe or { };

  machinesOf = roles: lib.mapAttrs (_: role: lib.attrNames role.machines) roles;

  members = fleet [
    {
      machines.web2 = linux // {
        tags = [ "server" ];
      };
      machines.db = linux;
      services.membership = {
        module = services + "/probe.nix";
        roles.server.machines.db = { };
        roles.server.machines.web1 = { };
        roles.agent.tags = [
          "server"
          "darwin"
        ];
        roles.agent.exclude = [ "web2" ];
        roles.viewer.machines.laptop = { };
        roles.viewer.machines.db = { };
        roles.viewer.exclude = [ "db" ];
      };
    }
  ];

  memberProbes = {
    web1 = probes members.nixosConfigurations.web1;
    web2 = probes members.nixosConfigurations.web2;
    db = probes members.nixosConfigurations.db;
    laptop = probes members.darwinConfigurations.laptop;
    ext = probes (external members "ext");
  };

  layered = fleet [
    {
      machines.web2 = linux // {
        tags = [ "server" ];
      };
      services.settings = {
        module = services + "/settings.nix";
        roles.replace.settings = {
          labels.env = "prod";
          targets = [ "a" ];
        };
        roles.replace.machines.web1.settings = {
          labels.rack = "r1";
          targets = [ "b" ];
        };
        roles.replace.machines.ext = { };
        roles.keep.settings = {
          labels.env = "prod";
          port = 80;
        };
        roles.keep.machines.web1.settings.port = 8080;
        roles.keep.tags = [ "server" ];
      };
      services.defaults = {
        module = services + "/settings.nix";
        roles.replace.machines.web1 = { };
      };
    }
  ];

  settingsOf = configuration: lib.mapAttrs (_: role: role.settings) (probes configuration).settings;

  isolated = fleet [
    {
      machines.A = linux;
      machines.B = linux // {
        modules = [ (throw "B forced") ];
      };
      machines.C = linux;
      services.strict = {
        module = services + "/strict.nix";
        roles.server.machines.A = { };
        roles.agent.machines.B.settings.answer = 42;
        roles.agent.machines.C = { };
      };
    }
  ];

  strictArgs = (probes isolated.nixosConfigurations.A).strict.server;

  limited = roles: {
    services.limited = {
      module = services + "/limited.nix";
      inherit roles;
    };
  };

  rejected = name: message: module: [
    (evalError name message module "flops.data")
    (evalError "${name}-configuration" message module
      "nixosConfigurations.web1.config.system.build.toplevel.drvPath"
    )
  ];
in
{
  services-membership =
    assert
      lib.mapAttrs (_: lib.mapAttrs (_: lib.attrNames)) memberProbes == {
        web1.membership = [
          "agent"
          "server"
        ];
        web2 = { };
        db.membership = [ "server" ];
        laptop.membership = [ "agent" ];
        ext.membership = [ "agent" ];
      };
    assert
      machinesOf memberProbes.web1.membership.server.roles == {
        server = [
          "db"
          "web1"
        ];
        agent = [
          "ext"
          "laptop"
          "web1"
        ];
        viewer = [ "laptop" ];
      };
    assert memberProbes.web1.membership.server.via == "nixosModule";
    assert memberProbes.laptop.membership.agent.via == "darwinModule";
    assert
      memberProbes.web1.membership.agent.machine == {
        name = "web1";
        class = "nixos";
        tags = [ "server" ];
      };
    assert memberProbes.web1.membership.agent.instanceName == "membership";
    assert members.flops.data.machines ? web2;
    pass "services-membership" [ ];

  services-settings =
    assert
      (settingsOf layered.nixosConfigurations.web1) == {
        replace = {
          labels.rack = "r1";
          targets = [ "b" ];
        };
        keep = {
          labels.env = "prod";
          port = 8080;
        };
      };
    assert
      (settingsOf layered.nixosConfigurations.web2) == {
        keep = {
          labels.env = "prod";
          port = 80;
        };
      };
    assert
      (settingsOf (external layered "ext")) == {
        replace = {
          labels.env = "prod";
          targets = [ "a" ];
        };
        keep = {
          labels.env = "prod";
          port = 80;
        };
      };
    assert
      (probes layered.nixosConfigurations.web1).defaults.replace.settings == {
        labels = { };
        targets = [ ];
      };
    assert
      (probes layered.nixosConfigurations.web1).settings.keep.roles.keep.machines.web2.settings == {
        labels.env = "prod";
        port = 80;
      };
    pass "services-settings" [ ];

  services-arguments =
    assert evaluates strictArgs;
    assert
      lib.attrNames strictArgs == [
        "instanceName"
        "machine"
        "roles"
        "settings"
        "via"
      ];
    assert
      lib.mapAttrs (_: lib.attrNames) strictArgs.roles.agent.machines == {
        B = [
          "class"
          "settings"
          "tags"
        ];
        C = [
          "class"
          "settings"
          "tags"
        ];
      };
    assert strictArgs.roles.agent.machines.B.settings == { answer = 42; };
    assert !evaluates (probes isolated.nixosConfigurations.C);
    assert !evaluates isolated.nixosConfigurations.B.config.system.build.toplevel.drvPath;
    pass "services-arguments" [
      (evalError "services-arguments-guard" "agent perInstance forced" ''
        {
          machines.C = {
            class = "nixos";
            system = "x86_64-linux";
            modules = [ ${../fixtures/fleet}/nixos.nix ];
          };
          services.strict = {
            module = ${services}/strict.nix;
            roles.agent.machines.C = { };
          };
        }
      '' "nixosConfigurations.C.config.probe")
    ];

  services-constraints =
    assert evaluates (fleet [ (limited { server.machines.web1 = { }; }) ]).flops.data;
    assert !evaluates (fleet [ (limited { server.tags = [ "server" ]; }) ]).flops.data;
    assert !evaluates (fleet [ (limited { agent.machines.web1 = { }; }) ]).flops.data;
    assert
      !evaluates
        (fleet [
          {
            services.a = {
              module = services + "/unlimited.nix";
              roles.server.machines.web1 = { };
            };
            services.b = {
              module = services + "/limited.nix";
              roles.server.machines.web1 = { };
            };
          }
        ]).flops.data;
    pass "services-constraints" (
      rejected "services-max"
        "flops: service instance limited: role server has 2 machines, but service limited allows at most 1"
        ''
          {
            services.limited = {
              module = ${services}/limited.nix;
              roles.server.tags = [ "server" ];
            };
          }
        ''
      ++
        rejected "services-min"
          "flops: service instance limited: role server has 0 machines, but service limited needs at least 1"
          ''
            {
              services.limited = {
                module = ${services}/limited.nix;
                roles.agent.machines.web1 = { };
              };
            }
          ''
      ++
        rejected "services-max-instances" "flops: service limited has 2 instances, but allows at most 1"
          ''
            {
              services.one = {
                module = ${services}/limited.nix;
                roles.server.machines.web1 = { };
              };
              services.two = {
                module = ${services}/limited.nix;
                roles.server.machines.web1 = { };
              };
            }
          ''
    );

  services-declaration = pass "services-declaration" (
    rejected "services-undeclared-machine"
      "flops: service instance probe: role server names undeclared machine web9"
      ''
        {
          services.probe = {
            module = ${services}/probe.nix;
            roles.server.machines.web9 = { };
          };
        }
      ''
    ++
      rejected "services-undeclared-exclude"
        "flops: service instance probe: role server names undeclared machine web9"
        ''
          {
            services.probe = {
              module = ${services}/probe.nix;
              roles.server.exclude = [ "web9" ];
            };
          }
        ''
    ++
      rejected "services-undeclared-tag"
        "flops: service instance probe: role server selects undeclared tag missing"
        ''
          {
            services.probe = {
              module = ${services}/probe.nix;
              roles.server.tags = [ "missing" ];
            };
          }
        ''
    ++
      rejected "services-undeclared-role"
        "flops: service instance probe: role client is not a role of service probe"
        ''
          {
            services.probe = {
              module = ${services}/probe.nix;
              roles.client.machines.web1 = { };
            };
          }
        ''
  );

  services-class =
    assert evaluates
      (fleet [
        {
          services.x = {
            module = services + "/arguments.nix";
            roles.server.machines.web1 = { };
          };
        }
      ]).flops.data;
    pass "services-class" (
      rejected "services-classless"
        "flops: service instance x: the service module does not declare _class = \"flops.service\""
        ''
          {
            services.x = {
              module = ${services}/classless.nix;
              roles.server.machines.web1 = { };
            };
          }
        ''
      ++
        rejected "services-classless-function"
          "flops: service instance x: the service module does not declare _class = \"flops.service\""
          ''
            {
              services.x = {
                module = ${services}/classless-function.nix;
                roles.server.machines.web1 = { };
              };
            }
          ''
      ++
        rejected "services-nixos-class"
          "flops: service instance x: the service module has _class = \"nixos\", not \"flops.service\""
          ''
            {
              services.x = {
                module = ${services}/nixos-class.nix;
                roles.server.machines.web1 = { };
              };
            }
          ''
    );
}
