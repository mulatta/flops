{
  pkgs,
  lib,
  nixos,
  darwin,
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
}
