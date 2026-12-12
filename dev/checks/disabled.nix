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
  test ! -e ${toplevel { flake = null; }}/flops
  test ! -e ${toplevel { }}/flops/source
  test -f ${toplevel { }}/flops/inputs.json
  test "$(readlink ${toplevel { source.enable = true; }}/flops/source)" = ${source}
  test ! -e ${
    toplevel {
      source.enable = true;
      inputs.enable = false;
    }
  }/flops/inputs.json
  test ! -e ${toplevel { inputs.enable = false; }}/flops/inputs.json
  test -f ${toplevel { inputs.enable = false; }}/flops/model.json
  touch $out
''
