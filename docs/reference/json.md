# JSON output

With `--json`, every command prints one JSON object on stdout. Logs go to
stderr.

On success the object is the command's result, as [Results](#results)
lists it. If a deployment fails after machine selection, the result includes a
per-machine error and any remaining machines. For other errors it is `{"error": ERROR}` with an [error](#errors), and
the exit code is the one in [Exit status](cli.md#exit-status). A bad command
line with `--json` also prints an error object. The version of this format
is `format` in the result of [help](#help), and a reader refuses a version
newer than it knows.

## System references

`diff` uses this object for each side of a comparison.

```json
{
  "ref": "main",
  "rev": "3f2a9c1e5b7d4a6f8e0c2b4d6f8a0c2e4b6d8f0a",
  "dirty": false,
  "drv": "/nix/store/…-nixos-system-web1-….drv",
  "out": "/nix/store/…-nixos-system-web1-…",
  "generation": null,
  "evidence": "computed"
}
```

| Field | Type | Meaning |
|---|---|---|
| `ref` | string | The requested reference, `live` for an omitted `--from`, or `HEAD` for an omitted `--to`. `live` is an output label. |
| `rev` | null or string | The resolved commit of a git revision or pull request, or the commit of an observed system when known |
| `dirty` | boolean | Whether the observed revision ends in `-dirty`. A git revision or pull request always gives `false`. |
| `drv` | string | The toplevel derivation path |
| `out` | string | The toplevel output path |
| `generation` | null or integer | The system profile generation, when read from the machine. For the running system, the newest generation with the same path. |
| `evidence` | `"computed"`, `"observed"`, or `"proven"` | How `out` was obtained |

## Values with evidence

Every field in a result that reports a value from a machine or a comparison
has this shape:

```json
{ "value": ["telegraf.service"], "evidence": "computed" }
```

When SSH cannot reach a machine, `status` reports each missing value as
`{ "value": null, "evidence": null, "reason": "unreachable" }`.

## Results

| Command | Fields of the result |
|---|---|
| `help` | `format`, `usage`, `commands`, `effects`, `exitCodes`. See [help](#help). |
| `version` | `version`: the version of flops. `worker`: the installable that flops builds when a machine has no matching worker, absent when the CLI has no revision and `FLOPS_WORKER_FLAKE` is unset. See [Reading a machine](cli.md#reading-a-machine). |
| `machines` | `machines` contains one object per declared machine with `name`, `class`, `system`, `tags`, `targetHost`, and `buildHost`. Both SSH destinations are strings. `targetHost` defaults to `root@<name>` and `buildHost` defaults to `targetHost`. |
| `status` | `version`, `observedAt`, `ref`, and `machines`. See [status](#status). |
| `show` | `current`, `booted`, `source`, `revision`, `profile`, `failedUnits`, `listeners`, and `worker` when flops built one. See [show](#show). |
| `generations` | `generations`: the observed system profile generations. See [generations](#generations). |
| `diff` | `machines`: one comparison per selected machine. See [diff](#diff). |
| `plan` | The [preview](#preview) |
| `apply`, `rollback` | `machines` contains `name`, `deploy`, `generation`, `result`, `rebootRequired`, `verification`, and `error` per machine. `apply --all` runs concurrently and reports every machine in name order, including failures. |

### `status`

`machines` contains one entry per selected machine. If flops cannot read a
machine, its entry contains the error and the other entries remain available.
When the machine has a model, its entry also includes `verification` with
the [worker verdict](#trial-verification). The [status table](cli.md#status-table)
shows a subset of these fields.

```json
{
  "version": 1,
  "observedAt": 1700172800,
  "ref": "origin/main",
  "machines": [
    {
      "name": "web1",
      "class": "nixos",
      "targetHost": "root@web1.example",
      "reachable": true,
      "error": null,
      "state": "pending",
      "current": {
        "value": {
          "out": "/nix/store/…-nixos-system-web1-…",
          "source": "/nix/store/…-source",
          "revision": "3f9a1c2…"
        },
        "evidence": "observed"
      },
      "booted": { "value": { "out": "/nix/store/…", "source": null, "revision": null }, "evidence": "observed" },
      "profile": { "value": 41, "evidence": "observed" },
      "generations": { "value": [{ "number": 41, "out": "/nix/store/…", "source": "/nix/store/…-source", "revision": "3f9a1c2…" }], "evidence": "observed" },
      "failedUnits": { "value": [], "evidence": "observed" },
      "bootParts": { "value": ["kernel"], "evidence": "observed" },
      "bootRequired": { "value": true, "evidence": "observed" },
      "position": {
        "value": { "ref": "origin/main", "rev": "3f9a1c2…", "dirty": false, "committed": 1700000000, "place": "onRef", "behind": 3 },
        "evidence": "computed"
      }
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `version` | The version of this format |
| `observedAt` | Seconds since the epoch when flops finished reading the machines |
| `ref` | The reference branch of the `--flake` checkout: `origin/HEAD` or `main`. `null` when there is neither. |
| `name`, `class`, `targetHost` | The machine as the inventory declares it |
| `reachable` | `false` when `ssh` could not connect |
| `error` | `null`, or an [error](#errors) when flops could not read the machine. The fields that report a value then have the error's code as their `reason`. |
| `state` | `ok`, `pending`, `problem`, or `unknown`, as the mark in the [status table](cli.md#status-table) |
| `current`, `booted` | The targets of `/run/current-system` and `/run/booted-system`: `out` is the system, `source` the target of its `flake` link, and `revision` the content of its [`flops/revision`](files.md#revision). `source` and `revision` are `null` when the system has none. |
| `profile` | The generation that the system profile points at, or `null` when the machine has no system profile |
| `generations` | Every system profile generation with its `out`, `source`, and `revision` |
| `failedUnits` | Failed systemd units on NixOS, or `org.nixos.` launchd labels with a nonzero status on nix-darwin |
| `bootParts` | The parts among `kernel`, `initrd`, and `kernel-modules` that differ between the booted and current systems |
| `bootRequired` | `true` when `bootParts` is not empty |
| `worker` | Present only when flops read the machine through a worker it built there: the path of that worker. See [Reading a machine](cli.md#reading-a-machine). |
| `position` | Where the commit in `current.revision` sits against `ref`. `place` is `onRef` with `behind`, `notOnRef`, `notInCheckout`, or `unknown` with a `reason`: `no-revision`, `no-reference`, or `git-failed`. For a dirty tree, `rev` is the commit under it and `dirty` is `true`. `committed` is the commit time in seconds since the epoch, read from the checkout, or `null` when the checkout lacks the commit. |

On a darwin machine, `booted`, `bootParts`, and `bootRequired`
have the reason `unsupported-platform`.

### `show`

`profile` and `failedUnits` mean what they mean in [status](#status).
`current` and `booted` are store paths. On nix-darwin, `booted` has the
reason `unsupported-platform`. The current system supplies `source` through
its `flops/source` link and `revision` through its `flops/revision` file.
Each has an observed value of `null` when absent.

`listeners.value` contains one entry per socket record, including loopback
addresses, repeated ports, and separate IPv4 and IPv6 records. For example:

```json
{
  "protocol": "tcp",
  "address": "192.0.2.1",
  "interface": "net0",
  "port": 443,
  "owners": {
    "value": [{ "name": "web", "pid": 7 }],
    "evidence": "observed"
  }
}
```

`protocol` is `tcp` or `udp`. `address` preserves the spelling in the socket
listing, including any interface suffix. The optional `interface` names the
bound interface when known. Each owner has a command name and numeric PID.
An observed empty array means the listing named no owner. When a non-root
Linux account sees a socket without process information, `owners` is
`{"value": null, "evidence": null, "reason": "needs-root"}`.

### `generations`

`generations` is an observed list ordered by generation number. Each entry
has `number`, `out`, `source`, `revision`, `current`, and `booted`.
Only the newest generation matching each system path has its mark set to
`true`. On Darwin, `booted` is `null`.

### `diff`

`machines` lists the selected machines in name order. Each entry has a
`name` and a `change`. A machine declared on only one side of a revision
comparison has `change` set to `added` or `removed`.

For machines on both sides, `from` and `to` are [system references](#system-references).
A `same` entry means the derivations are identical or differ only in the
source link or revision. A `changed` entry has computed `reasons` and a
computed `model` with these fields.

| Field in `model.value` | Meaning |
|---|---|
| `units` | Lists of added, removed, and changed units |
| `firewall.enable` | Firewall enablement on each side, in `from` and `to` |
| `firewall.opens`, `firewall.closes` | Ports or ranges opened or closed, prefixed with the interface name when applicable |
| `firewall.unmodeled` | Raw rule options set on either side |
| `vhosts`, `stateDirs` | Lists of added and removed names or paths |
| `stateVersion` | `null` when unchanged, else `{ "from", "to" }` with the value on each side. A side without the field is `null`. |

### `help`

`flops help --json` describes the commands, so a program can tell what a
command touches before it runs it. The human usage text comes from the same
table, so the two always list the same commands.

```json
{
  "format": 1,
  "usage": "flops [--flake PATH] [--impure] [--eval-batch N] [--json] [-v] COMMAND [ARGS]",
  "commands": [
    {
      "name": "status",
      "usage": "status [HOST...] [--all]",
      "summary": "show each machine's source, reboot requirement, and failed units",
      "effects": ["evaluate-flake", "observe-target", "build-target-worker"]
    }
  ],
  "effects": [
    { "name": "evaluate-flake", "meaning": "evaluates the checkout's flake with iets on this workstation. …" },
    { "name": "observe-target", "meaning": "reads the machine over SSH at its targetHost, even when the machine runs flops. The default login is root" }
  ],
  "exitCodes": [
    { "code": 1, "meaning": "diff succeeded and found a difference, or a deployment failed. --json includes the result" }
  ]
}
```

| Field | Meaning |
|---|---|
| `format` | The version of the JSON output of every command. A reader refuses a version newer than it knows. |
| `usage` | The synopsis. A command's `usage` takes the place of `COMMAND [ARGS]`. |
| `commands` | One object per implemented command, in the order of the usage text |
| `commands[].effects` | All effects the command can have across its options and references. A single run can do less. For example, `diff --from main` reads no target. A command with an empty list only prints. |
| `effects` | Every effect with its meaning, in the order of the table below |
| `exitCodes` | Every exit code with its meaning, as in [Exit status](cli.md#exit-status) |

| Effect | Meaning | Commands |
|---|---|---|
| `evaluate-flake` | Evaluates the checkout's flake with `iets` on this workstation. flops disables import from derivation. `iets` caches inputs and results under `XDG_CACHE_HOME`. | `machines`, `status`, `show`, `generations`, `diff`, `plan`, `apply`, `rollback` |
| `write-local-store` | Adds paths to this workstation's Nix store: the `.drv` files of a batch evaluation (`--eval-batch`) with their inputs, and a target's flake source that `nix copy --from` copies from it | `diff`, `plan`, `apply`, `rollback` |
| `observe-target` | Reads the machine over SSH at its `targetHost`, even when the machine runs flops. See [Reading a machine](cli.md#reading-a-machine). | `status`, `show`, `generations`, `diff`, `plan`, `apply`, `rollback` |
| `build-target-worker` | When the machine has no worker of the CLI's protocol, or its worker cannot read the trial record, builds the worker of the CLI's revision with `nix build` on the machine as the SSH user, and runs it. As root, it roots the worker at `/var/lib/flops/fallback-worker-<protocol>` until a switch brings a matching worker. See [Reading a machine](cli.md#reading-a-machine). | `status`, `show`, `generations`, `diff`, `plan`, `apply`, `rollback` |
| `run-target-code-as-root` | Puts the target system into the target's store and runs that system's code, `switch-to-configuration dry-activate`, as root. flops does not bound what that code writes. | `plan`, `apply`, `rollback` |
| `deploy` | Activates the system and checks the trial. A switch also updates the profile and boot entry. | `apply`, `rollback` |
| `fetch-pull-request` | Fetches `refs/pull/N/head` from `origin` into the checkout for a `#N` reference | `diff`, `plan`, `apply` |

A new kind of effect gets a new tag. A program that meets a tag it does not
know asks before it runs the command.

### Deployment results

For `apply` and `rollback`, `machines[].result` describes the outcome on
each machine.

| Result | Meaning |
|---|---|
| `"confirmed"` | The target kept the verified system. |
| `"rolled-back"` | The target restored the original running system, profile generation, and boot entry. |
| `"failed"` | The deployment could not start or the target could not restore the original state. This includes recovery of an [interrupted trial](#interrupted-trials). |
| `"unknown"` | flops sent the confirmation token but could not read the result. Run `flops show HOST` to see what is running. |

If a service fails to start when the target reactivates the original
system, `result` is still `"rolled-back"` once the running system, profile
generation, and boot entry match the original. The target removes the
trial record, and `error.message` lists the start error under the recovery
errors, after the reason for the rollback. flops does not start the
service again, so fix it on the target. The target accepts this only when
`switch-to-configuration` exits with status 4 and its output reports
failed units or failed user units. If the output also reports a failed
activation script or snippet, a failure to list users through logind, a
user runtime directory it skipped, or a failed user activation, the
activation did not finish. The same holds
for status 4 without a unit report, for any other status, and when
systemd has not loaded its units since the original system was linked
at `/run/current-system`. The target reads the time of the last load
from `/run/systemd/systemd-units-load`. The switcher's output cannot
tell: the Perl switcher reports a failed `daemon-reexec` or
`daemon-reload` only in its status, which a later unit failure replaces
with 4, and switch-to-configuration-ng ignores the error. Then
`result` is `"failed"`, and the target keeps the record and runs the
activation again in the next recovery.

### Trial verification

For `apply` and `rollback`, `machines[].verification` is null when flops
could not check the trial. Otherwise it reports the
[checks](cli.md#verifying-a-system) in `current`, `rebootRequired`,
`failedUnits`, `ports`, `restarts`, `reloads`, and `result`.
The result is `"match"`, `"mismatch"`, or `"unknown"`. A mismatch takes
precedence over missing evidence. The `restarts` and `reloads` maps give
the result for each predicted unit. An observation outside a trial has no
predicted units. The `ports` object contains its own
`result`, the count `ok`, and the `missing` and `unexpected` lists.

## Preview

```json
{
  "to": { "ref": "main", "rev": "3f2a…" },
  "machines": {
    "web1": {
      "bound": {
        "target": "/nix/store/…-nixos-system-web1-new",
        "hostKey": "SHA256:…",
        "current": "/nix/store/…-nixos-system-web1-old",
        "profile": null
      },
      "preparation": { "source": "build-host", "host": "root@builder.example", "derivations": 2 },
      "predict": {
        "value": { "stop": [], "restart": ["web.service"], "reload": [], "start": [], "other": [] },
        "evidence": "observed"
      }
    }
  }
}
```

The shared target reference records the input as `ref` and its
resolved git commit as `rev`. For example, `--to '#12'` gives `"#12"`
in `ref` and the fetched commit in `rev`. For a store path or generation,
`rev` is null.

| Field under `machines.NAME` | Meaning |
|---|---|
| `bound.target` | The exact system output path used for the prediction |
| `bound.hostKey` | The fingerprint of the host key or certificate that SSH verified during dry activation |
| `bound.current` | The target of `/run/current-system` when flops planned |
| `bound.profile` | The resolved system profile path, or null when the machine has no profile |
| `preparation` | The source is `present`, `cache`, `target`, or `build-host`. Build sources include `derivations`. The `build-host` source includes `host`. |
| `predict` | The observed dry activation. The four action lists name units. `other` holds the remaining output lines. |

## Errors

```json
{
  "code": "missing-attr",
  "source": "iets",
  "message": "attribute 'web1' missing"
}
```

| Field | Meaning |
|---|---|
| `code` | A stable kebab-case code. An evaluation error keeps the code that `iets` reported. |
| `source` | `"flops"`, `"iets"`, or `"ssh"` |
| `message` | Text for a person |
| `failures` | Only for `inventory-assertion`. A list of objects with the `name` and `message` of each failed rule, in inventory order. |

| Code from flops | Meaning |
|---|---|
| `usage` | A bad command line, an unknown machine or tag, or a reference that names no commit |
| `inventory-assertion` | One or more [inventory assertions](inventory.md#inventory-assertions) failed. The source is `"flops"` and the exit code is 2, regardless of the rule names. |
| `tool-failed` | `git` or `iets` could not run, failed without an error record, or printed output that flops cannot read. flops also exits 2 with this error on standard error when it cannot write standard output. |
| `unresolved` | An observed path names no clean commit that the checkout has and has no source link, or its commit or source evaluates to another path. The message says which. |
| `unreachable` | `ssh` could not connect or log in to the machine. Its `source` is `"ssh"`, and the exit code is 75. |
| `unsupported-platform` | The command does not support the machine's class |
| `binding-changed` | `apply` found a changed binding, or `current` changed while `plan` ran. The exit code is 3. |
| `locked` | Another deploy holds the machine |
| `preparation-aborted` | This machine reached Ready, and another machine in the selection failed to prepare. The CLI ended the session before the trial. |
| `deployment-failed` | The trial failed verification or the target did not confirm. Check the machine's `result` and `verification`. |
| `protocol-mismatch` | The target worker did not report the protocol this CLI requires, and flops could not build a matching worker on the machine. The message gives the build error. Follow the [upgrade procedure](../../README.md#upgrading-flops). The exit code is 2. |
| `unmanaged-generation` | `rollback` found no `flops/worker` in the previous generation. See [Rolling back](cli.md#rolling-back). The exit code is 2. |
| `deployment-unknown` | The deployment outcome is unknown even though verification passed. The exit code is 76. |

### Interrupted trials

If the target finds an interrupted trial before `apply` or `rollback`, it
runs recovery and skips the new deployment. In the CLI output,
`machines[].result` is `"failed"` and `error.code` is `"tool-failed"`
even when recovery succeeds.
`error.message` gives the recovery outcome and any errors. After successful
recovery, rerun the command to deploy.

### Failed recovery

If the target cannot restore the original state, `machines[].result` is
`"failed"`. For both the current trial and an interrupted trial,
`error.message` includes the recovery errors and explains how to proceed.

- Fix the cause on the target and rerun the command. flops retries
  recovery first. After recovery succeeds, rerun the command to deploy.
- Remove `/var/lib/flops/pending` on the target before you repair the
  machine by hand. After the repair, you can remove the GC roots under
  `/var/lib/flops/roots`.

### Inventory assertions

```json
{
  "error": {
    "code": "inventory-assertion",
    "source": "flops",
    "message": "inventory assertions failed\nretired-monitored: Remove retired machines from monitoring.",
    "failures": [
      { "name": "retired-monitored", "message": "Remove retired machines from monitoring." }
    ]
  }
}
```

Before connecting over SSH, flops checks the inventory at `HEAD` and
any target inventory it can read locally. When flops resolves an observed
path through its commit or source, it checks that inventory too.
`diff` skips that evaluation when it reads the model over SSH and has
the corresponding derivation in the local store.
`plan` checks all selected targets before it copies a system
to any machine or runs dry activation.

When a system's source lacks `flops.data` or a declaration for the machine,
flops uses the `attrPath` at `HEAD`. An assertion failure or an
evaluation error stops the command.
