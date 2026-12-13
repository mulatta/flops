{ pkgs }:
let
  check =
    model: commands:
    pkgs.runCommand "spec-${model}" { nativeBuildInputs = [ pkgs.quint ]; } ''
      export HOME=$TMPDIR
      echo '{"workers":1}' > tlc.json
      verify() {
        quint verify ${../../docs/spec/${model}.qnt} --backend tlc \
          --tlc-config tlc.json --verbosity 3 "$@"
      }
      ${commands}
      touch "$out"
    '';
in
{
  spec-apply = check "apply" ''
    verify --main apply --invariant safety --temporal progress
  '';

  spec-collect = check "collect" ''
    verify --main collect --invariant safety --temporal progress
  '';

  spec-eval = check "eval" ''
    verify --main evalFixed --invariant safety

    counterexample() {
      local invariant=$1 steps=$2 status=0
      echo "Expect $invariant to fail after $steps transitions"
      verify --main evalLegacy --invariant "$invariant" > trace 2>&1 || status=$?
      if [[ $status != 1 ]] ||
         ! grep -Fxq 'Error: Invariant q_inv is violated.' trace ||
         [[ $(grep -Ec '^State [0-9]+:' trace) != $((steps + 1)) ]]; then
        cat trace >&2
        exit 1
      fi
    }

    counterexample InventoryOnce 5
    counterexample OnlyAskedMachines 6
    counterexample PkgsOncePerSystem 12
    counterexample EachMachineOnce 13
  '';
}
