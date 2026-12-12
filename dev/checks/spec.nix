{ pkgs }:
{
  spec-eval = pkgs.runCommand "spec-eval" { nativeBuildInputs = [ pkgs.tlaplus ]; } ''
    cp ${../../docs/spec/eval.tla} eval.tla
    tlc -config ${../../docs/spec/eval.cfg} eval

    counterexample() {
      local invariant=$1 steps=$2 status=0
      echo "Expect $invariant to fail after $steps transitions"
      tlc -config "${../../docs/spec/legacy}/$invariant.cfg" eval > trace 2>&1 || status=$?
      if [[ $status != 12 ]] ||
         ! grep -Fxq "Error: Invariant $invariant is violated." trace ||
         [[ $(grep -c '^State ' trace) != $((steps + 1)) ]]; then
        cat trace >&2
        exit 1
      fi
    }

    counterexample InventoryOnce 5
    counterexample OnlyAskedMachines 6
    counterexample PkgsOncePerSystem 12
    counterexample EachMachineOnce 13
    touch "$out"
  '';

  spec-apply = pkgs.runCommand "spec-apply" { nativeBuildInputs = [ pkgs.tlaplus ]; } ''
    cp ${../../docs/spec/apply.tla} apply.tla
    tlc -config ${../../docs/spec/apply.cfg} apply
    touch "$out"
  '';

  spec-apply-quint = pkgs.runCommand "spec-apply-quint" { nativeBuildInputs = [ pkgs.quint ]; } ''
    export HOME=$TMPDIR
    echo '{"workers":1}' > tlc.json
    quint verify ${../../docs/spec/apply.qnt} --main apply --backend tlc \
      --tlc-config tlc.json --invariant safety --temporal progress
    touch "$out"
  '';
}
