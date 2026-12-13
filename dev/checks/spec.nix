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
      counterexample() {
        local main=$1 invariant=$2 steps=$3 status=0
        echo "Expect $main $invariant to fail after $steps transitions"
        verify --main "$main" --invariant "$invariant" > trace 2>&1 || status=$?
        if [[ $status != 1 ]] ||
           ! grep -Fxq 'Error: Invariant q_inv is violated.' trace ||
           [[ $(grep -Ec '^State [0-9]+:' trace) != $((steps + 1)) ]]; then
          cat trace >&2
          exit 1
        fi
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

  spec-worker = check "worker" ''
    verify --main workerFixed --invariant safety --temporal progress
    verify --main fleetFixed --invariant safety --temporal progress

    counterexample workerNoLock Exclusive 2
    counterexample workerNoPrepareRoots Rooted 3
    counterexample workerNoRecordFormat KnownFormat 1
    counterexample fleetNoBarrier BothReady 2
    counterexample workerNoFreshToken Confirmed 8
  '';

  spec-eval = check "eval" ''
    verify --main evalFixed --invariant safety

    counterexample evalLegacy InventoryOnce 5
    counterexample evalLegacy OnlyAskedMachines 6
    counterexample evalLegacy PkgsOncePerSystem 12
    counterexample evalLegacy EachMachineOnce 13
  '';
}
