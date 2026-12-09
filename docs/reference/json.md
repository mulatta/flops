# JSON output

Status: the output of `diff` and `impact` is implemented. The rest is design.

With `--json`, every command prints one JSON object on stdout. Logs go to
stderr.

## Envelope

```json
{
  "flops": 1,
  "command": "diff",
  "result": {},
  "error": null
}
```

| Field | Type | Meaning |
|---|---|---|
| `flops` | integer | The format version. A reader refuses a version newer than it knows. |
| `command` | string | The command name. After a bad command line, the first word that is not an option, or `""` when there is none. |
| `result` | object or null | The command's result. `null` when `error` is set. |
| `error` | object or null | See [Errors](#errors) |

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
| `drv` | null or string | The toplevel derivation. `null` when an observed path could not be resolved. |
| `out` | string | The toplevel output path |
| `generation` | null or integer | The system profile generation, when read from the machine |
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

| Command | `result` fields |
|---|---|
| `status` | `machines`: one object per machine: `name`, `current`, `booted`, `profile`, `source`, `differs`, `failedUnits` |
| `show` | `current`, `booted`, `profile`, `generations`, `failedUnits`, `listeners` |
| `diff` | `from`, `to`, `sameModuloSource`, `units`, `firewall`, `vhosts`, `stateDirs`. See [diff](#diff). |
| `impact` | `from`, `to`, `changed`, `added`, `removed`: lists of machine names, and `units` per changed machine. See [impact](#impact). |
| `plan` | The plan object, see [Plan file](#plan-file) |
| `apply` | `deploy`, `generation`, `result`, `rebootRequired` |
| `verify` | `deploy`, `predicted`, `actual`, `result` |
| `log` | `entries`: ledger lines, see [Files on the machine](files.md#ledgerjsonl) |

### `diff`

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

### `verify`

`verify` reports `result` as `"match"`, `"mismatch"`, or `"unknown"`. It is
`"unknown"` when the ledger lacks the records of the deploy.

## Plan file

`flops plan -o FILE` writes this object, and `flops apply FILE` reads it.

```json
{
  "flops": 1,
  "host": "web1",
  "mode": "switch",
  "from": { "ref": "current", "out": "/nix/store/…", "generation": 41, "evidence": "observed" },
  "to": { "ref": "main", "rev": "…", "dirty": false, "drv": "/nix/store/….drv", "out": "/nix/store/…", "evidence": "computed" },
  "bound": {
    "hostKey": "SHA256:…",
    "current": "/nix/store/…",
    "profile": "/nix/store/…",
    "gcRoot": "/nix/var/nix/gcroots/flops/…"
  },
  "sameModuloSource": false,
  "predict": {
    "value": {
      "stop": [],
      "restart": ["telegraf.service"],
      "reload": [],
      "start": [],
      "other": []
    },
    "evidence": "observed"
  },
  "model": {
    "value": {
      "unitsChanged": ["telegraf.service"],
      "opens": [],
      "closes": [],
      "unmodeled": [],
      "vhostsAdded": [],
      "vhostsRemoved": [],
      "stateDirsAdded": []
    },
    "evidence": "computed"
  }
}
```

| Field | Meaning |
|---|---|
| `mode` | `"switch"`, `"boot"`, or `"test"` |
| `bound.hostKey` | The fingerprint of the machine's SSH host key when the plan was made |
| `bound.current` | The machine's `/run/current-system` when the plan was made |
| `bound.profile` | The target of the system profile when the plan was made |
| `bound.gcRoot` | The temporary GC root that keeps `to.out` on the machine until `apply` ends |
| `predict` | The output of `switch-to-configuration dry-activate` on the machine. `other` holds the lines that are not a unit list, such as a pending reboot. |
| `model` | The difference of `flops.model` between `from` and `to` |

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
| `tool-failed` | `git` or `iets` could not run, failed without an error record, or printed output that flops cannot read |
| `unresolved` | An observed path has no source link, or its source evaluates to another path |
| `unsupported-platform` | The command does not support the machine's class |
| `binding-changed` | `apply` found a binding that differs from the plan |
| `locked` | Another deploy holds the machine |
