# JSON output

Status: the output of `help`, `version`, `machines`, `status`, `show`, `generations`, `diff`,
and `plan`, and the plan file, are implemented. The rest is design.

With `--json`, every command prints one JSON object on stdout. Logs go to
stderr.

On success the object is the command's result, as [Results](#results)
lists it. On failure it is `{"error": ERROR}` with an [error](#errors), and
the exit code is the one in [Exit status](cli.md#exit-status). A bad command
line with `--json` also prints an error object. The version of this format
is `format` in the result of [help](#help), and a reader refuses a version
newer than it knows.

## System references

Every place that names a system uses this object:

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
| `ref` | string | The reference as given |
| `rev` | null or string | The commit of a git revision or the commit recorded by an observed system, when known |
| `dirty` | boolean | Whether the tree had uncommitted changes |
| `drv` | null or string | The toplevel derivation path. An observed system with a model file may have no known derivation. |
| `out` | string | The toplevel output path |
| `generation` | null or integer | The system profile generation, when read from the machine. For `current` and `booted`, the newest generation with the same path. |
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
| `version` | `version`: the version of flops |
| `machines` | `machines` contains one object per declared machine with `name`, `class`, `system`, `tags`, and `targetHost`. The SSH destination `targetHost` is a string and defaults to `root@<name>`. |
| `status` | `version`, `observedAt`, `ref`, and `machines`. See [status](#status). |
| `show` | `current`, `booted`, `source`, `revision`, `profile`, `failedUnits`, `listeners`. See [show](#show). |
| `generations` | `generations`: the observed system profile generations. See [generations](#generations). |
| `diff` | `machines`: one comparison per selected machine. See [diff](#diff). |
| `plan` | The plan object, see [Plan file](#plan-file) |
| `apply` | `deploy`, `generation`, `result`, `rebootRequired` |
| `verify` | `deploy`, `predicted`, `actual`, `result` |
| `log` | `entries`: ledger lines, see [Files on the machine](files.md#ledgerjsonl) |

### `status`

`machines` contains one entry per selected machine. If flops cannot read a
machine, its entry contains the error and the other entries remain available.
The [status table](cli.md#status-table) shows a subset of these fields.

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
| `position` | Where the commit in `current.revision` sits against `ref`. `place` is `onRef` with `behind`, `notOnRef`, `notInCheckout`, or `unknown` with a `reason`: `no-revision`, `not-a-git-checkout`, `no-reference`, or `git-failed`. For a dirty tree, `rev` is the commit under it and `dirty` is `true`. `committed` is the commit time in seconds since the epoch, read from the checkout, or `null` when the checkout lacks the commit. |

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
A `same` entry means the systems have identical output paths or differ
only in source or revision. When flops has an observed model but lacks
the derivation locally, it [compares output paths](cli.md#references).
Different paths give the reason `output-path`, even for a revision change
alone. A `changed` entry has computed `reasons` and a computed `model`
with these fields.

| Field in `model.value` | Meaning |
|---|---|
| `units` | Lists of added, removed, and changed units |
| `firewall.enable` | Firewall enablement on each side, in `from` and `to` |
| `firewall.opens`, `firewall.closes` | Ports or ranges opened or closed, prefixed with the interface name when applicable |
| `firewall.unmodeled` | Raw rule options set on either side |
| `vhosts`, `stateDirs` | Lists of added and removed names or paths |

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
      "effects": ["evaluate-flake", "observe-target"]
    }
  ],
  "effects": [
    { "name": "evaluate-flake", "meaning": "evaluates the checkout's flake with iets on this workstation. …" },
    { "name": "observe-target", "meaning": "reads the machine over SSH at its targetHost, even when the machine runs flops. The default login is root" }
  ],
  "exitCodes": [
    { "code": 1, "meaning": "diff succeeded and found a difference. --json includes the result" }
  ]
}
```

| Field | Meaning |
|---|---|
| `format` | The version of the JSON output of every command. A reader refuses a version newer than it knows. |
| `usage` | The synopsis. A command's `usage` takes the place of `COMMAND [ARGS]`. |
| `commands` | One object per implemented command, in the order of the usage text |
| `commands[].effects` | All effects the command can have across its options and references. A single run can do less. For example, `diff --from main --to wt` reads no target. A command with an empty list only prints. |
| `effects` | Every effect with its meaning, in the order of the table below |
| `exitCodes` | Every exit code with its meaning, as in [Exit status](cli.md#exit-status) |

| Effect | Meaning | Commands |
|---|---|---|
| `evaluate-flake` | Evaluates the checkout's flake with `iets` on this workstation. flops disables import from derivation. `iets` caches inputs and results under `XDG_CACHE_HOME`. | `machines`, `status`, `show`, `generations`, `diff`, `plan` |
| `write-local-store` | Adds paths to this workstation's Nix store: the `.drv` files of a batch evaluation (`--eval-batch`) with their inputs, and a target's flake source that `nix copy --from` copies from it | `diff`, `plan` |
| `observe-target` | Reads the machine over SSH at its `targetHost`, even when the machine runs flops. See [Reading a machine](cli.md#reading-a-machine). | `status`, `show`, `generations`, `diff`, `plan` |
| `run-target-code-as-root` | Puts the target system into the target's store and runs that system's code, `switch-to-configuration dry-activate`, as root. flops does not bound what that code writes. It requests no switch, no profile change, and no GC root. | `plan` |

A new kind of effect gets a new tag. A program that meets a tag it does not
know asks before it runs the command.

### `verify`

`verify` reports `result` as `"match"`, `"mismatch"`, or `"unknown"`. It is
`"unknown"` when the ledger lacks the records of the deploy.

## Plan file

`flops plan -o FILE` saves the same object that `--json` prints.

```json
{
  "flops": 1,
  "mode": "switch",
  "to": { "ref": "main", "rev": "3f2a…" },
  "machines": {
    "web1": {
      "bound": {
        "target": "/nix/store/…-nixos-system-web1-new",
        "hostKey": "SHA256:…",
        "current": "/nix/store/…-nixos-system-web1-old",
        "profile": null
      },
      "predict": {
        "value": { "stop": [], "restart": ["web.service"], "reload": [], "start": [], "other": [] },
        "evidence": "observed"
      }
    }
  }
}
```

`flops` is the plan format version. The mode is `switch`, `boot`, or
`test`. The shared target reference records the input as `ref` and its
resolved git commit as `rev`. For the working tree, a store path, or a
reference to a system on a machine, `rev` is null.

| Field under `machines.NAME` | Meaning |
|---|---|
| `bound.target` | The exact system output path used for the prediction |
| `bound.hostKey` | The fingerprint of the host key or certificate that SSH verified during dry activation |
| `bound.current` | The target of `/run/current-system` when flops planned |
| `bound.profile` | The resolved system profile path, or null when the machine has no profile |
| `predict` | The observed dry activation. The four action lists name units. `other` holds the remaining output lines. |

The planned `apply FILE` command uses the saved machines, targets, and
mode. It checks the bindings and predictions again.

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
| `binding-changed` | `apply` found a binding that differs from the plan, or `current` changed while `plan` ran. The exit code is 3. |
| `locked` | Another deploy holds the machine |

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

Before connecting over SSH, flops checks the working tree's inventory and
any target inventory it can read locally. When flops resolves an observed
path through its commit or source, it checks that inventory too.
`diff` skips that evaluation for a path with an observed model.
`plan` checks all selected targets before it copies a system
to any machine or runs dry activation.

When a system's source lacks `flops.data` or a declaration for the machine,
flops uses the working tree's `attrPath`. An assertion failure or an
evaluation error stops the command.
