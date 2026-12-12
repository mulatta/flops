# Evaluation order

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

## Diff

Run `nix build -L .#checks.x86_64-linux.spec-eval` to check the TLA+ model of
`flops diff` with TLC. The model reads both inventories before running one
`iets eval-jobs` batch per revision. Each process evaluates only the selected
machines. It evaluates the inventory and each machine at most once and shares
one package set per system. TLC checks one machine, two on the same system,
and two on different systems. The [legacy configurations](legacy/) count
evaluations across processes. TLC must reproduce all four counterexamples
for the check to pass.
