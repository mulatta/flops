{
  pkgs,
  lib,
  machine,
  source,
  sourceWithoutLock,
}:
let
  with' =
    settings:
    machine.extendModules {
      modules = [ { flops = lib.mapAttrs (_: lib.mkForce) settings; } ];
    };
  toplevel = settings: (with' settings).config.system.build.toplevel;
  evaluates = settings: (builtins.tryEval (toplevel settings).drvPath).success;
  withoutLock.flake.outPath = sourceWithoutLock;
in
assert !evaluates withoutLock;
assert evaluates (withoutLock // { inputs.enable = false; });
pkgs.runCommand "disabled" { } ''
  test ! -e ${toplevel { flake = null; }}/flake
  test ! -e ${toplevel { flake = null; }}/flops
  test ! -e ${toplevel { source.enable = false; }}/flake
  test -f ${toplevel { source.enable = false; }}/flops/inputs.json
  test "$(readlink ${toplevel { inputs.enable = false; }}/flake)" = ${source}
  test ! -e ${toplevel { inputs.enable = false; }}/flops
  touch $out
''
