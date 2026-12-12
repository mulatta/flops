# Evaluation order

Run `nix build -L .#checks.x86_64-linux.spec-eval` to check the TLA+ model of
`flops diff` with TLC. The model reads both inventories before running one
`iets eval-jobs` batch per revision. Each process evaluates only the selected
machines. It evaluates the inventory and each machine at most once and shares
one package set per system. TLC checks one machine, two on the same system,
and two on different systems. The [legacy configurations](legacy/) count
evaluations across processes. TLC must reproduce all four counterexamples
for the check to pass.
