# TLA+ models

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

## Applying a plan

Run `nix build -L .#checks.x86_64-linux.spec-apply` to check
[`apply.tla`](apply.tla). The model uses distinct paths for the running
system `C`, the profile `P`, the next boot entry `B`, and the target `T`.
A rollback plan uses the previous generation as `T`.

| Mode | Running system at success | Profile | Next boot | Confirmation |
| --- | --- | --- | --- | --- |
| `switch` | T | T | T | After trial activation, before the profile changes |
| `--test` | T | P | B | After trial activation |
| `--boot` | C | T | T | A separate check after reboot |

The plan supplies each machine's predecessors. TLC checks a single machine,
two independent machines, and a plan where `beta` must finish before `alpha`.
A cycle or missing predecessor rejects the whole plan. The operator starts
one machine at a time and records the remaining machines as `unrun` on
failure. Another operator can hold a different machine's lock.

The single-machine cases vary the addresses before and after activation.
The model takes both addresses as inputs and assigns no priority to their
sources. Confirmation needs a fresh connection to the planned address, the
bound host key, and the current token. TLC tries a surviving SSH session,
an old address, a different key, and a stale token. It also checks what
happens when only the old address works or the new name fails to resolve.

[`apply.cfg`](apply.cfg) gives the target two timer ticks to receive
confirmation. Confirmation and expiry compete for one decision. The target keeps
running even if SSH never reconnects. TLC assumes weak fairness for the
target's work and the separate post-boot check. Each runs eventually if it
stays enabled.

A reboot can interrupt any step, including the gap between the profile
write and the boot entry update. The machine starts the current boot entry
and loses its lock. A saved start without a result reserves the machine
for recovery. Recovery reads the actual paths before each repair. Once
reboots stop interrupting it, recovery restores `C`, `P`, and `B` or records
all three actual paths and a failure.
