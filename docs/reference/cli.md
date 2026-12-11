# CLI

Status: `machines`, `status`, `show`, `generations`, `diff`, `impact`, and `plan` are implemented.
`diff` and `plan` take every reference form, and `impact` takes git revisions
and `wt`. `apply`, `rollback`, `verify`, and `log` are design.

```
flops [--flake PATH] [--impure] [--eval-batch N] [--json] [-v] COMMAND [ARGS]
```

The CLI reads the fleet from `flops.data` in the flake. It evaluates a
machine's configuration at the machine's `attrPath`.

## Global options

| Option | Default | Effect |
|---|---|---|
| `--flake PATH` | `.` | The local flake that declares the fleet. iets evaluates local flakes only. |
| `--impure` | off | Pass `--impure` to every `iets eval`, `iets eval-jobs`, and `iets diff`. Pure mode refuses a `path:` or `git+file:` input outside the flake, such as a local checkout of flops. An impure evaluation can read the environment, so its result holds for this workstation only. |
| `--eval-batch N` | `6` | Evaluate the systems of up to N machines of one revision in one `iets eval-jobs` process, for `impact` and for `status --to` a git revision or `wt`. `0` evaluates each value in its own `iets` process. A batch writes the `.drv` files it evaluates to the local store through the daemon, and the comparisons then read them. When a batch fails, the rest of the command evaluates one value per process. |
| `--json` | off | Print JSON on stdout. The format is in [JSON output](json.md). |
| `-v` | off | Print each `iets`, `ssh`, and `nix` command before it runs |

`help` prints the usage, commands, and options. `version` prints `flops` and its version on one line.
flops colors its tables when standard output is a terminal. A non-empty
`NO_COLOR` turns color off. A `CLICOLOR_FORCE` that is not empty and not `0`
turns color on when standard output is not a terminal, and `NO_COLOR` wins
over it.

The CLI warns when `PATH` is not inside a git repository. A plain directory is
copied whole, untracked files included, so its systems differ from the ones
that CI builds from git.

## Commands

| Command | Effect | Machine access |
|---|---|---|
| `help` | This list. With `--json`, the format version, the commands with the tags of their effects, and the exit codes, as in [help](json.md#help) | None |
| `version` | The version of flops. With `--json`, `{"version": "…"}`. | None |
| `machines` | List each machine’s name, class, system, tags, and targetHost. | None |
| `status [HOST…] [--all] [--to REF]` | A boxed table with one row per machine: a state mark, the machine, its source, whether a reboot is required, and its failed units. With `--to`, a last column says whether the machine is `same` as `REF`, `differs`, or is `unknown`. See [Status table](#status-table). | Read |
| `show [HOST]` | The current and booted systems, source, and profile, followed by one row per failed unit and listening socket. Only the first row of each list carries its field name. | Read |
| `generations [HOST]` | One row per generation. The newest generation with the current or booted path carries the corresponding mark. | Read |
| `diff [HOST] [--all] [--from REF] --to REF` | The model difference between two systems: units, firewall, virtual hosts, state directories, and whether the systems are equal modulo source | Read, when either side is a machine value |
| `impact [SELECTOR…] --from REF --to REF` | The machines whose system changes, other than by source, and the machines that one side adds or removes | None. Both sides must be git revisions or `wt`. |
| `plan [HOST] [--all] --to REF [--boot \| --test] [-o FILE]` | Predict restarts with a dry activation and write a plan bound to the machine's state | Runs the target's dry activation as root, and adds store paths |
| `apply PLAN` | Run the plan | Root |
| `rollback HOST [--to gen:N] [--yes]` | Make a plan to the previous generation, or to generation N, and apply it after you confirm | Root |
| `verify HOST [--deploy ID]` | Compare a deploy's prediction with what happened, and append the result to the ledger. Without `--deploy`, the last deploy. | Read, and write the ledger |
| `log HOST [-n N]` | Print the ledger, newest first | Read |

`diff` without `--from` compares from `current`. No other option has an
implicit system as its default.

`plan` runs the target system's `switch-to-configuration dry-activate` as
root on the machine. That is code of the target: it takes the switch lock in
`/run/nixos` and runs the target's dry-activation scripts, and flops does not
bound what it writes. flops does not build the target.

`plan` evaluates and resolves both systems first. When the local store has
the target path and the machine has a `targetHost`, flops then copies the
target to the machine with `nix copy --to ssh-ng://TARGETHOST
--no-check-sigs`, which the machine accepts from a trusted user such as root.
Otherwise the path must be in the machine's store or in a cache that the
machine trusts. The copy runs before the script below checks root and
`current`, so the target can reach the machine's store even when the script
refuses the plan.

flops then sends one script to `sh -s` over the `ssh` call of
[Reading a machine](#reading-a-machine), with `-v -o ControlPath=none` in
front of the other options. The host key binding is the fingerprint on the
last `Server host key` or `Server host certificate` line that `ssh -v`
prints, so it is the key that `ssh` verified for the target, after any jump
host. The script refuses to run unless it is root. It reads
`/run/current-system` and, when that differs from the `current` that the plan
resolved, stops before the script writes anything; `plan` then exits 3 with
`binding-changed` and writes no plan. Otherwise the script reads the target
of the system profile, realises the target with `nix-store --realise`, and
runs the dry activation last. `plan` registers no GC root, so the machine's
garbage collector may delete the target before `apply`, which realises it
again. `-o FILE` is written to a temporary file and renamed, so
a failed plan leaves no file. A machine whose `current` has no
usable `flake` link still gets a plan, with the model and `sameModuloSource`
unknown.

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

## Reading a machine

flops reads a machine with one `ssh` call and sends the commands on standard
input:

```
ssh -o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 -- TARGETHOST sh -s
```

A machine whose `targetHost` is `null` runs `sh -s` locally. The commands are
`readlink` of `/run/current-system`, `/run/booted-system`, the system profile,
each profile generation, and the `flake` link inside each of those paths,
`cat` of `flops/revision` in the same paths, a comparison of the `kernel`,
`initrd`, and `kernel-modules` links of the booted and current systems, then
`systemctl --failed --no-legend --plain` and `ss -tlnH`. A darwin machine runs
only the commands for the current system, the profile, and the generations. `status` reads the selected machines in parallel.
A machine whose `systemctl` or `ss` fails reports the error `tool-failed`.

flops runs `ssh` and `nix` from `PATH`, so your SSH configuration applies.
flops resolves a machine's `flake` link only when it points into the Nix store,
`NIX_STORE_DIR` or `/nix/store`. When that source is missing from the local
store, flops copies it with `nix copy --from ssh-ng://TARGETHOST -- SOURCE`
and passes the `ssh` options above in `NIX_SSHOPTS`. A `targetHost` that is
not a plain `[user@]host` is a usage error here, because it would change the
store URL.

`status` exits with the largest code of its machines. A machine that `ssh`
cannot connect or log in to gives 75. A machine whose comparison with `--to`
has no answer, for example because its system is `unresolved`, gives 2. A
machine that differs from `REF` gives 1. Failed units do not change the exit
code. When the current path is exactly the out path of `REF`, `status --to`
reports that the machine does not differ without resolving its source, and
`diff` still needs the `flake` link.

## Platforms

| Command | NixOS | nix-darwin |
|---|---|---|
| `status`, `show`, `generations` | Complete | Current path, profile generations, and source only |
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
error. With no HOST, `status`, `show`, `generations`, `diff`, and `plan` select the machine whose name matches the local hostname. An unknown hostname is a usage error. Use `--all` with `status`, `diff`, or `plan` for the fleet. HOST and `--all` together are a usage error. `impact` defaults to all machines. `apply` and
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
| `/nix/store/…` | That path, resolved through its revision or its source link | computed when resolved |
| `current` | The target of `/run/current-system` | observed |
| `booted` | The target of `/run/booted-system`. NixOS only. | observed |
| `gen:N` | System profile generation N | observed |

A store path is a path in `NIX_STORE_DIR`, or in `/nix/store` when that
variable is not set. flops never compares with `/run/next-system`.

A path from a store path, `current`, `booted`, or `gen:N` has no derivation by
itself. flops reads the `flake` link inside the path, copies that source,
evaluates the machine from it, and accepts the result when the output path
equals the path exactly. The derivation and the model are then computed. When
the path has no `flake` link, or the evaluation gives another path, the model
is unknown and the command reports the error `unresolved`. flops evaluates
the machine at the `attrPath` that the source's fleet records. When the source
has no `flops.data` or does not declare the machine, flops uses the `attrPath`
of the working tree's fleet.

## Status table

```
╭───┬─────────┬────────────────────────────────────────┬──────────┬──────────────────╮
│   │ machine │ = source                               │ ~ boot   │ ~ failed         │
├───┼─────────┼────────────────────────────────────────┼──────────┼──────────────────┤
│ ● │ web1    │ main                                   │ ok       │                  │
│ ● │ web2    │ main~3 3f9a1c2 2d                      │ required │                  │
│ ✗ │ web3    │ not on main c41d9e0 2d                 │ ok       │ nginx.service +2 │
│ ? │ web4    │ unknown · nixos 26.11.20261127 bbbbbbb │ ok       │                  │
│ ✗ │ gone    │ unreachable: Operation timed out       │          │                  │
╰───┴─────────┴────────────────────────────────────────┴──────────┴──────────────────╯
```

The source column places the commit in the machine's
[`flops/revision`](files.md#revision) against the reference branch of the
`--flake` checkout: `origin/HEAD`, or `main` when the checkout has no
`origin/HEAD`. Its forms are:

| Source | Meaning |
|---|---|
| `main` | The commit is the tip of the reference branch |
| `main~3 3f9a1c2 2d` | The commit is on the branch, 3 commits behind its tip. `2d` is the age of the commit, from its commit time in the checkout. |
| `not on main c41d9e0 2d` | The commit is not on the branch |
| `not in checkout c41d9e0` | This checkout lacks the commit. Fetch, then run `status` again. |
| `+dirty` after the place | The system was built from a tree with uncommitted changes on that commit |
| `unknown · nixos 26.11…` | The system has no `flops/revision`. The version comes from the system's name. |
| `unreachable: …` | `ssh` failed. The end of its message follows. |

The boot column is `required` when the booted system's `kernel`, `initrd`, or
`kernel-modules` differs from the current system's, `ok` otherwise, and empty
on nix-darwin. The failed column names the first failed unit and the count of
the others.

| Mark | Color | State |
|---|---|---|
| `●` | green | Nothing to do |
| `●` | yellow | Behind the branch, built from a dirty tree on the branch, a reboot required, or different from `--to` |
| `✗` | red | Failed units, not on the branch, or unreachable |
| `?` | grey | The place of the commit is unknown |

The table has no legend and no summary. `--json` carries every value with its
evidence.

## Evidence in text output

Tables mark column headers when they contain both computed and observed values. In `status`, the source position is computed and the boot state and failed units are observed. Store paths use the system label or store name and the first seven hash characters. JSON retains the full paths.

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
| 2 | Usage error, evaluation error, an unsupported platform, or output that flops could not write to standard output |
| 3 | `apply` refused the plan: a binding changed, or another deploy holds the machine. `plan` refused to write a plan because `current` changed while it ran. |
| 75 | A network or SSH failure. A retry may succeed. |

Exit code 1 from `status`, `diff`, and `impact` reports a difference, not a
failure, and with `--json` the result is filled as with exit code 0. The usage
text says so in one line, and `flops help --json` lists every code.

When flops cannot write standard output, as with a closed pipe or a full
disk, it prints the error `tool-failed` on standard error and exits 2,
whatever the command found, so a caller does not take a cut-off result for
a whole one.

When `switch-to-configuration` exits with 100, the init system changed and the
machine needs a reboot. `apply` reports it and still exits 0 after
confirmation.
