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
        local main=$1 invariant=$2 steps=''${3:-} status=0 states
        verify --main "$main" --invariant "$invariant" > trace 2>&1 || status=$?
        states=$(grep -Ec '^State [0-9]+:' trace || true)
        if [[ $status != 1 ]] ||
           ! grep -Fxq 'Error: Invariant q_inv is violated.' trace ||
           [[ $states -lt 2 ]] ||
           [[ -n $steps && $states != $((steps + 1)) ]]; then
          cat trace >&2
          return 1
        fi
        echo "$main $invariant violated after $((states - 1)) transitions"
      }
      witnesses() {
        local main=$1 invariant
        shift
        for invariant in "$@"; do
          counterexample "$main" "$invariant" || return 1
        done
      }

      ${commands}
      touch "$out"
    '';
in
{
  spec-apply = check "apply" ''
    verify --main apply --invariant safety --temporal progress
    witnesses apply NoBegin NoPrepare NoContention NoReboot NoTrialVerification NoFailedTrialRecovery \
      NoConfirmation NoTick NoActivation NoDecision NoPersistence NoDiscovery \
      NoRecovery NoBootVerification
  '';

  spec-collect = check "collect" ''
    verify --main collect --invariant safety --temporal progress
    witnesses collect NoExports NoCollection NoPerInstance NoSenderModules
  '';

  spec-worker = check "worker" ''
    verify --main workerFixed --invariant safety --temporal progress
    verify --main fleetFixed --invariant safety --temporal progress

    witnesses workerFixed NoPlanStart NoSessionStart NoRealise NoPrepared NoGo \
      NoActivation NoTrialVerification NoConfirmation NoTimeout NoCommit NoRecovery \
      NoRecoveryFailure NoGc NoCrash NoReboot
    witnesses workerCleanup NoPlanEnd NoAbort
    witnesses fleetFixed NoReady NoFailure NoFleetGo NoFleetAbort

    counterexample workerNoLock Exclusive 2
    counterexample workerNoPrepareRoots Rooted 3
    counterexample workerNoRecordFormat KnownFormat 1
    counterexample fleetNoBarrier BothReady 2
    counterexample workerNoFreshToken Confirmed 8
  '';

  spec-eval = check "eval" ''
    verify --main evalFixed --invariant safety
    witnesses evalFixed NoProcessStart NoForce NoProcessEnd

    counterexample evalLegacy InventoryOnce 5
    counterexample evalLegacy OnlyAskedMachines 6
    counterexample evalLegacy PkgsOncePerSystem 12
    counterexample evalLegacy EachMachineOnce 13
  '';
}
