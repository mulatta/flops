{
  flops,
  dev,
  system,
}:
let
  inherit (flops.inputs) nixpkgs;
  inherit (dev) nix-darwin;
  inherit (nixpkgs) lib;
  pkgs = nixpkgs.legacyPackages.${system};

  source =
    name:
    builtins.path {
      path = ../fixtures + "/${name}";
      name = "source";
    };

  nixosWith =
    name: meta:
    ((import ../fixtures/${name}/flake.nix).outputs {
      self = meta // {
        outPath = source name;
      };
      inherit flops nixpkgs;
    }).nixosConfigurations.machine;

  nixos = name: nixosWith name { };

  darwin =
    modules:
    nix-darwin.lib.darwinSystem {
      modules = [
        {
          nixpkgs.hostPlatform = "aarch64-darwin";
          system.stateVersion = 6;
        }
      ]
      ++ modules;
    };

  darwinWith =
    name:
    darwin [
      flops.darwinModules.default
      { flops.flake.outPath = source name; }
    ];

  linked = machine: machine.extendModules { modules = [ { flops.source.enable = true; } ]; };

  banner =
    machine:
    machine.extendModules {
      modules = [
        (
          { config, ... }:
          {
            system.systemBuilderCommands = "cp ${config.flops.flake}/README.md $out/banner";
          }
        )
      ];
    };
in
{
  source-only = import ./source-only.nix {
    inherit pkgs;
    inherit (pkgs) iets;
    pairs = {
      nixos = {
        a = linked (nixos "a");
        b = linked (nixos "b");
        fails = [ ];
      };
      darwin = {
        a = linked (darwinWith "a");
        b = linked (darwinWith "b");
        fails = [ ];
      };
      unlinked = {
        a = nixosWith "a" { rev = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"; };
        b = nixosWith "b" { rev = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"; };
        fails = [ ];
      };
      commit = {
        a = nixosWith "a" { rev = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"; };
        b = nixosWith "a" { dirtyRev = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-dirty"; };
        fails = [ ];
      };
      source-and-commit = {
        a = linked (nixos "a");
        b = linked (nixosWith "b" { rev = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"; });
        fails = [ ];
      };
      banner = {
        a = banner (linked (nixos "a"));
        b = banner (linked (nixos "b"));
        fails = [ "text" ];
      };
    };
  };

  revision = import ./revision.nix {
    inherit pkgs lib;
    machine = meta: nixosWith "a" meta;
  };

  flake-twice = import ./flake-twice.nix {
    inherit
      pkgs
      lib
      flops
      nixpkgs
      ;
    source = source "a";
  };

  class = import ./class.nix {
    inherit pkgs flops;
    nixos =
      modules:
      lib.nixosSystem {
        modules = [ { nixpkgs.hostPlatform = "x86_64-linux"; } ] ++ modules;
      };
    inherit darwin;
  };
}
// import ./spec.nix { inherit pkgs; }
// import ./state.nix {
  inherit pkgs lib;
  nixos = modules: (nixos "a").extendModules { inherit modules; };
  darwin =
    modules:
    darwin (
      [
        flops.darwinModules.default
        { flops.flake.outPath = source "a"; }
      ]
      ++ modules
    );
  bare =
    modules:
    lib.nixosSystem {
      modules = [
        flops.nixosModules.default
        {
          nixpkgs.hostPlatform = "x86_64-linux";
          boot.loader.grub.enable = false;
          fileSystems."/" = {
            device = "none";
            fsType = "tmpfs";
          };
        }
      ]
      ++ modules;
    };
  source = source "a";
}
// import ./model.nix {
  inherit
    pkgs
    lib
    flops
    nixpkgs
    ;
  machine = nixos "a";
  darwin = darwinWith "a";
  source = source "a";
}
// import ./inventory.nix {
  inherit
    pkgs
    lib
    flops
    nixpkgs
    ;
  inherit (dev) nix-darwin flake-parts clan-core;
}
// import ./instances.nix {
  inherit
    pkgs
    lib
    flops
    nixpkgs
    ;
  inherit (dev) nix-darwin;
}
// lib.optionalAttrs (system == "x86_64-linux") {
  build-nixos = import ./build.nix {
    inherit pkgs;
    machine = linked (nixos "a");
    source = source "a";
    expected = ../fixtures/a-inputs.json;
  };

  disabled = import ./disabled.nix {
    inherit pkgs lib;
    machine = nixos "a";
    source = source "a";
    sourceWithoutLock = builtins.path {
      path = ../fixtures/a;
      name = "source";
      filter = path: _: baseNameOf path != "flake.lock";
    };
  };

  inputs = import ./inputs.nix {
    inherit pkgs lib;
    machine = nixos "a";
    source = source "rel";
    expected = ../fixtures/rel-inputs.json;
  };

  fallback = import ./fallback.nix {
    inherit
      pkgs
      lib
      flops
      nixpkgs
      ;
  };

  plan = import ./plan.nix {
    inherit pkgs lib;
    flops = flops.packages.${system}.default;
    inherit (dev) previous-flops;
  };

  systemd-boot = import ./systemd-boot.nix {
    inherit pkgs lib;
    flops = flops.packages.${system}.default;
  };
}
// lib.optionalAttrs (system == "aarch64-darwin") {
  build-darwin = import ./build.nix {
    inherit pkgs;
    machine = linked (darwinWith "a");
    source = source "a";
    expected = ../fixtures/a-inputs.json;
  };
}
