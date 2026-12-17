# CLI

```
flops [--flake PATH] [--impure] [--eval-batch N] [--json] [-v] COMMAND [ARGS]
```

The CLI reads the inventory from `flops.data` at the checkout's `HEAD`
commit. It ignores uncommitted changes. It evaluates each machine's
configuration at the machine's `attrPath`.

flops passes `--option allow-import-from-derivation false` to every `iets`
command so evaluation never starts a build. flops does not support flakes
that require import from derivation (IFD), even with `--impure`.

## Global options

| Option | Default | Effect |
|---|---|---|
| `--flake PATH` | `.` | The directory of the flake in a git checkout with a `HEAD` commit. |
| `--impure` | off | Pass `--impure` to every `iets eval`, `iets eval-jobs`, and `iets diff`. Pure mode refuses a `path:` or `git+file:` input outside the flake, such as a local checkout of flops. An impure evaluation can read the environment, so its result holds for this workstation only. |
| `--eval-batch N` | `6` | When both references name commits, `diff` evaluates up to N machines per `iets eval-jobs` process. `0` evaluates each value in its own `iets` process. A batch writes the `.drv` files it evaluates to the local store through the daemon, and the comparisons then read them. When a batch fails, the rest of the command evaluates one value per process. |
| `--json` | off | Print JSON on stdout. The format is in [JSON output](json.md). |
| `-v` | off | Print each `iets`, `ssh`, and `nix` command before it runs |

`help` prints the usage, commands, and options. `version` prints `flops` and its version on one line.
flops colors its tables when standard output is a terminal. A non-empty
`NO_COLOR` turns color off. A `CLICOLOR_FORCE` that is not empty and not `0`
turns color on when standard output is not a terminal, and `NO_COLOR` wins
over it.

## Commands

| Command | Effect | Machine access |
|---|---|---|
| `help` | This list. With `--json`, the format version, the commands with the tags of their effects, and the exit codes, as in [help](json.md#help) | None |
| `version` | The version of flops. With `--json`, `{"version": "…"}`. | None |
| `machines` | List each machine's name, class, system, tags, targetHost, and buildHost. | None |
| `status [HOST…] [--all]` | One row per machine with its state, name, source, reboot requirement, failed units, and the worker verdict when available. See [Status table](#status-table). | Read |
| `show [HOST]` | The active system, profile, failed services, and listening ports. See [Show table](#show-table). | Read |
| `generations [HOST]` | One row per generation. The newest generation with the current or booted path carries the corresponding mark. | Read |
| `diff [HOST…] [--all] [--from REF] [--to REF]` | One row per system or model change. An unchanged machine has one `same` row. | Read without `--from` or with a generation on either side |
| `plan [HOST…] [--all] [--to REF]` | Preview closure preparation and unit actions. The default target is `HEAD`. | Runs the target's dry activation as root and adds store paths |
| `apply HOST\|--all [--to REF] [--test] [--confirm-timeout SECONDS] [--allow-state-version-change]` | Activate and verify the target | Root |
| `rollback HOST [--confirm-timeout SECONDS]` | Switch back to the previous profile generation | Root |

By default, `diff` compares each machine's running system with `HEAD`.
Use `--from` to change the starting point and `--to` to change the target.
Either option accepts any [reference](#references). If both sides name
commits or local store paths, flops never contacts the machine. It can
compare two commits even if an older inventory lacks `targetHost`.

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
The worker takes the machine lock after the copy. It rechecks the
current system, reads the profile, realises the target, and runs dry
activation. A plan and a ready or active deployment cannot use the same
machine lock concurrently. The plan registers no GC root.

The text table lists one row per unit to stop, restart, reload, or start.
The JSON result includes every selected machine and the other dry-activation
messages. The preview makes no profile or boot changes.

## Applying a revision

The target system must include the [NixOS module](module.md). The running
system need not: when it has no matching `flops/worker`, flops builds one
on the machine, as in [Reading a machine](#reading-a-machine). Before
each trial, the worker records the system of the default entry in the
boot loader configuration, so a recovery can reinstall that entry. EFI
variables that select another entry stay as they are. See
[pending](files.md#pending). The original system has no recovery service.
If the machine reboots into it during the first deployment, the trial
record stays until the next `apply` or `rollback` on the machine, which
recovers it first and stops. The same holds when the machine reboots into
a target whose flops revision predates the record format of a first
install, because that target's recovery service refuses the record. If
the CLI reports `protocol-mismatch`,
follow the [upgrade procedure](../../README.md#upgrading-flops).

After every confirmed switch, flops looks for
`/var/lib/flops/fallback-worker-<protocol>`, named by its own protocol,
over the address the session used, also when an earlier run built it.
Without the link it does nothing more. If SSH fails, it goes on only when
this run built the worker. Then it asks the new system's worker for its
protocol. If it matches, flops removes the link. Otherwise it warns on
standard error and keeps the link. A test changes no link.

A CLI of another protocol roots its worker at its own link, so this
cleanup leaves that worker alone. The link stays until a CLI of that
protocol confirms a switch to a system with a matching worker. Remove it
by hand once no CLI of that protocol works on the machine. CLIs of one
protocol share the link. If one confirms a switch while another still runs
through the worker it built, a garbage collection before the other's next
step makes that step fail. Rerun the command. It then uses the new
system's worker.

Fetch `origin/main` before deploying. For a switch, flops checks that the
target commit is an ancestor of the local `origin/main` before it connects
to the machine. If Git cannot read `origin/main`, flops reports the Git
error. If the commit falls outside its history, flops reports a usage error.
This check applies to `HEAD`, an explicit git revision, and a fetched pull
request. A store path or generation requires `--test`.

`apply` refuses a machine whose target model has a different
[`stateVersion`](module.md#model) from the running system's model, with a
usage error, before it copies the target system to the machine. Changing
`stateVersion` can migrate or abandon data, and nothing reverts that on
rollback. Pass `--allow-state-version-change` once you have read the
nixpkgs release notes for every service on the machine. The check applies
to `--test` too. It skips the check when either model has no
`stateVersion`. `rollback` does not check it. `diff` reports the change.

Use `--test` to activate any [reference](#references), including an
unmerged commit. A test leaves the profile and boot entry alone.
Only test code you trust. Both `plan` and `apply` run target code as root.

For a revision, both inventories must pass their assertions before
flops connects. A machine reference requires an observation first.
The operator needs root over SSH. The target checks for substitutes
using its Nix configuration. If the closure needs a build, flops uses
`buildHost` from the current inventory. When it differs from
`targetHost`, the CLI connects to both stores and relays the result.
If the remote store build and relay fail twice, apply calls
`/run/current-system/flops/worker build` over SSH on `buildHost`.
The worker keeps the closure rooted until the CLI finishes relaying it.
When the build host has no worker that matches the CLI protocol, flops
builds one there as in [Reading a machine](#reading-a-machine). If that
fails too, apply reports the original Nix error and the fallback error,
and aborts preparation.

The worker roots the closure before dry activation. After dry activation,
the session takes the deployment lock and checks the predicted paths.
flops writes the prediction to standard error. For a multi-machine apply, the CLI
starts trials only after every worker reports Ready. A preparation
failure ends the sessions and drops their prepare roots.

The target runs `switch-to-configuration test` and verifies the trial.
A passing verdict publishes the confirmation token. A second SSH connection
to the target revision's address must present the same host key and
the token for this trial. After confirmation, a switch sets the profile
and runs `switch-to-configuration boot`. Without confirmation, the target
tries to restore the original paths. If the worker exits during the trial,
a separate service takes the same lock and runs recovery. Recovery resumes
after a reboot into a system with the flops module. If the target finds an
interrupted trial before a new deployment, it runs recovery and stops. See
[Exit status](#exit-status).

The target starts a 60-second timer when trial activation finishes.
`--confirm-timeout SECONDS` changes that interval for `apply` or
`rollback`. Use a positive integer. Allow time for the unit readings,
a fresh login, and verification. Copy and activation time do not count.

With `--all`, flops deploys all selected machines concurrently. Each
machine takes its own lock, verifies its own trial and confirms or
reverts independently. The output includes every result in name order.
If any machine fails, flops returns the highest failure exit code.
To control the order, run `flops apply HOST` separately for each machine.

## Rolling back

`flops rollback HOST` takes the same lock as `apply`. It selects the highest
existing generation number below the current profile generation. If none
exists, flops reports `no previous generation` and exits with code 2.
If `/nix/var/nix/profiles/system-N-link/flops/worker` is not an executable file
for that generation `N`, flops refuses it with
`unmanaged-generation` and exit code 2 before the session prepares
anything. A system without the flops module writes no boot record and has
no recovery service. Roll back on the machine with `nix-env -p
/nix/var/nix/profiles/system --switch-generation N` and the generation's
`bin/switch-to-configuration switch`, or with `nixos-rebuild switch
--rollback`.

flops resolves the generation through its revision or source link, checks
the inventory assertions, and requires the exact recorded system path.
It runs the same dry activation, trial, and fresh SSH confirmation as
`apply`. On confirmation, the target runs `nix-env --switch-generation`
and installs the boot entry. This creates no new generation. If installation
fails, the target tries to restore the original profile generation, boot entry,
and running system.

## Verifying a system

During a trial, the worker checks the running path, reboot requirement,
failed units, and listening ports. The path must equal the target.
Failed units count as a mismatch. A reboot requirement is informational.

flops compares every predicted restart with the unit's `InvocationID`
before and after activation. An unchanged ID means the restart did not
happen. A successful reload needs a new `ExecReload` start time and a
successful `ReloadResult`. Missing evidence gives `unknown`.

flops compares TCP and UDP separately. A firewall opening needs a
non-loopback listener. A non-loopback listener needs an opening or a
trusted interface. A wildcard listener matches any interface. Port ranges
include both endpoints. When the firewall is disabled, listeners need
no opening. A missing model or an `unmodeled` rule gives `unknown`.

The worker rolls back as soon as a check returns a mismatch or the
overall result is unknown.

`status` shows the verdict when the running system has a model.

## Migrating from `status --to`

`status --to REF` now exits 2 with a usage error. Use `flops status --all`
to read the current state of every machine. To compare it with `main`, run
`flops diff --all --to main`.

The `status` JSON no longer includes `to` or `machines[].differs`. In scripts,
read [`machines[].change`](json.md#diff) from `flops --json diff --all --to main`.

The old `status --to` kept the other rows when one machine's comparison
failed. `diff` stops at the first error and returns no partial results.
Even when the output paths match, `diff` needs both derivations.

## Reading a machine

flops connects over SSH to `machines.<name>.targetHost`, even when you run
flops on that machine. The inventory defaults to `root@<name>`. You can
[set a common suffix](inventory.md#adding-fields-to-machines) or override
the address for one machine. Check the addresses with `flops machines`.

If an older flake omits `targetHost` or returns `null` for any machine,
flops stops before it connects. Update the flake's flops input and remove
any `targetHost = null;` declarations. If SSH cannot resolve the host name,
flops exits with code 75.

flops resolves the running system's worker to its store path and asks
that path for one observation. The resolved path must be an executable
file in the Nix store. Otherwise flops treats the worker as missing.

```
ssh -o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 -- TARGETHOST sh -c 'worker=$(readlink -f "$1") && test -f "$worker" && test -x "$worker" && printf "%s\n" "$worker"' sh /run/current-system/flops/worker
ssh -o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 -- TARGETHOST exec 'WORKER' observe
```

flops chooses the worker for every later step by this observation and
runs those steps through the same store path, so a switch on the machine
during the run does not change the worker. A session, which runs recovery
first, starts only on a worker of the CLI's protocol.

If the worker is missing, reports another protocol, or reports a trial
record whose format it does not know, flops builds the worker of its own
revision on the machine, asks it for an observation, and runs every later
step of the command through it. If the built worker
reports another protocol, as with a `FLOPS_WORKER_FLAKE` of another
release, flops reports `protocol-mismatch` before any session starts.
The installable is `github:mulatta/flops/<rev>#flops-worker`, where
`<rev>` is the commit the CLI was built from, or
`$FLOPS_WORKER_FLAKE#flops-worker` when that variable is set. GitHub must
have that commit. A CLI built from a fork or from an unpushed commit needs
`FLOPS_WORKER_FLAKE`.
`flops --json version` names the installable. The machine runs:

```
nix --extra-experimental-features "nix-command flakes" build --print-out-paths --out-link /var/lib/flops/fallback-worker-PROTOCOL INSTALLABLE
```

As a user other than root, flops passes `--no-link` in place of the
out-link. The machine needs no flake setting, but it must reach GitHub or
the flake's source, and a cache or a build for the worker. flops prints a
note on standard error and reuses the built worker for the same
`targetHost` until the run ends. Machines that share a build host and miss
it at the same time can each build it. The `status` and `show` JSON then
give the worker's path in `worker`.

The built worker observes a machine that never had the flops module, but
that system has no model, revision, or source link. A `diff` from the
running system then reports `unresolved`.

The build fails without a CLI revision or when `nix build` fails. The
machine's row then reports `protocol-mismatch` with the upgrade procedure
and the build's error. When the build was for a trial record that the
running worker cannot read, the row reports `tool-failed` with the build's
error. The other machines still report their observations.

On both platforms, flops reads the current system, the system profile and its
generations, and each system's `flops/source` and `flops/revision`.
`status` reads the selected machines in parallel.

The observation includes the running system's model and deriver when
available. The worker reports `tool-failed` if an existing model is
unreadable or malformed.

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

flops runs worker commands over SSH and uses Nix's `ssh-ng` store for
remote builds and copies. Apply can also call the build host's worker as
described under [Applying a revision](#applying-a-revision). Both tools use your SSH configuration.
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
| `status`, `show`, `generations` | Complete | Current system, profile generations, failed jobs, and listening ports. A built worker reads a machine without the current module. |
| `diff` | Complete | Complete, with an empty model except `class` |
| `plan`, `apply`, `rollback` | Complete | Refused with exit code 2 |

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
`status`, `diff`, `plan`, or `apply` to select every machine. HOST and `--all` together
are a usage error. For `show` and `generations`, select one machine.

When both references name commits, `diff` reads each inventory
separately. It reports a machine that only one revision declares as added
or removed. A machine name or tag is known when either revision declares it.
For a machine in both inventories, `diff` uses each revision's `attrPath`.
Changing `attrPath` alone does not remove the machine.

## References

If you omit `--from`, `diff` reads the running system over SSH. If you
omit `--to`, `diff`, `plan`, and `apply` use the checkout's `HEAD` commit.

| Form | System | Evidence of the path |
|---|---|---|
| A git revision such as `main`, `HEAD~1`, or a commit hash | The commit that `git rev-parse --verify REV^{commit}` resolves | computed |
| `#N` | The head commit of pull request N on `origin` | computed |
| `/nix/store/…` | A local system path resolved through its revision or source link | computed when resolved |
| `gen:N` | System profile generation N on each selected machine | observed |

Quote pull request numbers so your shell passes the `#` to flops.
For example, `flops diff web1 --from main --to '#12'` fetches
`refs/pull/12/head` from `origin` and compares the fetched commit with
`main`. This fetch does not refresh `origin/main`. If both sides use the
same pull request, `diff` fetches it once.

A store path is a path in `NIX_STORE_DIR`, or in `/nix/store` when that
variable is not set. flops never compares with `/run/next-system`.

For machines on both sides, `diff` compares the toplevel derivations with
`iets diff`. This lets it
[ignore changes to the source link and revision](../design.md#two-systems-are-equal-when-they-differ-only-in-the-source-link).

When `diff` reads `flops/model.json` over SSH, it also asks the machine for
the derivation path with `nix-store --query --deriver`. If the workstation
has that `.drv` file, `diff` uses it without evaluating the recorded revision.
Otherwise it resolves the system through its source. In either case, it
uses the model from the file.

For an observed path without a model file or a local store path, flops
also resolves the system through its source. It evaluates the clean commit
in `flops/revision` if the checkout has it.
Otherwise it uses the source tree at `flops/source`. It reports `unresolved`
if neither is available or the evaluated output path differs from the given
path. It uses the source inventory's `attrPath`, or the `attrPath` at
`HEAD` if the source lacks `flops.data` or the machine.

`plan` reads the current model when present and predicts unit actions
using dry activation. It reports whether the closure is already present,
can come from a cache, or needs a build on the target or `buildHost`.
When it reports a build, the derivation count comes from the target's
Nix store query. Plan may fetch, build or copy store paths for dry
activation. It leaves no GC roots behind.

## Show table

`current` gives the system label and short store hash. When the system records
a build revision, the row includes `rev` and the short commit, with `-dirty`
for an uncommitted build. NixOS shows `booted` when its store path differs
from `current`. The `profile` row gives the generation number when known.
Each failed unit or job gets a row. Only the first carries the `failed` label.

The `ports` row counts each protocol and port number once across IPv4, IPv6,
and all bind scopes. TCP and UDP on the same port number count separately.
For example, `ports  12 open, 9 local` counts 21 pairs. When flops can
check the firewall, the row adds the number of matching pairs and the
number of problems. The latter includes openings with no listener.

- `open` means at least one socket binds beyond loopback, including a wildcard
  bind. The open count is independent of firewall rules.
- `local` means every socket for the pair binds to a loopback address or
  to the `lo` or `lo0` interface.

flops omits zero open and local counts. An empty listener list gives `none`
followed by the firewall counts when available.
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
| 1 | A comparison found a difference, or a deployment rolled back or failed |
| 2 | Usage error, evaluation error, an unsupported platform, recovery of an interrupted trial, or output that flops could not write to standard output |
| 3 | The running system changed during planning or another deploy holds the lock. |
| 75 | A network or SSH failure. A retry may succeed. |
| 76 | flops sent the confirmation token but could not read the result. The deployment may have succeeded. Run `flops show HOST` to see what is running before you retry. |

`diff` exits 0 when all selected systems match and 1 when it finds a
difference. Both codes include the full result with `--json`.
`flops help --json` lists every code.

When `apply` or `rollback` finds an interrupted trial, the target skips
the requested deployment. flops reports `tool-failed` with exit code 2
for that machine even if recovery succeeds. After successful recovery,
rerun the command to deploy.

If recovery fails during a trial or before a new deployment, the target
keeps the [pending file](files.md#pending) and GC roots. The error message
gives you two options.

- Fix the cause on the target and rerun the command. flops retries
  recovery first and stops.
- Remove `/var/lib/flops/pending` on the target before you repair the
  machine by hand. This cancels recovery at the next boot or deployment.
  After the repair, you can remove the GC roots under
  `/var/lib/flops/roots`.

When flops cannot write standard output, as with a closed pipe or a full
disk, it prints the error `tool-failed` on standard error and exits 2,
whatever the command found, so a caller does not take a cut-off result for
a whole one.

When `switch-to-configuration` exits with 100, the init system changed and the
machine needs a reboot. `apply` reports it and still exits 0 after
confirmation.
