{
  pkgs,
  machine,
  source,
  expected,
}:
let
  toplevel = machine.config.system.build.toplevel;
  model = builtins.toFile "expected-model.json" (builtins.toJSON machine.config.flops.model);
in
pkgs.runCommand "build-${machine.config.nixpkgs.hostPlatform.system}"
  { nativeBuildInputs = [ pkgs.jq ]; }
  ''
    test -x ${toplevel}/flops/worker
    test "$(readlink ${toplevel}/flops/source)" = ${source}
    cmp ${model} ${toplevel}/flops/model.json
    diff -u <(jq -S . ${expected}) <(jq -S . ${toplevel}/flops/inputs.json)
    touch $out
  ''
