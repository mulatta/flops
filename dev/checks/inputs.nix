{
  pkgs,
  lib,
  machine,
  source,
  expected,
}:
let
  rev = "feedfacefeedfacefeedfacefeedfacefeedface";
  narHash = "sha256-CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCA=";
  lastModified = 1600000000;
  toplevel =
    (machine.extendModules {
      modules = [
        {
          flops.flake = lib.mkForce {
            outPath = source;
            inherit rev narHash lastModified;
            inputs.local = {
              outPath = "${source}/modules/local";
              inherit rev narHash lastModified;
            };
          };
        }
      ];
    }).config.system.build.toplevel;
in
pkgs.runCommand "inputs" { nativeBuildInputs = [ pkgs.jq ]; } ''
  diff -u <(jq -S . ${expected}) <(jq -S . ${toplevel}/flops/inputs.json)
  touch $out
''
