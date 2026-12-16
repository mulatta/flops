{
  pkgs,
  lib,
  nixos,
  darwin,
  bare,
  source,
}:
let
  evaluates = value: (builtins.tryEval (builtins.deepSeq value true)).success;

  folders =
    system: modules:
    lib.mapAttrs (_: group: lib.sort lib.lessThan group.folders) (system modules).config.flops.state;
in
{
  state-folders =
    assert lib.all
      (
        system:
        folders system [ ] == { }
        &&
          folders system [
            { flops.state.postgresql.folders = [ "/var/lib/postgresql" ]; }
            { flops.state.postgresql.folders = [ "/var/backup/postgresql" ]; }
            { flops.state.empty = { }; }
          ] == {
            postgresql = [
              "/var/backup/postgresql"
              "/var/lib/postgresql"
            ];
            empty = [ ];
          }
        && !evaluates (folders system [ { flops.state.probe.folders = [ "var/lib/probe" ]; } ])
      )
      [
        nixos
        darwin
      ];
    pkgs.runCommand "state-folders" { } "touch $out";

  state-version =
    let
      deployed = modules: bare ([ { flops.flake.outPath = source; } ] ++ modules);
      unset =
        system:
        lib.any (lib.hasInfix "system.stateVersion") (
          map (check: check.message) (lib.filter (check: !check.assertion) system.config.assertions)
        );
      builds = system: (builtins.tryEval system.config.system.build.toplevel.drvPath).success;
      defaulted = deployed [ { system.stateVersion = lib.mkDefault "25.11"; } ];
    in
    assert unset (deployed [ ]);
    assert !builds (deployed [ ]);
    assert !unset (bare [ ]);
    assert !unset defaulted;
    assert builds defaulted;
    assert defaulted.config.flops.model.stateVersion == "25.11";
    pkgs.runCommand "state-version" { } "touch $out";
}
