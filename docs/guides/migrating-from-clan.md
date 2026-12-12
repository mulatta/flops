# Move a clan service to flops

This guide moves one clan service to a flops service while clan still builds
the machines. Move one service at a time. After each move, compare the
systems before and after, so that you know the move changed nothing.

## Wire flops into the flake

Before you move a service, declare every machine in the inventory with
`external = true`, and import each machine's `flops.externalModules.<machine>`
into its clan configuration. In a flake-parts flake with clan's flake module,
`flake.nix` gets these lines:

```nix
{
  inputs.flops.url = "github:mulatta/flops";
  inputs.flops.inputs.nixpkgs.follows = "nixpkgs";

  outputs =
    inputs@{ flake-parts, ... }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      imports = [
        inputs.clan-core.flakeModules.default
        inputs.flops.flakeModules.default
      ];
      flops.inventory.imports = [ ./flops.nix ];
      clan.machines = builtins.mapAttrs (_: module: {
        imports = [ module ];
      }) inputs.self.flops.externalModules;
    };
}
```

`flops.nix` lists the machines:

```nix
{
  machines.web1 = {
    system = "x86_64-linux";
    targetHost = "root@web1.example";
    external = true;
  };
}
```

Commit the flake and inventory. Run `flops machines` to check the SSH
destinations at `HEAD`. flops uses `root@web1`
unless you set `targetHost` as above. It uses SSH even on the machine that
runs flops. If several names share a domain, you can
[set a common suffix](../reference/inventory.md#adding-fields-to-machines).

To try a local checkout of flops, set the input to
`git+file:///path/to/flops?rev=<commit>`, where `<commit>` is the full
40-character commit hash. The options are in
[Configurations built elsewhere](../reference/inventory.md#configurations-built-elsewhere).

## Change the service module

A clan service module and a flops service module have the same shape. Make
these changes:

| clan | flops |
|---|---|
| `_class = "clan.service"` | `_class = "flops.service"` |
| `manifest.constraints.roles.<role>.minMachines` | `manifest.constraints.roles.<role>.min` |
| `manifest.constraints.roles.<role>.maxMachines` | `manifest.constraints.roles.<role>.max` |
| `manifest.categories`, `manifest.readme`, `manifest.exports` | Remove them. flops rejects attributes that it does not declare. |
| `perMachine` | Move its module into `perInstance` of each role. |
| `exports`, `mkExports` | Declare [interfaces](../reference/service.md#interfaces) on the receiver. Publish values with [`roles.<role>.exports`](../reference/service.md#exports-result) on the sender. |
| `roles.<role>.perInstance = _: { };` | Keep it, or remove it. A role without `perInstance` adds nothing to its machines. |

`perInstance` receives `instanceName`, `machine`, `settings`, `roles`, and `interfaces`.
`machine` is `{ name, class, tags }`, without clan's `machine.roles`. Each
entry of `roles.<role>.machines` has `class`, `tags`, `settings`, and
`exports.local`. A service that reads `roles.<role>.machines or { }` for a role
that the instance may leave empty works unchanged. In flops, every role of
the service is present.

For example, this clan role:

```nix
{
  _class = "clan.service";
  manifest.constraints.roles.server = {
    minMachines = 1;
    maxMachines = 1;
  };
  roles.server.perInstance =
    { roles, ... }:
    {
      nixosModule = import ./server { agents = builtins.attrNames roles.agent.machines; };
    };
}
```

becomes this flops role:

```nix
{
  _class = "flops.service";
  manifest.constraints.roles.server = {
    min = 1;
    max = 1;
  };
  roles.server.perInstance =
    { roles, ... }:
    {
      nixosModule = import ./server { agents = builtins.attrNames roles.agent.machines; };
    };
}
```

## Move the instance

1. Remove the instance from `clan.inventory.instances`, and remove the
   module from `clan.modules`.
2. Declare `instances.<name>` in `flops.nix`. Use these fields in the instance.

   | clan inventory | flops inventory |
   |---|---|
   | `module.name`, `module.input` | `service = ./services/<name>;` |
   | `roles.<role>.machines.<machine>.settings` | The same |
   | `roles.<role>.settings` | The same, at the priority of `lib.mkDefault`. See [Settings](#settings). |
   | `roles.<role>.tags.<tag> = { };` | `roles.<role>.tags = [ "<tag>" ];` |
   | `roles.<role>.extraModules` | Not supported. Add the module to the service or to `machines.<machine>.modules`. |

3. Declare every tag that the instance uses in `flops.nix`. The built-in tags
   `all`, `nixos`, and `darwin` need no declaration.

## Replace computed tags

flops has no computed tags. A clan tag that a function computes becomes a
built-in or declared tag plus `exclude`. For example, this clan tag:

```nix
{
  clan.inventory.tags =
    { config, ... }:
    {
      monitored = builtins.filter (name: name != "old") config.nixos;
    };
}
```

becomes `exclude` on the role:

```nix
{
  instances.monitoring.roles.agent = {
    tags = [ "nixos" ];
    exclude = [ "old" ];
  };
}
```

`exclude` names machines. A clan tag that a function computes from another
tag, such as `retired`, follows that tag. `exclude` does not: when a machine
retires later, add it to `exclude` too.

## Settings

clan merges role settings and machine settings. flops gives each option one
winner. When a machine sets an option, the role's value for that option drops
out, including the other keys of an attribute set:

| Role settings | Machine settings | clan | flops |
|---|---|---|---|
| `{ labels.env = "prod"; }` | `{ labels.rack = "r1"; }` | `{ labels = { env = "prod"; rack = "r1"; }; }` | `{ labels.rack = "r1"; }` |
| `{ port = 80; }` | `{ port = 8080; }` | conflict, unless one side uses `lib.mkForce` | `{ port = 8080; }` |

When a moved service relies on the merge, restate the role's keys in each
machine's settings.

## Compare the systems

Compare each machine's system before and after the move. Check out the
commit before the move in the current directory and the commit after it in
`../after`. Evaluate the toplevel derivation of each machine on both sides,
and compare the two with `iets diff`:

```console
$ before=$(nix eval --raw .#nixosConfigurations.web1.config.system.build.toplevel.drvPath)
$ after=$(nix eval --raw ../after#nixosConfigurations.web1.config.system.build.toplevel.drvPath)
$ iets diff --all --json "$before" "$after"
```

`--all` walks every level of input derivations. The default depth can stop
above the derivation that differs.

The move changed nothing on a machine when the two derivations are equal, or
equal modulo source when the source link is on. The rule is in
[Two systems are equal when they differ only in the source link](../design.md#two-systems-are-equal-when-they-differ-only-in-the-source-link).
Otherwise, read the difference with `nix-diff`. Two causes are known:

- A setting that clan merged and flops replaced. The service's configuration
  changed. Restate the setting per machine.
- The order of a list option, such as `systemd.tmpfiles.rules`. flops adds
  the service's modules where the machine imports
  `flops.externalModules.<machine>`, and clan added them at another place in
  the module list, so the definitions of a list merge in another order. The
  generated file then has the same lines in another order. `nix-diff`
  names the derivation that differs, for example `nixos-tmpfiles.d`.
  Compare the sorted text of its two versions:

  ```console
  $ nix-diff --line-oriented "$before" "$after" | grep -o '/nix/store/[^ ]*-nixos-tmpfiles.d.drv'
  /nix/store/…-nixos-tmpfiles.d.drv
  /nix/store/…-nixos-tmpfiles.d.drv
  $ old=/nix/store/…-nixos-tmpfiles.d.drv
  $ new=/nix/store/…-nixos-tmpfiles.d.drv
  $ nix derivation show "$old" | jq -er '.derivations[].structuredAttrs.text' > old.txt
  $ nix derivation show "$new" | jq -er '.derivations[].structuredAttrs.text' > new.txt
  $ diff <(sort old.txt) <(sort new.txt) && echo same lines
  same lines
  ```

  `jq -e` fails when the derivation has no `text`, so an empty file cannot
  pass as equal.

  When the sorted lines on both sides are equal, the move changed only the
  order. The changed file still changes the restart trigger of
  `systemd-tmpfiles-resetup.service`.
