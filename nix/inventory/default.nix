{ lib }:
{ inputs, modules }:
let
  inventory =
    (lib.evalModules {
      class = "flops.inventory";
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
    inventory.specialArgs
    // {
      inherit self;
    }
    // lib.optionalAttrs (inventory.specialArgs ? inputs) {
      inputs = inventory.specialArgs.inputs // {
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
  }) inventory.machines;

  tags = import ./membership.nix { inherit lib; } inventory;

  instances = import ./instances.nix { inherit lib; } { inherit inventory tags; };

  failures = map (rule: { inherit (rule) name message; }) (
    lib.filter (rule: !rule.assertion) inventory.assertions
  );

  checkedDeclaration =
    if failures != [ ] then
      throw (lib.concatMapStringsSep "\n" (rule: "flops: ${rule.name}: ${rule.message}") failures)
    else
      builtins.deepSeq [
        tags
        (lib.mapAttrs (_: machine: machine.tags) inventory.machines)
      ] null;

  mapCheckedMachines =
    f: lib.mapAttrs (name: machine: builtins.seq checkedDeclaration (f name machine));

  machineModule = name: machine: {
    _class = machine.class;
    imports = [
      {
        nixos = ../module/nixos.nix;
        darwin = ../module/darwin.nix;
      }
      .${machine.class}
    ]
    ++ instances.modules name machine;
    options.flops.machine = lib.mkOption {
      type = lib.types.str;
      internal = true;
      description = "The name of the machine whose module this configuration imports.";
    };
    config = {
      _module.args.inventory = {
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
    nixos = inventory.nixpkgs.lib.nixosSystem;
    darwin =
      if inventory.nix-darwin == null then
        throw "flops: a machine has class darwin, so the inventory needs nix-darwin"
      else
        inventory.nix-darwin.lib.darwinSystem;
  };

  machinePackages =
    name: machine:
    { config, options, ... }:
    let
      overridden =
        option:
        option.highestPrio != (lib.mkOptionDefault null).priority || lib.length option.definitions > 1;
      conflict = lib.findFirst (name: overridden options.nixpkgs.${name}) null [
        "pkgs"
        "overlays"
        "config"
      ];
    in
    {
      options.nixpkgs.pkgs = lib.mkOption {
        default =
          inventory.pkgs.${machine.system}
            or (throw "flops: machine ${name} has no pkgs for ${machine.system}");
        defaultText = lib.literalExpression "inventory.pkgs.${machine.system}";
        apply =
          pkgs:
          let
            mismatch = lib.findFirst (platform: platform.wanted != platform.given) null [
              {
                option = "hostPlatform";
                wanted = config.nixpkgs.hostPlatform.system;
                given = pkgs.stdenv.hostPlatform.system;
                verb = "targets";
              }
              {
                option = "buildPlatform";
                wanted = config.nixpkgs.buildPlatform.system;
                given = pkgs.stdenv.buildPlatform.system;
                verb = "builds on";
              }
            ];
          in
          if conflict != null then
            throw "flops: machine ${name} sets nixpkgs.${conflict}. Set inventory.pkgs.${machine.system} instead."
          else if mismatch != null then
            throw "flops: machine ${name} sets nixpkgs.${mismatch.option} to ${mismatch.wanted}, but inventory.pkgs.${machine.system} ${mismatch.verb} ${mismatch.given}"
          else
            pkgs;
      };
      config.nixpkgs.hostPlatform = lib.mkDefault machine.system;
    };

  configurations =
    class:
    mapCheckedMachines (
      name: machine:
      systemFunctions.${class} {
        inherit specialArgs;
        modules = machine.modules ++ [
          (machineModule name machine)
          (machinePackages name machine)
        ];
      }
    ) (lib.filterAttrs (_: machine: machine.class == class && !machine.external) inventory.machines);

  unused = lib.attrNames (lib.filterAttrs (tag: _: tags.${tag}.machines == [ ]) inventory.tags);
in
{
  nixosConfigurations = configurations "nixos";
  darwinConfigurations = configurations "darwin";
  flops = {
    data = builtins.seq instances.check (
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
          }) inventory.machines;
          inherit tags;
          assertions = failures;
        }
    );
    externalModules = mapCheckedMachines machineModule (
      lib.filterAttrs (_: machine: machine.external) inventory.machines
    );
    checks = import ./checks.nix {
      inherit lib inventory;
      inherit (inputs) self;
    };
  };
}
