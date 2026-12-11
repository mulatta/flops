{
  pkgs,
  machine,
  source,
  expected,
}:
let
  toplevel = machine.config.system.build.toplevel;
in
pkgs.runCommand "build-${machine.config.nixpkgs.hostPlatform.system}"
  { nativeBuildInputs = [ pkgs.jq ]; }
  ''
    test "$(readlink ${toplevel}/flops/source)" = ${source}
    diff -u <(jq -S . ${expected}) <(jq -S . ${toplevel}/flops/inputs.json)
    touch $out
  ''
