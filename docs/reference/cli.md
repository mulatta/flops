# CLI

Status: `machines`, `status`, `show`, `generations`, `diff`, and `plan` are implemented.
`apply`, `rollback`, `verify`, and `log` are design.

```
flops [--flake PATH] [--impure] [--eval-batch N] [--json] [-v] COMMAND [ARGS]
```

The CLI reads the inventory from `flops.data` in the flake. It evaluates a
machine's configuration at the machine's `attrPath`.

flops passes `--option allow-import-from-derivation false` to every `iets`
command so evaluation never starts a build. flops does not support flakes
that require import from derivation (IFD), even with `--impure`.

## Global options

| Option | Default | Effect |
|---|---|---|
| `--flake PATH` | `.` | The local flake that declares the inventory. iets evaluates local flakes only. |
| `--impure` | off | Pass `--impure` to every `iets eval`, `iets eval-jobs`, and `iets diff`. Pure mode refuses a `path:` or `git+file:` input outside the flake, such as a local checkout of flops. An impure evaluation can read the environment, so its result holds for this workstation only. |
| `--eval-batch N` | `6` | When both references are git revisions or `wt`, `diff` evaluates up to N machines per `iets eval-jobs` process. `0` evaluates each value in its own `iets` process. A batch writes the `.drv` files it evaluates to the local store through the daemon, and the comparisons then read them. When a batch fails, the rest of the command evaluates one value per process. |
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
| `machines` | List each machine's name, class, system, tags, and targetHost. | None |
| `status [HOST…] [--all]` | One row per machine with its state, name, source, reboot requirement, and failed units. See [Status table](#status-table). | Read |
| `show [HOST]` | The active system, profile, failed services, and listening ports. See [Show table](#show-table). | Read |
| `generations [HOST]` | One row per generation. The newest generation with the current or booted path carries the corresponding mark. | Read |
| `diff [HOST…] [--all] [--from REF] --to REF` | One row per system or model change. An unchanged machine has one `same` row. | Read without `--from` |
| `plan [HOST…] [--all] --to REF [--boot \| --test] [-o FILE]` | One row per predicted unit action. Save the selected machines together with `-o FILE`. | Runs the target's dry activation as root, and adds store paths |
| `apply PLAN` | Run the plan | Root |
| `rollback HOST [--to gen:N] [--yes]` | Make a plan to the previous generation, or to generation N, and apply it after you confirm | Root |
| `verify HOST [--deploy ID]` | Compare a deploy's prediction with what happened, and append the result to the ledger. Without `--deploy`, the last deploy. | Read, and write the ledger |
| `log HOST [-n N]` | Print the ledger, newest first | Read |

`diff` without `--from` compares from the observed `current` system of each selected machine.
It reads [`flops/model.json`](files.md#modeljson) over SSH when available.
See [References](#references) for how flops compares the systems.
With `--from`, use git revisions, `wt`, or local store paths for both references.
This comparison uses no SSH. Two revisions can be compared even if an older
inventory lacks `targetHost`.

`plan` runs the target system's `switch-to-configuration dry-activate` as
root on the machine. That is code of the target: it takes the switch lock in
`/run/nixos` and runs the target's dry-activation scripts, and flops does not
bound what it writes. flops does not build the target.

For each selected machine, flops resolves the target system and checks
the remote UID and `/run/current-system`. A non-root UID is a
`tool-failed` error. A changed current system is a `binding-changed`
error with exit code 3. Both checks run before flops copies the target.

When the local store has the target path,
flops copies the path with `nix copy --to ssh-ng://TARGETHOST --no-check-sigs`.
Otherwise the path must be in the machine's store or in a cache it trusts.

The dry-activation session uses `ssh -v -o ControlPath=none`. The plan binds
the fingerprint of the last server host key or certificate verified by SSH.
This session checks the UID and current system again, reads the profile,
realises the target, and runs the dry activation. A change since the first
check can stop activation after the copy. The plan registers no GC root.

The text table lists one row per unit to stop, restart, reload, or start.
The JSON result includes every selected machine and the other dry-activation
messages. After every machine succeeds, `-o FILE` atomically replaces
the file with that result. A failed plan preserves an existing file.

`rollback` asks for confirmation on a terminal. With `--yes`, it does not ask.

The plan's mode decides what `apply` changes:

| Mode | Activates now | Profile and boot entry |
|---|---|---|
| default | Yes, after the bindings pass | Set after confirmation |
| `--boot` | No | Set |
| `--test` | Yes | Unchanged |

In the default mode and with `--test`, `apply` activates the previous
system again if confirmation times out.

## Migrating from `status --to`

`status --to REF` now exits 2 with a usage error. Use `flops status --all`
to read the current state of every machine. To compare it with `main`, run
`flops diff --all --to main`.

The `status` JSON no longer includes `to` or `machines[].differs`. In scripts,
read [`machines[].change`](json.md#diff) from `flops --json diff --all --to main`.

The old `status --to` kept the other rows when one machine's comparison
failed. `diff` stops at the first error and returns no partial results.
For systems without `flops/model.json`, it resolves the current system
through its revision or source link even when the output paths match.

## Reading a machine

flops connects over SSH to `machines.<name>.targetHost`, even when you run
flops on that machine. The inventory defaults to `root@<name>`. You can
[set a common suffix](inventory.md#adding-fields-to-machines) or override
the address for one machine. Check the addresses with `flops machines`.

If an older flake omits `targetHost` or returns `null` for any machine,
flops stops before it connects. Update the flake's flops input and remove
any `targetHost = null;` declarations. If SSH cannot resolve the host name,
flops exits with code 75.

flops sends the commands for one observation on standard input to `ssh`.

```
ssh -o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 -- TARGETHOST sh -s
```

On both platforms, flops reads the current system, the system profile and its
generations, and each system's `flops/source` and `flops/revision`.
`status` reads the selected machines in parallel.

`diff` and `plan` read the current system's `flops/model.json` in the same
SSH session. `diff --to booted` also reads the booted system's model on
NixOS when the paths differ. An unreadable or malformed model stops the
command with `tool-failed`.

On NixOS, flops also reads the booted system and compares its `kernel`,
`initrd`, and `kernel-modules` links with the current system's links.
It reads failed units with `systemctl --failed --no-legend --plain` and
listening ports with `ss -tulnpH`. It reads the account's UID with `id -u`
and interface addresses with `ip -o address show`.

On nix-darwin, flops reads jobs with `launchctl list`. It reports labels
starting with `org.nixos.` whose last exit status is nonzero. It reads TCP
listeners and bound, unconnected UDP sockets with `lsof`, and interface
addresses with `ifconfig`. A failed service or socket query gives the error
`tool-failed`.

flops runs `ssh` and `nix` from `PATH`, so your SSH configuration applies.
flops resolves a machine's `flops/source` link only when it points into the Nix store,
`NIX_STORE_DIR` or `/nix/store`. When that source is missing from the local
store, flops copies it with `nix copy --from ssh-ng://TARGETHOST -- SOURCE`
and passes the `ssh` options above in `NIX_SSHOPTS`. A `targetHost` that is
not a plain `[user@]host` is a usage error here, because it would change the
store URL.

`status` keeps a row for every selected machine and returns the highest
exit code among them. An SSH connection or login failure gives 75.
Failed units change the state mark but leave the exit code unchanged.

## Platforms

| Command | NixOS | nix-darwin |
|---|---|---|
| `status`, `show`, `generations` | Complete | Current system, profile generations, failed jobs, and listening ports |
| `diff` | Complete | Complete, with an empty model except `class` |
| `log` | Complete | Complete |
| `plan`, `apply`, `rollback`, `verify` | Complete | Refused with exit code 2 |

## Selecting machines

`HOST` is a machine name from the inventory. A `SELECTOR` is a machine name or a
tag with a leading `@`.

| Selector | Machines |
|---|---|
| `web1` | The machine `web1` |
| `@server` | Every machine with the tag `server` |
| `@all` | Every machine |

An unknown machine or tag is a usage error. With no HOST, `status`, `show`,
`generations`, `diff`, and `plan` select the machine whose name matches the
local hostname. An unknown hostname is a usage error. Use `--all` with
`status`, `diff`, or `plan` to select every machine. HOST and `--all` together
are a usage error. For `show` and `generations`, select one machine.
The planned `apply FILE` command takes its machines from the saved plan.

When both references are revisions or `wt`, `diff` reads each inventory
separately. It reports a machine that only one revision declares as added
or removed. A machine name or tag is known when either revision declares it.
For a machine in both inventories, `diff` uses each revision's `attrPath`.
Changing `attrPath` alone does not remove the machine.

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

When `diff` reads a model for an observed path, it skips evaluation of that
system's revision. It asks `nix-store --query --deriver` on the machine for
the derivation path. If the workstation has the derivation, `diff` can
[ignore changes to the source link and revision](../design.md#two-systems-are-equal-when-they-differ-only-in-the-source-link).
Otherwise it compares the output paths. A change to the revision alone can
then produce a `changed` row with the reason `output paths differ`.
Use `diff --from OLD --to NEW` to compare the derivations of two revisions.

For a local store path or an observed path without a model file, flops
evaluates the clean commit in `flops/revision` if the checkout has it.
Otherwise it uses the source tree at `flops/source`. It reports `unresolved`
if neither is available or the evaluated output path differs from the given
path. It uses the source inventory's `attrPath`, or the working tree's
`attrPath` if the source lacks `flops.data` or the machine.

`plan` reads the current model when present. Its predictions still come
from dry activation. It always resolves the explicit `--to` target and
checks its inventory before copying or running it, even for `--to current`.

## Show table

`current` gives the system label and short store hash. When the system records
a build revision, the row includes `rev` and the short commit, with `-dirty`
for an uncommitted build. NixOS shows `booted` when its store path differs
from `current`. The `profile` row gives the generation number when known.
Each failed unit or job gets a row. Only the first carries the `failed` label.

The `ports` row counts each protocol and port number once across IPv4, IPv6,
and all bind scopes. TCP and UDP on the same port number count separately.
For example, `ports  12 open, 9 local` counts 21 pairs.

- `open` means at least one socket binds beyond loopback, including a wildcard
  bind. flops does not check whether a firewall allows traffic.
- `local` means every socket for the pair binds to a loopback address or
  to the `lo` or `lo0` interface.

flops omits zero counts. The row reads `none` for an empty listener list.
A failed socket query returns `tool-failed`. A socket still counts when its owner is unknown.
Use [`--json`](json.md#show) for individual sockets and their owners.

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
| `●` | yellow | Behind the branch, built from a dirty tree on the branch, or a reboot required |
| `✗` | red | Failed units, not on the branch, or unreachable |
| `?` | grey | The place of the commit is unknown |

The table has no legend and no summary. `--json` carries every value with its
evidence.

## Evidence in text output

Tables mark column headers when they contain both computed and observed values. In `status`, the source position is computed and the boot state and failed units are observed. In `diff`, `~ machine` identifies the observed system used for the comparison. The changes are computed. Store paths use the system label or store name and the first seven hash characters. JSON retains the full paths.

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

`diff` exits 0 when all selected systems match and 1 when it finds a
difference. Both codes include the full result with `--json`.
`flops help --json` lists every code.

When flops cannot write standard output, as with a closed pipe or a full
disk, it prints the error `tool-failed` on standard error and exits 2,
whatever the command found, so a caller does not take a cut-off result for
a whole one.

When `switch-to-configuration` exits with 100, the init system changed and the
machine needs a reboot. `apply` reports it and still exits 0 after
confirmation.
