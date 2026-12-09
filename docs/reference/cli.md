# CLI

Status: `status`, `show`, `diff`, `impact`, and every reference form are
implemented. `plan`, `apply`, `rollback`, `verify`, and `log` are design.

```
flops [--flake PATH] [--json] [-v] COMMAND [ARGS]
```

The CLI reads the fleet from `flops.data` in the flake. It evaluates a
machine's configuration at the machine's `attrPath`.

## Global options

| Option | Default | Effect |
|---|---|---|
| `--flake PATH` | `.` | The local flake that declares the fleet. iets evaluates local flakes only. |
| `--json` | off | Print JSON on stdout. The format is in [JSON output](json.md). |
| `-v` | off | Print each `iets`, `ssh`, and `nix` command before it runs |

The CLI warns when `PATH` is not inside a git repository. A plain directory is
copied whole, untracked files included, so its systems differ from the ones
that CI builds from git.

## Commands

| Command | Effect | Machine access |
|---|---|---|
| `status [SELECTOR…] [--to REF]` | One line per machine: running path, profile generation, whether booted differs from current, source, and failed units. With `--to`, also whether the machine differs from `REF`. | Read |
| `show HOST` | The full state of one machine | Read |
| `diff HOST [--from REF] --to REF` | The model difference between two systems: units, firewall, virtual hosts, state directories, and whether the systems are equal modulo source | Read, when either side is a machine value |
| `impact [SELECTOR…] --from REF --to REF` | The machines whose system changes, other than by source, and the machines that one side adds or removes | None. Both sides must be git revisions or store paths. |
| `plan HOST --to REF [--boot \| --test] [-o FILE]` | Predict restarts with a dry activation and write a plan bound to the machine's state | Root, and adds store paths |
| `apply PLAN` | Run the plan | Root |
| `rollback HOST [--to gen:N] [--yes]` | Make a plan to the previous generation, or to generation N, and apply it after you confirm | Root |
| `verify HOST [--deploy ID]` | Compare a deploy's prediction with what happened, and append the result to the ledger. Without `--deploy`, the last deploy. | Read, and write the ledger |
| `log HOST [-n N]` | Print the ledger, newest first | Read |

`diff` without `--from` compares from `current`. No other option has an
implicit system as its default.

## Reading a machine

flops reads a machine with one `ssh -o BatchMode=yes -o ConnectTimeout=10
TARGETHOST sh -s` per machine and sends the commands on standard input. A
machine whose `targetHost` is `null` runs `sh -s` locally. The commands are
`readlink` of `/run/current-system`, `/run/booted-system`, the system profile,
each profile generation, and the `flake` link inside each of those paths, then
`systemctl --failed --no-legend --plain` and `ss -tlnH`. A darwin machine runs
only the `readlink` commands. `status` reads the selected machines in parallel.

flops runs `ssh` and `nix` from `PATH`, so your SSH configuration applies. When
a source that a machine names is missing from the local store, flops copies it
with `nix copy --from ssh-ng://TARGETHOST`.

`status` exits with the largest code of its machines. A machine that `ssh`
cannot reach gives 75. A machine whose comparison with `--to` has no answer,
for example because its system is `unresolved`, gives 2. A machine that
differs from `REF` gives 1. Failed units do not change the exit code.

`plan` runs `switch-to-configuration dry-activate`, which needs root and runs
the dry-activation scripts of the target system. The target path must be in
the machine's store or in a cache that the machine trusts. flops does not
build it.

`rollback` asks for confirmation on a terminal. With `--yes`, it does not ask.

The plan's mode decides what `apply` changes:

| Mode | Activates now | Profile and boot entry |
|---|---|---|
| default | Yes, after the bindings pass | Set after confirmation |
| `--boot` | No | Set |
| `--test` | Yes | Unchanged |

In the default mode and with `--test`, `apply` waits `confirmTimeout`
seconds for confirmation and activates the previous system again when none
arrives.

## Platforms

| Command | NixOS | nix-darwin |
|---|---|---|
| `status`, `show` | Complete | Current path, profile generation, and source only |
| `diff`, `impact` | Complete | Complete, with an empty model except `class` |
| `log` | Complete | Complete |
| `plan`, `apply`, `rollback`, `verify` | Complete | Refused with exit code 2 |

## Selecting machines

`HOST` is a machine name from the fleet. A `SELECTOR` is a machine name or a
tag with a leading `@`.

| Selector | Machines |
|---|---|
| `web1` | The machine `web1` |
| `@server` | Every machine with the tag `server` |
| `@all` | Every machine |

A tag that the fleet does not declare and that is not built in is a usage
error. `status` and `impact` without a selector select `@all`. `apply` and
`rollback` act on one machine, which the plan or the argument names.

`impact` reads the fleet of each revision separately. A machine that only one
revision declares is reported as added or removed. A machine name or a tag is
known when either revision declares it. A machine that both revisions declare
is compared at the `attrPath` that each revision records, so a machine whose
`attrPath` changed is compared, not added and removed.

## References

`REF` names a system.

| Form | System | Evidence of the path |
|---|---|---|
| A git revision: `main`, `HEAD~1`, or a commit hash | The evaluation of that commit. flops resolves the name to a commit hash once per command. | computed |
| `wt` | The evaluation of the working tree as git sees it, uncommitted changes to tracked files included. Marked `dirty` when it has them. | computed |
| `/nix/store/…` | That path, resolved through its source | computed when resolved |
| `current` | The target of `/run/current-system` | observed |
| `booted` | The target of `/run/booted-system`. NixOS only. | observed |
| `gen:N` | System profile generation N | observed |

flops never compares with `/run/next-system`.

A path from a store path, `current`, `booted`, or `gen:N` has no derivation by
itself. flops reads the `flake` link inside the path, copies that source,
evaluates the machine from it, and accepts the result when the output path
equals the path exactly. The derivation and the model are then computed. When
the path has no `flake` link, or the evaluation gives another path, the model
is unknown and the command reports the error `unresolved`.

## Evidence in text output

Text output marks each value with its evidence. The first line of the output
repeats this legend.

| Mark | Evidence |
|---|---|
| `=` | computed |
| `~` | observed |
| `!` | proven |

A restart prediction is observed, because the dry activation runs on the
machine.

## Exit status

| Code | Meaning |
|---|---|
| 0 | Equal, nothing wrong, or the deploy was confirmed |
| 1 | Different, the verification found a mismatch, or the deploy rolled back or failed |
| 2 | Usage error, evaluation error, or an unsupported platform |
| 3 | `apply` refused the plan: a binding changed, or another deploy holds the machine |
| 75 | A network or SSH failure. A retry may succeed. |

When `switch-to-configuration` exits with 100, the init system changed and the
machine needs a reboot. `apply` reports it and still exits 0 after
confirmation.
