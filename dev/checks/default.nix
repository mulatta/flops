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

  nixos =
    name:
    ((import ../fixtures/${name}/flake.nix).outputs {
      self.outPath = source name;
      inherit flops nixpkgs;
    }).nixosConfigurations.machine;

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
    iets = flops.inputs.iets.packages.${system}.default;
    pairs = {
      nixos = {
        a = nixos "a";
        b = nixos "b";
        fails = [ ];
      };
      darwin = {
        a = darwinWith "a";
        b = darwinWith "b";
        fails = [ ];
      };
      banner = {
        a = banner (nixos "a");
        b = banner (nixos "b");
        fails = [ "text" ];
      };
    };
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
// import ./fleet.nix {
  inherit
    pkgs
    lib
    flops
    nixpkgs
    ;
  inherit (dev) nix-darwin flake-parts clan-core;
}
// import ./services.nix {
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
    machine = nixos "a";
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

  plan = import ./plan.nix {
    inherit pkgs lib;
    flops = flops.packages.${system}.default;
  };
}
// lib.optionalAttrs (system == "aarch64-darwin") {
  build-darwin = import ./build.nix {
    inherit pkgs;
    machine = darwinWith "a";
    source = source "a";
    expected = ../fixtures/a-inputs.json;
  };
}
