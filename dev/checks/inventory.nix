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
    path = ../fixtures/inventory;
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

  inventory =
    modules: extra:
    flake (
      inputs:
      let
        outputs = flops.lib.inventory { inherit inputs modules; };
      in
      outputs // extra inputs.self outputs
    );

  fixture = inventory [ ../fixtures/inventory/flops.nix ] (_: _: { });

  withFixture = module: inventory [ ../fixtures/inventory/flops.nix module ] (_: _: { });

  nixos =
    modules: nixpkgs.lib.nixosSystem { modules = [ ../fixtures/inventory/nixos.nix ] ++ modules; };

  linux = {
    class = "nixos";
    system = "x86_64-linux";
  };

  evaluates = value: (builtins.tryEval (builtins.deepSeq value true)).success;

  evalError = import ./eval-error.nix {
    inherit
      pkgs
      lib
      flops
      nixpkgs
      source
      ;
  };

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

  lazy = inventory [
    {
      machines.A = linux // {
        modules = [ ../fixtures/inventory/web1 ];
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
    inventory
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

  externalDarwin =
    inventory
      [
        {
          machines.mac = {
            class = "darwin";
            system = "aarch64-darwin";
            external = true;
          };
        }
      ]
      (
        self: _: {
          darwinConfigurations.mac = nix-darwin.lib.darwinSystem {
            modules = [
              self.flops.externalModules.mac
              {
                nixpkgs.pkgs = nixpkgs.legacyPackages.aarch64-darwin;
                system.stateVersion = 6;
              }
            ];
          };
        }
      );

  broken =
    inventory
      [
        {
          machines.missing = linux // {
            external = true;
          };
          machines.noimport = linux // {
            external = true;
          };
          machines.wrongclass = {
            system = "aarch64-darwin";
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
        flops.inventory = declaration;
      }
    );

  seeInventory =
    { inventory, ... }:
    {
      options.seen = lib.mkOption { type = lib.types.raw; };
      config.seen = inventory;
    };

  custom = inventory [
    ../fixtures/inventory/flops.nix
    (
      { config, lib, ... }:
      {
        options.machines = lib.mkOption {
          type = lib.types.attrsOf (
            lib.types.submodule (
              { name, ... }:
              {
                options.note = lib.mkOption { type = lib.types.raw; };
                config.targetHost = lib.mkDefault "root@${name}.test";
              }
            )
          );
        };
        config.assertions = [
          {
            name = "note";
            assertion = config.machines.web1.note == "private";
            message = "web1 needs a note.";
          }
        ];
        config.machines.web1 = {
          note = "private";
          modules = [ seeInventory ];
        };
        config.machines.ext.note = x: x;
        config.machines.broken = linux // {
          note = throw "note forced";
          modules = [ (throw "broken forced") ];
        };
        config.instances.example = {
          service = ../fixtures/services/settings.nix;
          roles.keep.machines.broken.settings.port = throw "settings forced";
        };
      }
    )
  ] (_: _: { });

  externalSeen =
    (nixos [
      custom.flops.externalModules.ext
      seeInventory
      { nixpkgs.hostPlatform = "x86_64-linux"; }
    ]).config.seen;

  parts = partsOn [ system ];

  partsWith = modules: parts modules { imports = [ ../fixtures/inventory/flops.nix ]; };
in
{
  inventory-data =
    assert fixture.flops.data == lib.importJSON ../fixtures/inventory-data.json;
    assert !evaluates (withFixture { machines.laptop.targetHost = null; }).flops.data;
    pass "inventory-data" [ ];

  inventory-assertions =
    let
      passing = withFixture (
        { config, ... }:
        {
          assertions = [
            {
              name = "server-platform";
              assertion = config.machines.web1.system == config.machines.ext.system;
              message = "Servers must use the same platform.";
            }
          ];
        }
      );
      failures = [
        {
          name = "unreachable";
          message = "A server needs a peer.";
        }
        {
          name = "binding-changed";
          message = "Server tags must match.";
        }
      ];
      rules.assertions = [
        {
          name = "passing";
          assertion = true;
          message = "This rule passes.";
        }
      ]
      ++ map (failure: failure // { assertion = false; }) failures;
      failing = withFixture rules;
      duplicate = lib.generators.toPretty { } {
        imports = [ rules ];
        assertions = [
          {
            name = "unreachable";
            assertion = true;
            message = "A second rule.";
          }
        ];
      };
      toplevel = "nixosConfigurations.web1.config.system.build.toplevel.drvPath";
    in
    assert passing.flops.data.assertions == [ ];
    assert evaluates (drv passing.nixosConfigurations.web1);
    assert failing.flops.data.assertions == failures;
    assert !evaluates (drv failing.darwinConfigurations.laptop);
    assert
      !evaluates (
        drv (nixos [
          failing.flops.externalModules.ext
          { nixpkgs.hostPlatform = "x86_64-linux"; }
        ])
      );
    pass "inventory-assertions" [
      (evalError "duplicate-assertion" "flops: duplicate inventory assertion names: unreachable" duplicate
        "flops.data"
      )
      (evalError "duplicate-assertion-configuration"
        "flops: duplicate inventory assertion names: unreachable"
        duplicate
        toplevel
      )
      (evalError "failed-assertions"
        [
          "unreachable: A server needs a peer."
          "binding-changed: Server tags must match."
        ]
        ''
          {
            imports = [ ${lib.generators.toPretty { } rules} ];
            machines.web1.modules = [ (throw "web1 forced") ];
          }
        ''
        toplevel
      )
    ];

  inventory-class =
    assert !evaluates (withFixture { machines.web1.class = "darwin"; }).flops.data;
    assert !evaluates (drv (withFixture { machines.laptop.class = "nixos"; }).nixosConfigurations.web1);
    pass "inventory-class" [
      (evalError "class-mismatch"
        "flops: machine laptop has class nixos, but system aarch64-darwin requires darwin"
        ''{ machines.laptop.class = "nixos"; }''
        "flops.data"
      )
    ];

  inventory-generated =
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
    pass "inventory-generated" [
      fixture.flops.checks.${system}.flops-web1
      fixture.flops.checks.${system}.flops-laptop
    ];

  inventory-pkgs = pkgs.runCommand "inventory-pkgs" { nativeBuildInputs = [ pkgs.nix ]; } ''
    export HOME=$TMPDIR NIX_STATE_DIR=$TMPDIR/state NIX_LOG_DIR=$TMPDIR/log
    nix-instantiate --store dummy:// --eval --strict ${./pkgs.nix} \
      --arg flops ${flops} --arg nixpkgs ${nixpkgs} 2> trace || { cat trace >&2; exit 1; }
    grep '^trace: pkgs ' trace | sort > actual
    diff -u - actual <<'EOF'
    trace: pkgs aarch64-linux
    trace: pkgs x86_64-linux
    EOF
    touch $out
  '';

  inventory-pkgs-errors =
    let
      rejects =
        nixpkgs:
        !evaluates (
          drv
            (withFixture {
              machines.web1.modules = [ { inherit nixpkgs; } ];
            }).nixosConfigurations.web1
        );
    in
    assert rejects { pkgs = nixpkgs.legacyPackages.x86_64-linux; };
    assert rejects { pkgs = lib.mkForce nixpkgs.legacyPackages.x86_64-linux; };
    assert rejects { overlays = [ (_: _: { }) ]; };
    assert rejects { config = { }; };
    assert rejects { config = lib.mkOptionDefault { }; };
    assert rejects { hostPlatform = "aarch64-linux"; };
    assert rejects { buildPlatform = "aarch64-linux"; };
    assert evaluates (
      drv
        (withFixture {
          machines.web1.modules = [ { nixpkgs.hostPlatform = "x86_64-linux"; } ];
        }).nixosConfigurations.web1
    );
    assert
      !evaluates (
        drv
          (withFixture {
            machines.laptop.modules = [ { nixpkgs.overlays = [ ]; } ];
          }).darwinConfigurations.laptop
      );
    assert (withFixture { pkgs = throw "pkgs forced"; }).flops.data == fixture.flops.data;
    pass "inventory-pkgs-errors" [
      (evalError "missing-pkgs" "flops: machine web1 has no pkgs for x86_64-linux" "{ pkgs = { }; }"
        "nixosConfigurations.web1.config.system.build.toplevel.drvPath"
      )
      (evalError "platform"
        "flops: machine web1 sets nixpkgs.buildPlatform to aarch64-linux, but inventory.pkgs.x86_64-linux builds on x86_64-linux"
        ''
          {
            pkgs.x86_64-linux = import ${nixpkgs} { system = "x86_64-linux"; };
            machines.web1.modules = [ { nixpkgs.buildPlatform = "aarch64-linux"; } ];
          }
        ''
        "nixosConfigurations.web1.config.system.build.toplevel.drvPath"
      )
    ];

  inventory-toplevel =
    let
      outputs = partsOn [ "x86_64-linux" "aarch64-darwin" ] [ ] ../fixtures/inventory/flops.nix;
    in
    assert outputs.checks.x86_64-linux.toplevel-web1.drvPath == drv outputs.nixosConfigurations.web1;
    assert
      outputs.checks.aarch64-darwin.toplevel-laptop.drvPath == drv outputs.darwinConfigurations.laptop;
    assert !(outputs.checks.x86_64-linux ? toplevel-laptop);
    assert
      recursive.flops.checks.x86_64-linux.toplevel-C.drvPath == drv recursive.nixosConfigurations.C;
    pass "inventory-toplevel" [ ];

  inventory-self =
    assert stripped probed.probe.self;
    assert stripped probed.probe.self.sourceInfo;
    assert stripped probed.probe.inputs.self;
    assert stripped probed.flops.flake;
    assert probed.flops.revision == fetchMetadata.rev;
    assert recursive.nixosConfigurations.C.config.flops.revision == fetchMetadata.rev;
    assert probed.probe.self.outPath == source;
    assert probed.probe.self.narHash == narHash;
    assert probed.probe.inputs.self.outPath == source;
    assert probed.probe.self ? flops;
    assert stripped probedWithArgs.probe.self;
    assert stripped probedWithArgs.probe.inputs.self;
    pass "inventory-self" [ ];

  inventory-tags =
    assert evaluates fixture.flops.data;
    assert !evaluates (withFixture { machines.web1.tags = [ "missing" ]; }).flops.data;
    assert
      !evaluates (drv (withFixture { machines.web1.tags = [ "missing" ]; }).nixosConfigurations.web1);
    assert !evaluates (withFixture { machines.web1.tags = [ "nixos" ]; }).flops.data;
    assert !evaluates (withFixture { tags.nixos = "Declared."; }).flops.data;
    pass "inventory-tags" [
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

  inventory-external =
    assert lib.attrNames fixture.flops.externalModules == [ "ext" ];
    assert !(fixture.nixosConfigurations ? ext);
    pass "inventory-external" [ ];

  inventory-lazy =
    assert evaluates (drv lazy.nixosConfigurations.A);
    assert evaluates lazy.flops.data;
    assert evaluates (
      drv (nixos [
        lazy.flops.externalModules.C
        { nixpkgs.hostPlatform = "x86_64-linux"; }
      ])
    );
    assert !evaluates (drv lazy.nixosConfigurations.B);
    pass "inventory-lazy" [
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

  inventory-recursion =
    assert evaluates (drv recursive.nixosConfigurations.C);
    assert recursive.nixosConfigurations.C.config.flops.flake.outPath == source;
    pass "inventory-recursion" [ recursive.flops.checks.${system}.flops-C ];

  inventory-checks = pkgs.runCommand "inventory-checks" { } ''
    : ${externalDarwin.flops.checks.${system}.flops-mac}
    grep -F 'missing has no configuration at nixosConfigurations.missing' ${failure "missing"}/testBuildFailure.log
    grep -F 'noimport does not import flops.externalModules.noimport' ${failure "noimport"}/testBuildFailure.log
    grep -F 'wrongclass has class nixos, but the inventory declares darwin' ${failure "wrongclass"}/testBuildFailure.log
    grep -F 'platform has hostPlatform x86_64-linux, but the inventory declares aarch64-linux' ${failure "platform"}/testBuildFailure.log
    grep -F 'borrower imports flops.externalModules.lender, not flops.externalModules.borrower' ${failure "borrower"}/testBuildFailure.log
    touch $out
  '';

  inventory-machines =
    let
      inherit (custom.nixosConfigurations.web1.config) seen;
      inherit (custom.flops.data) machines;
    in
    assert evaluates (builtins.toJSON custom.flops.data);
    assert custom.flops.data.assertions == [ ];
    assert machines.web1 == fixture.flops.data.machines.web1;
    assert machines.laptop.targetHost == "root@laptop.test";
    assert machines.laptop.buildHost == "root@laptop.test";
    assert
      machines.broken == linux
      // {
        attrPath = [
          "nixosConfigurations"
          "broken"
        ];
        external = false;
        tags = [ ];
        targetHost = "root@broken.test";
        buildHost = "root@broken.test";
      };
    assert seen.machine == "web1";
    assert seen.machines == machines;
    assert evaluates (drv custom.nixosConfigurations.web1);
    assert externalSeen.machine == "ext";
    assert externalSeen.machines == machines;
    pass "inventory-machines" [ ];

  inventory-flake-parts =
    let
      neither = partsWith [ ];
      extended = partsWith [ { flake.flops.extra = true; } ];
      settings.instances.example = {
        service = ../fixtures/services/settings.nix;
        roles.keep.tags = [ "all" ];
        roles.keep.settings.port = 80;
        roles.keep.machines.web1.settings.port = 8080;
      };
      direct = withFixture settings;
      viaParts = parts [ ] {
        imports = [
          ../fixtures/inventory/flops.nix
          settings
        ];
      };
    in
    assert extended.flops.extra && extended.flops.data == fixture.flops.data;
    assert direct.flops.data == viaParts.flops.data;
    assert lib.all
      (
        outputs:
        outputs.nixosConfigurations.web1.config.probe.example.keep.settings.port == 8080
        && outputs.darwinConfigurations.laptop.config.probe.example.keep.settings.port == 80
      )
      [
        direct
        viaParts
      ];
    assert neither.flops.data == fixture.flops.data;
    assert (parts [ ] ../fixtures/inventory/flops.nix).flops.data == fixture.flops.data;
    assert evaluates (drv neither.darwinConfigurations.laptop);
    assert evaluates (drv (partsWith [ nix-darwin.flakeModules.default ]).darwinConfigurations.laptop);
    assert evaluates (
      drv
        (partsWith [
          clan-core.flakeModules.default
          { clan.meta.name = "inventory"; }
        ]).darwinConfigurations.laptop
    );
    assert neither.checks.${system} ? flops-web1;
    assert evaluates (lib.attrNames (partsOn [ "x86_64-netbsd" ] [ ] { }).checks.x86_64-netbsd);
    pass "inventory-flake-parts" [ ];
}
// import ./networks.nix {
  inherit
    lib
    pkgs
    evalError
    fixture
    withFixture
    nixos
    pass
    ;
}
