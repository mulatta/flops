{ lib }:
{ inputs, modules }:
let
  fleet =
    (lib.evalModules {
      class = "flops.fleet";
      specialArgs = { inherit inputs; };
      modules = [ ./options.nix ] ++ modules;
    }).config;

  fetchMetadata = [
    "rev"
    "shortRev"
    "dirtyRev"
    "dirtyShortRev"
    "revCount"
    "lastModified"
    "lastModifiedDate"
    "submodules"
  ];

  self = removeAttrs inputs.self fetchMetadata // {
    sourceInfo = removeAttrs inputs.self.sourceInfo fetchMetadata;
  };

  specialArgs =
    fleet.specialArgs
    // {
      inherit self;
    }
    // lib.optionalAttrs (fleet.specialArgs ? inputs) {
      inputs = fleet.specialArgs.inputs // {
        inherit self;
      };
    };

  core = lib.attrNames (
    (lib.evalModules {
      specialArgs = { inherit inputs; };
      modules = [ ./options.nix ];
    }).options.machines.type.getSubOptions
      [ ]
  );

  factsOf = machine: removeAttrs machine core;

  machines = lib.mapAttrs (_: machine: {
    inherit (machine) class system tags;
    facts = factsOf machine;
  }) fleet.machines;

  tags = import ./membership.nix { inherit lib; } fleet;

  services = import ./services.nix { inherit lib; } { inherit fleet tags; };

  checkedDeclaration = builtins.deepSeq [
    tags
    (lib.mapAttrs (_: machine: machine.tags) fleet.machines)
  ] { };

  machineModule = name: machine: {
    _class = machine.class;
    imports = [
      checkedDeclaration
      {
        nixos = ../module/nixos.nix;
        darwin = ../module/darwin.nix;
      }
      .${machine.class}
    ]
    ++ services.modules name machine;
    options.flops.machine = lib.mkOption {
      type = lib.types.str;
      internal = true;
      description = "The fleet machine whose module this configuration imports.";
    };
    config = {
      _module.args.fleet = {
        machine = name;
        inherit machines;
      };
      flops = {
        flake = self;
        machine = name;
        revision = inputs.self.rev or inputs.self.dirtyRev or null;
      };
    };
  };

  systemFunctions = {
    nixos = fleet.nixpkgs.lib.nixosSystem;
    darwin =
      if fleet.nix-darwin == null then
        throw "flops: a machine has class darwin, so the fleet needs nix-darwin"
      else
        fleet.nix-darwin.lib.darwinSystem;
  };

  configurations =
    class:
    lib.mapAttrs (
      name: machine:
      systemFunctions.${class} {
        inherit specialArgs;
        modules = machine.modules ++ [
          (machineModule name machine)
          { nixpkgs.hostPlatform = lib.mkDefault machine.system; }
        ];
      }
    ) (lib.filterAttrs (_: machine: machine.class == class && !machine.external) fleet.machines);

  unused = lib.attrNames (lib.filterAttrs (tag: _: tags.${tag}.machines == [ ]) fleet.tags);
in
{
  nixosConfigurations = configurations "nixos";
  darwinConfigurations = configurations "darwin";
  flops = {
    data = builtins.seq services.check (
      lib.warnIf (unused != [ ])
        "flops: declared tags that no machine has: ${lib.concatStringsSep ", " unused}"
        {
          machines = lib.mapAttrs (_: machine: {
            inherit (machine)
              class
              system
              targetHost
              tags
              external
              attrPath
              confirmTimeout
              ;
            facts = factsOf machine;
          }) fleet.machines;
          inherit tags;
        }
    );
    externalModules = lib.mapAttrs machineModule (
      lib.filterAttrs (_: machine: machine.external) fleet.machines
    );
    checks = import ./checks.nix {
      inherit lib fleet;
      inherit (inputs) self;
    };
  };
}
