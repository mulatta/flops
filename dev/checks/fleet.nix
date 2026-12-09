{
  pkgs,
  lib,
  flops,
  nixpkgs,
  nix-darwin,
  flake-parts,
  clan-core,
}:
let
  inherit (pkgs.stdenv.hostPlatform) system;

  source = builtins.path {
    path = ../fixtures/fleet;
    name = "source";
  };

  narHash = "sha256-CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCA=";

  fetchMetadata = {
    rev = "feedfacefeedfacefeedfacefeedfacefeedface";
    shortRev = "feedfac";
    dirtyRev = "feedfacefeedfacefeedfacefeedfacefeedface-dirty";
    dirtyShortRev = "feedfac-dirty";
    revCount = 7;
    lastModified = 1600000000;
    lastModifiedDate = "20200913122640";
    submodules = false;
  };

  flake =
    outputs:
    let
      inputs = {
        inherit
          self
          nixpkgs
          nix-darwin
          flake-parts
          clan-core
          ;
      };
      self =
        fetchMetadata
        // {
          _type = "flake";
          outPath = source;
          inherit narHash;
          sourceInfo = fetchMetadata // {
            outPath = source;
            inherit narHash;
          };
          inputs = removeAttrs inputs [ "self" ];
        }
        // outputs inputs;
    in
    self;

  fleet =
    modules: extra:
    flake (
      inputs:
      let
        outputs = flops.lib.fleet { inherit inputs modules; };
      in
      outputs // extra inputs.self outputs
    );

  fixture = fleet [ ../fixtures/fleet/flops.nix ] (_: _: { });

  withFixture = module: fleet [ ../fixtures/fleet/flops.nix module ] (_: _: { });

  nixos = modules: nixpkgs.lib.nixosSystem { modules = [ ../fixtures/fleet/nixos.nix ] ++ modules; };

  linux = {
    class = "nixos";
    system = "x86_64-linux";
  };

  evaluates = value: (builtins.tryEval (builtins.deepSeq value true)).success;

  evalError =
    name: message: module: attribute:
    pkgs.runCommand name { nativeBuildInputs = [ pkgs.nix ]; } ''
      export HOME=$TMPDIR NIX_STATE_DIR=$TMPDIR/state NIX_LOG_DIR=$TMPDIR/log
      if nix-instantiate --store dummy:// --eval --strict --expr ${lib.escapeShellArg ''
        let
          lib = import ${nixpkgs}/lib;
          nixpkgs.lib.nixosSystem = args: import ${nixpkgs}/nixos/lib/eval-config.nix ({ system = null; } // args);
          fleet = import ${flops}/nix/fleet { inherit lib; } {
            inputs = {
              inherit nixpkgs;
              self = {
                outPath = ${source};
                sourceInfo = { };
              };
            };
            modules = [
              ${../fixtures/fleet}/flops.nix
              ${module}
            ];
          };
        in
        fleet.${attribute}
      ''} 2> error; then
        echo "evaluation succeeded" >&2
        exit 1
      fi
      grep -F ${lib.escapeShellArg message} error
      touch $out
    '';

  drv = configuration: configuration.config.system.build.toplevel.drvPath;

  pass =
    name: checks:
    pkgs.runCommand name { } ''
      ${lib.concatMapStrings (check: ": ${check}\n") checks}
      touch $out
    '';

  probe =
    { self, inputs, ... }:
    {
      options.probe = lib.mkOption { type = lib.types.raw; };
      config.probe = { inherit self inputs; };
    };

  stripped = value: lib.all (name: !(value ? ${name})) (lib.attrNames fetchMetadata);

  probed = (withFixture { machines.web1.modules = [ probe ]; }).nixosConfigurations.web1.config;

  probedWithArgs =
    (withFixture (
      { inputs, ... }:
      {
        machines.web1.modules = [ probe ];
        specialArgs = {
          inherit inputs;
          inherit (inputs) self;
        };
      }
    )).nixosConfigurations.web1.config;

  lazy = fleet [
    {
      machines.A = linux // {
        modules = [ ../fixtures/fleet/web1 ];
      };
      machines.B = linux // {
        modules = [ (throw "B forced") ];
      };
      machines.C = linux // {
        external = true;
      };
    }
  ] (_: _: { });

  recursive =
    fleet
      [
        {
          machines.C = linux // {
            external = true;
          };
        }
      ]
      (
        self: outputs: {
          nixosConfigurations = outputs.nixosConfigurations // {
            C = nixos [
              self.flops.externalModules.C
              { nixpkgs.hostPlatform = "x86_64-linux"; }
            ];
          };
        }
      );

  broken =
    fleet
      [
        {
          machines.missing = linux // {
            external = true;
          };
          machines.noimport = linux // {
            external = true;
          };
          machines.wrongclass = linux // {
            class = "darwin";
            external = true;
          };
          machines.platform = linux // {
            system = "aarch64-linux";
            external = true;
          };
          machines.borrower = linux // {
            external = true;
          };
          machines.lender = linux // {
            external = true;
          };
        }
      ]
      (
        self: _: {
          nixosConfigurations = {
            noimport = nixos [ { nixpkgs.hostPlatform = "x86_64-linux"; } ];
            platform = nixos [
              self.flops.externalModules.platform
              { nixpkgs.hostPlatform = "x86_64-linux"; }
            ];
            borrower = nixos [
              self.flops.externalModules.lender
              { nixpkgs.hostPlatform = "x86_64-linux"; }
            ];
          };
          darwinConfigurations.wrongclass = nixos [ { nixpkgs.hostPlatform = "x86_64-linux"; } ];
        }
      );

  failure = name: pkgs.testers.testBuildFailure broken.flops.checks.${system}."flops-${name}";

  partsOn =
    systems: modules: declaration:
    flake (
      inputs:
      flake-parts.lib.mkFlake { inherit inputs; } {
        inherit systems;
        imports = [ flops.flakeModules.default ] ++ modules;
        flops = declaration;
      }
    );

  parts = partsOn [ system ];

  partsWith = modules: parts modules { imports = [ ../fixtures/fleet/flops.nix ]; };
in
{
  fleet-data =
    assert fixture.flops.data == lib.importJSON ../fixtures/fleet-data.json;
    pass "fleet-data" [ ];

  fleet-generated =
    let
      web1 = fixture.nixosConfigurations.web1;
      laptop = fixture.darwinConfigurations.laptop;
    in
    assert web1.config.networking.hostName == "web1";
    assert web1.config.flops.flake.outPath == source;
    assert laptop.config.flops.flake.outPath == source;
    assert evaluates (drv web1);
    assert evaluates (drv laptop);
    assert lib.attrNames fixture.nixosConfigurations == [ "web1" ];
    assert lib.attrNames fixture.darwinConfigurations == [ "laptop" ];
    pass "fleet-generated" [
      fixture.flops.checks.${system}.flops-web1
      fixture.flops.checks.${system}.flops-laptop
    ];

  fleet-self =
    assert stripped probed.probe.self;
    assert stripped probed.probe.self.sourceInfo;
    assert stripped probed.probe.inputs.self;
    assert stripped probed.flops.flake;
    assert probed.probe.self.outPath == source;
    assert probed.probe.self.narHash == narHash;
    assert probed.probe.inputs.self.outPath == source;
    assert probed.probe.self ? flops;
    assert stripped probedWithArgs.probe.self;
    assert stripped probedWithArgs.probe.inputs.self;
    pass "fleet-self" [ ];

  fleet-tags =
    assert evaluates fixture.flops.data;
    assert !evaluates (withFixture { machines.web1.tags = [ "missing" ]; }).flops.data;
    assert
      !evaluates (drv (withFixture { machines.web1.tags = [ "missing" ]; }).nixosConfigurations.web1);
    assert !evaluates (withFixture { machines.web1.tags = [ "nixos" ]; }).flops.data;
    assert !evaluates (withFixture { tags.nixos = "Declared."; }).flops.data;
    pass "fleet-tags" [
      (evalError "undeclared-tag" "flops: machine web1 lists undeclared tag missing"
        ''{ machines.web1.tags = [ "missing" ]; }''
        "flops.data"
      )
      (evalError "undeclared-tag-configuration" "flops: machine web1 lists undeclared tag missing"
        ''{ machines.web1.tags = [ "missing" ]; }''
        "nixosConfigurations.web1.config.system.build.toplevel.drvPath"
      )
      (evalError "builtin-tag" "flops: machine web1 lists built-in tag nixos"
        ''{ machines.web1.tags = [ "nixos" ]; }''
        "flops.data"
      )
      (evalError "declared-builtin-tag" "flops: built-in tags cannot be declared: nixos"
        ''{ tags.nixos = "Declared."; }''
        "flops.data"
      )
    ];

  fleet-external =
    assert lib.attrNames fixture.flops.externalModules == [ "ext" ];
    assert !(fixture.nixosConfigurations ? ext);
    pass "fleet-external" [ ];

  fleet-lazy =
    assert evaluates (drv lazy.nixosConfigurations.A);
    assert evaluates lazy.flops.data;
    assert evaluates (
      drv (nixos [
        lazy.flops.externalModules.C
        { nixpkgs.hostPlatform = "x86_64-linux"; }
      ])
    );
    assert !evaluates (drv lazy.nixosConfigurations.B);
    pass "fleet-lazy" [
      (evalError "lazy-guard" "B forced" ''
        {
          machines.B = {
            class = "nixos";
            system = "x86_64-linux";
            modules = [ (throw "B forced") ];
          };
        }
      '' "nixosConfigurations.B.config.system.build.toplevel.drvPath")
    ];

  fleet-recursion =
    assert evaluates (drv recursive.nixosConfigurations.C);
    assert recursive.nixosConfigurations.C.config.flops.flake.outPath == source;
    pass "fleet-recursion" [ recursive.flops.checks.${system}.flops-C ];

  fleet-checks = pkgs.runCommand "fleet-checks" { } ''
    grep -F 'missing has no configuration at nixosConfigurations.missing' ${failure "missing"}/testBuildFailure.log
    grep -F 'noimport does not import flops.externalModules.noimport' ${failure "noimport"}/testBuildFailure.log
    grep -F 'wrongclass has class nixos, but the fleet declares darwin' ${failure "wrongclass"}/testBuildFailure.log
    grep -F 'platform has hostPlatform x86_64-linux, but the fleet declares aarch64-linux' ${failure "platform"}/testBuildFailure.log
    grep -F 'borrower imports flops.externalModules.lender, not flops.externalModules.borrower' ${failure "borrower"}/testBuildFailure.log
    touch $out
  '';

  fleet-flake-parts =
    let
      neither = partsWith [ ];
    in
    assert neither.flops.data == fixture.flops.data;
    assert (parts [ ] ../fixtures/fleet/flops.nix).flops.data == fixture.flops.data;
    assert evaluates (drv neither.darwinConfigurations.laptop);
    assert evaluates (drv (partsWith [ nix-darwin.flakeModules.default ]).darwinConfigurations.laptop);
    assert evaluates (
      drv
        (partsWith [
          clan-core.flakeModules.default
          { clan.meta.name = "fleet"; }
        ]).darwinConfigurations.laptop
    );
    assert neither.checks.${system} ? flops-web1;
    assert evaluates (lib.attrNames (partsOn [ "x86_64-netbsd" ] [ ] { }).checks.x86_64-netbsd);
    pass "fleet-flake-parts" [ ];
}
