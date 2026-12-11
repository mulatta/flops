# JSON output

Status: the output of `help`, `version`, `machines`, `status`, `show`, `diff`, `impact`,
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
| `rev` | null or string | The commit, when the reference is a git revision |
| `dirty` | boolean | Whether the evaluated tree had uncommitted changes |
| `drv` | string | The toplevel derivation |
| `out` | string | The toplevel output path |
| `generation` | null or integer | The system profile generation, when read from the machine. For `current` and `booted`, the newest generation with the same path. |
| `evidence` | `"computed"`, `"observed"`, or `"proven"` | How `out` was obtained |

## Values with evidence

Every field in a result that reports a value from a machine or a comparison
has this shape:

```json
{ "value": ["telegraf.service"], "evidence": "computed" }
```

A value that flops could not obtain is `{ "value": null, "evidence": null,
"reason": "unresolved" }`.

## Results

| Command | Fields of the result |
|---|---|
| `help` | `format`, `usage`, `commands`, `effects`, `exitCodes`. See [help](#help). |
| `version` | `version`: the version of flops |
| `machines` | `machines`: one object per declared machine with `name`, `class`, `system`, `tags`, and `targetHost`. |
| `status` | `machines`: one object per machine. See [status](#status). |
| `show` | `current`, `booted`, `source`, `profile`, `generations`, `failedUnits`, `listeners`. See [show](#show). |
| `diff` | `from`, `to`, `sameModuloSource`, `units`, `firewall`, `vhosts`, `stateDirs`. See [diff](#diff). |
| `impact` | `from`, `to`, `changed`, `added`, `removed`: lists of machine names, and `units` per changed machine. See [impact](#impact). |
| `plan` | The plan object, see [Plan file](#plan-file) |
| `apply` | `deploy`, `generation`, `result`, `rebootRequired` |
| `verify` | `deploy`, `predicted`, `actual`, `result` |
| `log` | `entries`: ledger lines, see [Files on the machine](files.md#ledgerjsonl) |

### `status`

The result carries every value that flops read or computed, for a program to
use. The [status table](cli.md#status-table) shows a part of it.

```json
{
  "version": 1,
  "observedAt": 1700172800,
  "ref": "origin/main",
  "to": null,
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
      },
      "differs": null
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `version` | The version of this format |
| `observedAt` | Seconds since the epoch when flops started reading the machines |
| `ref` | The reference branch of the `--flake` checkout: `origin/HEAD` or `main`. `null` when there is neither. |
| `to` | The `--to` reference, or `null` |
| `name`, `class`, `targetHost` | The machine as the fleet declares it |
| `reachable` | `false` when `ssh` could not connect |
| `error` | `null`, or an [error](#errors) when flops could not read the machine. The fields that report a value then have the error's code as their `reason`. |
| `state` | `ok`, `pending`, `problem`, or `unknown`, as the mark in the [status table](cli.md#status-table) |
| `current`, `booted` | The targets of `/run/current-system` and `/run/booted-system`: `out` is the system, `source` the target of its `flake` link, and `revision` the content of its [`flops/revision`](files.md#revision). `source` and `revision` are `null` when the system has none. |
| `profile` | The generation that the system profile points at, or `null` when the machine has no system profile |
| `generations` | Every system profile generation with its `out`, `source`, and `revision` |
| `failedUnits` | The units that `systemctl --failed` lists |
| `bootParts` | The parts among `kernel`, `initrd`, and `kernel-modules` that differ between the booted and current systems |
| `bootRequired` | `true` when `bootParts` is not empty |
| `position` | Where the commit in `current.revision` sits against `ref`. `place` is `onRef` with `behind`, `notOnRef`, `notInCheckout`, or `unknown` with a `reason`: `no-revision`, `not-a-git-checkout`, `no-reference`, or `git-failed`. For a dirty tree, `rev` is the commit under it and `dirty` is `true`. `committed` is the commit time in seconds since the epoch, read from the checkout, or `null` when the checkout lacks the commit. |
| `differs` | `null` without `--to`. With `--to`, `true` when `current` and `REF` are not equal modulo source, and `false` without resolving the source when `current` is the out path of `REF`. The reason is `unresolved` when `current` or `REF` could not be resolved through its revision or source link. |

On a darwin machine, `booted`, `failedUnits`, `bootParts`, and `bootRequired`
have the reason `unsupported-platform`.

### `show`

`profile` and `failedUnits` mean what they mean in [status](#status).
`current` and `booted` are paths here, and `source` is the target of the
`flake` link in `current`. `generations` lists every system profile generation, and
`listeners` lists every listening TCP socket:

```json
{
  "generations": {
    "value": [
      { "number": 40, "out": "/nix/store/…-nixos-system-web1-…", "source": null },
      { "number": 41, "out": "/nix/store/…-nixos-system-web1-…", "source": "/nix/store/…-source" }
    ],
    "evidence": "observed"
  },
  "listeners": {
    "value": [{ "address": "0.0.0.0", "port": 22 }, { "address": "[::]", "port": 22 }],
    "evidence": "observed"
  }
}
```

A generation's `source` is the target of the `flake` link in its path. A
listener's `address` is the local address that `ss` prints, with the brackets
of an IPv6 address and the `%` suffix of an interface. On a darwin machine,
`listeners` has the reason `unsupported-platform`.

### `diff`

With `--all`, `machines` lists one comparison per machine. Each entry adds its `name` to the fields below.

`from` and `to` are [system references](#system-references). Every other field
is a value with evidence:

```json
{
  "from": { "ref": "main", "rev": "3f2a…", "dirty": false, "drv": "/nix/store/…-nixos-system-web1-….drv", "out": "/nix/store/…", "generation": null, "evidence": "computed" },
  "to": { "ref": "wt", "rev": null, "dirty": true, "drv": "/nix/store/…-nixos-system-web1-….drv", "out": "/nix/store/…", "generation": null, "evidence": "computed" },
  "sameModuloSource": { "value": false, "evidence": "computed" },
  "units": { "value": { "added": [], "removed": [], "changed": ["telegraf.service"] }, "evidence": "computed" },
  "firewall": {
    "value": {
      "enable": { "from": true, "to": true },
      "opens": ["tcp/443", "tcp/8000-8100"],
      "closes": ["wg0 tcp/9100"],
      "unmodeled": ["networking.firewall.extraInputRules"]
    },
    "evidence": "computed"
  },
  "vhosts": { "value": { "added": ["c.example"], "removed": [] }, "evidence": "computed" },
  "stateDirs": { "value": { "added": ["/var/lib/new"], "removed": [] }, "evidence": "computed" }
}
```

| Field | Meaning |
|---|---|
| `sameModuloSource` | The two toplevels are equal modulo source, as [the design](../design.md#two-systems-are-equal-when-they-differ-only-in-the-source-link) defines it |
| `units` | The units that `flops.model` of one side has and the other has not, and the units whose model differs |
| `firewall.enable` | `networking.firewall.enable` on each side |
| `firewall.opens`, `firewall.closes` | The ports that only `to` or only `from` opens, as `PROTO/PORT` or `PROTO/FROM-TO`, with the interface name and a space in front for a port of one interface. A trusted interface opens every port and appears as `NAME all`. |
| `firewall.unmodeled` | The raw rule options that are set on either side. A port they open is in no list. |
| `vhosts`, `stateDirs` | The names and directories that only one side has |

### `impact`

`from` and `to` name the two revisions with `ref`, `rev`, and `dirty`, as in
a system reference. Each machine has its own system, so they carry no `drv`
or `out`.

```json
{
  "from": { "ref": "main", "rev": "3f2a…", "dirty": false },
  "to": { "ref": "HEAD", "rev": "8e0c…", "dirty": false },
  "changed": { "value": ["web1"], "evidence": "computed" },
  "added": { "value": ["db1"], "evidence": "computed" },
  "removed": { "value": [], "evidence": "computed" },
  "units": { "value": { "web1": { "added": [], "removed": [], "changed": ["nginx.service"] } }, "evidence": "computed" }
}
```

A machine is in `changed` when its two systems are not equal modulo source.
`units` has an entry for each changed machine, in the shape of `units` in
`diff`.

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
      "name": "impact",
      "usage": "impact [SELECTOR...] --from REF --to REF",
      "summary": "the machines whose system changes",
      "effects": ["evaluate-flake", "write-local-store"]
    }
  ],
  "effects": [
    { "name": "evaluate-flake", "meaning": "evaluates the checkout's flake with iets on this workstation; …" }
  ],
  "exitCodes": [
    { "code": 1, "meaning": "different: status, diff, or impact found a difference. It is not a failure, and the result is filled." }
  ]
}
```

| Field | Meaning |
|---|---|
| `format` | The version of the JSON output of every command. A reader refuses a version newer than it knows. |
| `usage` | The synopsis. A command's `usage` takes the place of `COMMAND [ARGS]`. |
| `commands` | One object per implemented command, in the order of the usage text |
| `commands[].effects` | The effects that the command may have, from the closed set below. The list is an upper bound over every option and reference the command takes; a run can do less, as `status` without `--to` adds nothing to the local store. A command with an empty list only prints. |
| `effects` | Every effect with its meaning, in the order of the table below |
| `exitCodes` | Every exit code with its meaning, as in [Exit status](cli.md#exit-status) |

| Effect | Meaning | Commands |
|---|---|---|
| `evaluate-flake` | Evaluates the checkout's flake with `iets` on this workstation. Import-from-derivation may build, and the `iets` cache under `XDG_CACHE_HOME` gets the flake inputs and the results. | `machines`, `status`, `show`, `diff`, `impact`, `plan` |
| `write-local-store` | Adds paths to this workstation's Nix store: the `.drv` files of a batch evaluation (`--eval-batch`) with their inputs, and a target's flake source that `nix copy --from` copies from it | `status`, `diff`, `impact`, `plan` |
| `observe-target` | Logs in to the target as its `targetHost` says, which may be as root, and reads its state. With a `null` `targetHost` it runs on this workstation as the current user. See [Reading a machine](cli.md#reading-a-machine). | `status`, `show`, `diff`, `plan` |
| `run-target-code-as-root` | Puts the target system into the target's store and runs that system's code, `switch-to-configuration dry-activate`, as root. flops does not bound what that code writes. It requests no switch, no profile change, and no GC root. | `plan` |

A new kind of effect gets a new tag. A program that meets a tag it does not
know asks before it runs the command.

### `verify`

`verify` reports `result` as `"match"`, `"mismatch"`, or `"unknown"`. It is
`"unknown"` when the ledger lacks the records of the deploy.

## Plan file

With `--all`, the result and plan file contain `flops`, `mode`, `to` with
`ref` and `rev`, and a `machines` object keyed by name. Each machine has
`bound` with its target output path in `target` and the bindings below,
and `predict` with its observed unit actions.

`flops plan -o FILE` writes this object, and `flops apply FILE` reads it.

```json
{
  "flops": 1,
  "host": "web1",
  "mode": "switch",
  "from": { "ref": "current", "out": "/nix/store/…", "generation": 41, "evidence": "observed" },
  "to": { "ref": "main", "rev": "…", "dirty": false, "drv": "/nix/store/….drv", "out": "/nix/store/…", "generation": null, "evidence": "computed" },
  "bound": {
    "hostKey": "SHA256:…",
    "current": "/nix/store/…",
    "profile": "/nix/store/…"
  },
  "sameModuloSource": { "value": false, "evidence": "computed" },
  "predict": {
    "value": {
      "stop": [],
      "restart": ["telegraf.service"],
      "reload": [],
      "start": [],
      "other": ["would activate the configuration..."]
    },
    "evidence": "observed"
  },
  "model": {
    "value": {
      "units": { "added": [], "removed": [], "changed": ["telegraf.service"] },
      "firewall": { "enable": { "from": true, "to": true }, "opens": [], "closes": [], "unmodeled": [] },
      "vhosts": { "added": [], "removed": [] },
      "stateDirs": { "added": [], "removed": [] }
    },
    "evidence": "computed"
  }
}
```

| Field | Meaning |
|---|---|
| `flops` | The version of the plan file format. A reader refuses a version newer than it knows. |
| `mode` | `"switch"`, `"boot"`, or `"test"` |
| `from` | The machine's `current` when the plan was made. `generation` is the newest profile generation with that path. |
| `to` | A [system reference](#system-references) |
| `bound.hostKey` | The SHA256 fingerprint of the host key that `ssh` verified when the plan was made. For a host certificate it is the fingerprint of the certified key, which `ssh-keyscan` also prints. Through a `ProxyJump`, it is the key of the target, not of the jump host. `null` for a machine whose `targetHost` is `null`. |
| `bound.current` | The machine's `/run/current-system` when the plan was made |
| `bound.profile` | The store path that the system profile resolves to when the plan was made, or `null` when the machine has no system profile |
| `sameModuloSource` | As in [diff](#diff), between `from` and `to`. The reason is `unresolved` when `from` cannot be resolved through its revision or source link. |
| `predict` | The output of `switch-to-configuration dry-activate` on the machine. `stop`, `restart`, `reload`, and `start` come from its `would … the following units:` lines. `other` holds every other line, such as the output of the activation scripts, a line about user units, units that it would not stop, and a pending restart of systemd. |
| `model` | The difference of `flops.model` between `from` and `to`, in the shape of `units`, `firewall`, `vhosts`, and `stateDirs` in [diff](#diff). The reason is `unresolved` when `from` cannot be resolved through its revision or source link. |

`flops apply` reads the host key, `/run/current-system`, and the profile again,
and runs the dry activation again. It exits with code 3 when any of them
differs from the plan.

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

| Code from flops | Meaning |
|---|---|
| `usage` | A bad command line, an unknown machine or tag, or a reference that names no commit |
| `tool-failed` | `git` or `iets` could not run, failed without an error record, or printed output that flops cannot read. flops also exits 2 with this error on standard error when it cannot write standard output. |
| `unresolved` | An observed path names no clean commit that the checkout has and has no source link, or its commit or source evaluates to another path. The message says which. |
| `unreachable` | `ssh` could not connect or log in to the machine. Its `source` is `"ssh"`, and the exit code is 75. |
| `unsupported-platform` | The command does not support the machine's class |
| `binding-changed` | `apply` found a binding that differs from the plan, or `current` changed while `plan` ran. The exit code is 3. |
| `locked` | Another deploy holds the machine |
