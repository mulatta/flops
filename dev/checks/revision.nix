{
  pkgs,
  lib,
  machine,
}:
let
  rev = "0123456789abcdef0123456789abcdef01234567";
  lines =
    m:
    lib.filter (lib.hasSuffix "> $out/flops/revision") (
      map (d: d.value) m.options.system.systemBuilderCommands.definitionsWithLocations
    );
  bare = lines (machine { });
  clean = lines (machine {
    inherit rev;
  });
  dirty = lines (machine {
    dirtyRev = "${rev}-dirty";
  });
  both = lines (machine {
    inherit rev;
    dirtyRev = "${rev}-dirty";
  });
  set = (machine { }).extendModules { modules = [ { flops.revision = rev; } ]; };
in
assert bare == [ ];
assert clean == [ "mkdir -p $out/flops && printf '%s\\n' ${rev} > $out/flops/revision" ];
assert lib.length dirty == 1 && lib.hasInfix "${rev}-dirty" (lib.head dirty);
assert both == clean;
assert lines set == clean;
assert !builtins.hasContext (lib.head clean);
assert (machine { inherit rev; }).config.flops.revision == rev;
pkgs.runCommand "revision" { } "touch $out"
