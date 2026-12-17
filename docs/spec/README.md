# Quint models

The Nix checks run `quint verify --backend tlc` with one TLC worker.
Each check also runs TLC once per reachability witness. A witness is true
at initialization and becomes false in a state reached by its action.
The check requires a counterexample with at least one transition.

To see the trace for a witness, run it as an invariant. For example,
`quint verify docs/spec/apply.qnt --main apply --backend tlc --invariant NoConfirmation`
shows how a trial reaches confirmation.

## Interface collection

Run `nix build -L .#checks.x86_64-linux.spec-collect` to check
[`collect.qnt`](collect.qnt). Each entry in `Cases` gives the receiving
instances, the server role inputs, and the expected deliveries or error.
The server uses its instance name as the key. An empty string in `to`
stands for an omitted target.

TLC checks that collection finishes before `perInstance` reads its
deliveries. It runs each case with and without permission to return a
module to the sender's machine. Adding `"perInstance"` to the dependencies
of `collect` in `needs` makes the two steps wait for each other. TLC reports
a counterexample to `progress` because collection never finishes.

## Evaluation order of diff

Run `nix build -L .#checks.x86_64-linux.spec-eval` to check
[`eval.qnt`](eval.qnt). The model of `flops diff` reads both inventories
before running one `iets eval-jobs` batch per revision. Each process evaluates
only the selected machines. It evaluates the inventory and each machine at most once and shares
one package set per system. TLC checks one machine, two on the same system,
and two on different systems. The `evalLegacy` module uses the old job queue and
counts evaluations across processes. The check tests each legacy invariant separately
and requires its expected counterexample length.

## Applying a deployment

Run `nix build -L .#checks.x86_64-linux.spec-apply` to check
[`apply.qnt`](apply.qnt). The model uses distinct paths for the running
system `C`, the profile `P`, the next boot entry `B`, and the target `T`.
Rollback follows the `switch` model with the previous profile generation
as `T`. The model tracks system paths and omits generation numbers.

| Mode | Running system at success | Profile | Next boot | Confirmation |
| --- | --- | --- | --- | --- |
| `switch` | T | T | T | After verification and fresh confirmation |
| `test` | T | P | B | After verification and fresh confirmation |
| `boot` | C | T | T | A separate check after reboot |

The CLI uses `switch` by default and selects `test` with `--test`.
Only the model includes `boot`.

TLC checks nine invariants in `safety` and three temporal properties in
`progress`. It checks one machine and two concurrent machines. Each machine takes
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

The worker checks the trial locally. A failed verdict leads to recovery
without publishing a confirmation token or waiting for the timer. To test
`VerifiedTrial`, remove the guard `q.token == trialToken(h)` from `confirm`
and run `quint verify docs/spec/apply.qnt --backend tlc --invariant VerifiedTrial`
in the development shell.
TLC reports a violation after four transitions. The target accepts a
fresh confirmation while the trial status is still `"none"`.

`ConfirmTimeout` gives the target two timer ticks to receive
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

A reboot in the model starts the boot entry that flops wrote. The
firmware can start another entry through state that flops never writes,
such as the EFI variables of systemd-boot or a boot counter that ran out.
The model leaves that choice out. The `systemd-boot` VM check shows that
a failed install leaves those variables alone. A prototype that let a
reboot start such an entry found no worker fault. It broke only
`BootVerification`, because the post-boot check then runs on another
system, and `Rooted`, because the model has no root for the current
system that NixOS keeps in `/nix/var/nix/gcroots/current-system`.

### Replaying a trial through the CLI

Run `nix develop -c cargo test --test cli replay_apply` to replay the
model against the CLI. `replay` schedules one machine through a trial
without a reboot or lock contention. The test runs one command per trace
and compares the requested mode, verification verdict, confirmation token,
and final result. It uses a fake SSH target. The `plan` VM test checks
the actual profile generations and boot menu.

## Target worker

Run `nix build -L .#checks.x86_64-linux.spec-worker` to check
[`worker.qnt`](worker.qnt). Two sessions can prepare different paths before
taking the machine lock. `realise` puts the target in the store and registers
its indirect root in the same step. `prepared` acquires the lock and reports
`Ready`. A plan holds the same lock for its dry activation.

`go` writes the trial record and transfers the roots before `activate`
changes the current path. The model assigns a token during activation.
The worker publishes the token only after the trial passes verification.
A fresh connection must send the current token. Confirmation
and timeout compete for the same decision. A commit changes the profile and
drops the trial roots. Reboot clears the sessions, lock, and token, then
boots the profile. Recovery keeps the record and trial roots if rollback
fails or the record has an unknown format. The worker knows formats 1 and
2. `go` writes format 1, and the model can also start from a record of
format 2 or of the unknown format 3. The worker writes format 2 when the
next boot entry is a system without the flops module. The model leaves
that choice to the worker's effects.

The `workerCleanup` module records plan completion and session abort so TLC
can distinguish those actions from other transitions that clear a session.
The record stays constant in `workerFixed`.

TLC can collect an unrooted path, crash either live session, or reboot between
worker steps. `Rooted` checks that the store retains the current path, each
live staged target, and the target and previous paths in any trial record.
A later session or plan start removes dead sessions' prepare
roots. TLC assumes weak fairness for the trial decision, recovery, and a
session start that cleans dead roots. Confirmation is optional. If no
confirmation arrives, timeout remains enabled.

The `fleet` module checks the CLI decision for two `--all` sessions.
It sends `go` only when both sessions are ready and aborts both if either
fails before that decision. The check disables each of the five mechanisms in
turn. The prepare-root counterexample takes three transitions. A session
starts, realises its target, then loses the target to GC. The session lock,
record format, Ready barrier, and fresh token counterexamples take two, one,
two, and eight transitions respectively.

Run `quint run docs/spec/worker.qnt --main workerFixed --mbt --out-itf trace.itf.json`
to sample a trace with action metadata. Add `--init replayInit --step replay`
to run one session through activation and confirmation or rollback. The
replay session ID is `one`.
