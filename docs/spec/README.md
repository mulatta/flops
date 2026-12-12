# Specification checks

## Interface collection

Run `nix build -L .#checks.x86_64-linux.spec-collect` to check
[collect.tla](collect.tla). Each entry in `Cases` gives the receiving
instances, the server role inputs, and the expected deliveries or error.
The server uses its instance name as the key. An empty string in `to`
stands for an omitted target.

TLC checks that collection finishes before `perInstance` reads its
deliveries. It runs each case with and without permission to return a
module to the sender's machine. Adding `"perInstance"` to the dependencies
of `collect` in `Needs` makes the two steps wait for each other. TLC reports
a deadlock.

## Evaluation order of diff

Run `nix build -L .#checks.x86_64-linux.spec-eval` to check the TLA+ model of
`flops diff` with TLC. The model reads both inventories before running one
`iets eval-jobs` batch per revision. Each process evaluates only the selected
machines. It evaluates the inventory and each machine at most once and shares
one package set per system. TLC checks one machine, two on the same system,
and two on different systems. The [legacy configurations](legacy/) count
evaluations across processes. TLC must reproduce all four counterexamples
for the check to pass.

## Applying a deployment

Run `nix build -L .#checks.x86_64-linux.spec-apply` to check
[`apply.tla`](apply.tla). The model uses distinct paths for the running
system `C`, the profile `P`, the next boot entry `B`, and the target `T`.
Rollback follows the `switch` model with the previous profile generation
as `T`. The model tracks system paths and omits generation numbers.

| Mode | Running system at success | Profile | Next boot | Confirmation |
| --- | --- | --- | --- | --- |
| `switch` | T | T | T | After a fresh connection passes verification |
| `test` | T | P | B | After a fresh connection passes verification |
| `boot` | C | T | T | A separate check after reboot |

The CLI uses `switch` by default and selects `test` with `--test`.
Only the model includes `boot`.

TLC checks one machine and two concurrent machines. Each machine takes
its own lock and reports its own result. A busy lock refuses that machine
only. An operator who needs a particular order runs separate commands.
Adding a guard that requires every machine to be idle before another
can start violates `Independent` after the first lock acquisition.

The single-machine cases vary the addresses before and after activation.
The model takes both addresses as inputs and assigns no priority to their
sources. Confirmation needs a fresh connection to the new address, the
bound host key, and the current token. TLC tries a surviving SSH session,
an old address, a different key, and a stale token. It also checks what
happens when only the old address works or the new name fails to resolve.

A failed trial check leaves the timer running in both `switch` and `test`
mode. To test `VerifiedTrial`, remove the guard `h.trial = "pass"` from `Confirm`.
TLC reports a violation after four transitions. The target accepts a
fresh confirmation while the trial status is still `"none"`.

[`apply.cfg`](apply.cfg) gives the target two timer ticks to receive
confirmation. Confirmation and expiry compete for one decision. The target keeps
running even if SSH never reconnects. TLC assumes weak fairness for the
start and progress of each machine and for the post-boot check. Each runs if it
stays enabled.

A reboot can interrupt any step, including the gap between the profile
write and the boot entry update. The machine starts the current boot entry
and loses its lock. A pending trial reserves the machine for recovery.
Recovery reads the actual paths before each repair. Once reboots stop
interrupting it, recovery restores `C`, `P`, and `B` or reports all three
actual paths and a failure. `ReportedPaths` checks the paths at completion.

The target removes the [pending file](../reference/files.md#pending)
and GC roots only after confirmation or successful recovery. If recovery
fails, the target keeps both for another attempt. The model does not cover
that retry.

### Comparing the Quint model

Run `nix build -L .#checks.x86_64-linux.spec-apply-quint` to check
[`apply.qnt`](apply.qnt) with TLC. `safety` combines the eight invariants
in `apply.cfg`. `progress` checks the three temporal properties under the
same weak fairness assumptions. To reproduce the counterexample, remove
`h.trial == "pass"` from `confirm` and run
`quint verify docs/spec/apply.qnt --backend tlc --invariant VerifiedTrial`
in the development shell.

Run `nix develop -c cargo test --test cli replay_apply` to replay the
model against the CLI. `replay` schedules one machine through a trial
without a reboot or lock contention. The test runs one command per trace
and compares the requested mode, verification verdict, confirmation token,
and final result. It uses a fake SSH target. The `plan` VM test checks
the actual profile generations and boot menu.
