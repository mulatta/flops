# Inventory

Status: implemented.

The inventory module declares machines, tags, networks, and services that span
machines. flops evaluates it once and produces the machine
configurations, a module per external machine, the data that the CLI reads,
and checks.

## Entry points

Both entry points take the same inventory modules and produce the same outputs.

Add flops to the flake's inputs first:

```nix
{
  inputs.flops.url = "github:mulatta/flops";
  inputs.flops.inputs.nixpkgs.follows = "nixpkgs";
}
```

With flake-parts:

```nix
{
  outputs =
    inputs@{ flake-parts, ... }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      imports = [ inputs.flops.flakeModules.default ];
      flops.inventory.imports = [ ./flops.nix ];
    };
}
```

`flops.inventory = ./flops.nix;` works too. The flake-parts module declares
`flake.flops` as a lazy attribute set and adds `flops.checks` to `checks`.
It declares `flake.darwinConfigurations` with its type only, so it merges with
the declaration of nix-darwin's or clan's flake module.

Without flake-parts:

```nix
{
  outputs =
    inputs:
    inputs.flops.lib.inventory {
      inherit inputs;
      modules = [ ./flops.nix ];
    };
}
```

`flops.lib.inventory` returns an attribute set of flake outputs. When your flake
defines other outputs with the same names, merge each output by key, for
example `nixosConfigurations = inventory.nixosConfigurations // mine;`. A
top-level `//` replaces a whole output. Add `flops.checks` to your `checks`
yourself.

| Argument of `flops.lib.inventory` | Type | Meaning |
|---|---|---|
| `inputs` | attribute set | The flake's inputs, including `self` |
| `modules` | list of inventory modules | The inventory declaration |

## Inventory module

An inventory module has the class `flops.inventory`. By convention it lives
in `flops.nix` at the root of the repository. It receives the flake's `inputs`
as a module argument.

```nix
{
  tags.server = "Runs services that other machines use.";

  machines.web1 = {
    system = "x86_64-linux";
    targetHost = "root@web1.example";
    tags = [ "server" ];
    modules = [ ./machines/web1 ];
  };

  machines.laptop = {
    system = "aarch64-darwin";
    modules = [ ./machines/laptop ];
  };

  instances.monitoring = {
    service = ./services/monitoring;
    roles.server.machines.web1 = { };
    roles.agent.tags = [ "nixos" ];
  };
}
```

### Top-level options

| Option | Type | Default | Meaning |
|---|---|---|---|
| `tags.<name>` | string | none | Declares a tag, with a one-line description |
| `machines.<name>` | machine | none | See [Machines](#machines) |
| `networks.<name>` | network | none | See [Networks](#networks) |
| `assertions` | list of assertions | `[ ]` | See [Inventory assertions](#inventory-assertions) |
| `instances.<name>` | service instance | none | See [Service instances](#service-instances) |
| `pkgs` | lazy attribute set of raw values | `inputs.nixpkgs.legacyPackages` | One [package set](#package-sets) per system |
| `nixpkgs` | flake | `inputs.nixpkgs` | Provides `lib.nixosSystem` |
| `nix-darwin` | null or flake | `inputs.nix-darwin`, or `null` when the input does not exist | Provides `lib.darwinSystem`. Required when a machine has `class = "darwin"` and `external = false`: while it is `null`, evaluating that machine's configuration fails with "flops: a machine has class darwin, so the inventory needs nix-darwin". `flops.data` does not read it. |
| `specialArgs` | lazy attribute set of raw values | `{ inherit inputs self; }` | Passed to every generated configuration. flops replaces `self`, and `inputs.self`, with a copy that has no fetch metadata. See [Fetch metadata](#fetch-metadata). |

### Package sets

Within one evaluation, all machines that flops builds for the same `system`
share `pkgs.<system>` through `nixpkgs.pkgs`. External machines keep the
package set that their builder supplies. Reading `flops.data` does not
evaluate any package set.

Defining `pkgs` replaces the default set of systems. If a system is missing,
evaluating a machine that needs it fails with the machine name and system.
Machine modules for configurations that flops builds cannot set `nixpkgs.pkgs`,
`nixpkgs.overlays`, or `nixpkgs.config`. Supply overlays and configuration
when you import nixpkgs in the inventory. A machine can set
`nixpkgs.hostPlatform` or `nixpkgs.buildPlatform` only to the platforms of
that package set, so cross-compiling a machine needs a package set for it.

```nix
{ inputs, ... }:
{
  pkgs.x86_64-linux = import inputs.nixpkgs {
    system = "x86_64-linux";
    overlays = [ ./overlay.nix ];
  };
  pkgs.aarch64-darwin = inputs.nixpkgs.legacyPackages.aarch64-darwin;
}
```

## Machines

The attribute name is the machine name. The CLI uses the same name.

| Option | Type | Default | Meaning |
|---|---|---|---|
| `system` | string | required | The platform string, for example `x86_64-linux`. flops sets `nixpkgs.hostPlatform` to it with `lib.mkDefault`. |
| `class` | `"nixos"` or `"darwin"` | `"darwin"` for `*-darwin` systems, `"nixos"` otherwise | An explicit class must match the class that flops derives from `system`. A mismatch fails inventory evaluation, even for external machines. |
| `targetHost` | string | `root@<name>` | SSH destination for this machine, even when it runs the CLI. See [Reading a machine](cli.md#reading-a-machine). |
| `buildHost` | string | `targetHost` | SSH destination for builds when the target cannot substitute the closure. |
| `tags` | list of declared tags | `[ ]` | See [Tags](#tags) |
| `modules` | list of modules | `[ ]` | The machine's own configuration. Ignored when `external = true`. |
| `external` | boolean | `false` | The configuration is built outside flops. See [Configurations built elsewhere](#configurations-built-elsewhere). |
| `attrPath` | list of strings | `[ "nixosConfigurations" <name> ]` or `[ "darwinConfigurations" <name> ]` | Where the CLI finds the configuration in the flake |

### Adding fields to machines

An inventory module can declare `options.machines` again. The module system
merges the submodule with the one in flops. Use the added fields inside the
inventory, for example in [assertions](#inventory-assertions) or role settings.
flops leaves them out of [`flops.data`](#flopsdata) and the
[`inventory` argument](module.md#the-inventory-argument) of machine modules.

The same submodule can set a common SSH suffix with `lib.mkDefault`.
Here `web1` gets `root@web1.example`, and `web2` overrides the default.

```nix
{ config, lib, ... }:
{
  options.machines = lib.mkOption {
    type = lib.types.attrsOf (
      lib.types.submodule (
        { name, ... }:
        {
          options.owner = lib.mkOption { type = lib.types.str; };
          config.targetHost = lib.mkDefault "root@${name}.example";
        }
      )
    );
  };

  config.machines.web1 = {
    system = "x86_64-linux";
    owner = "ops";
  };
  config.machines.web2 = {
    system = "x86_64-linux";
    owner = "ops";
    targetHost = "root@backup.example";
  };
  config.assertions = [
    {
      name = "web-owners";
      assertion = config.machines.web1.owner == config.machines.web2.owner;
      message = "Both web servers must have the same owner.";
    }
  ];
}
```

## Tags

A machine's `tags` accepts declared tags only. A role's `tags` and the CLI's
`@tag` accept declared tags and these built-in tags, which flops computes
from each machine's class:

| Tag | Machines |
|---|---|
| `all` | Every machine |
| `nixos` | Every machine with `class = "nixos"` |
| `darwin` | Every machine with `class = "darwin"` |

Evaluation fails when:

- An inventory module declares a built-in tag.
- A machine lists a built-in tag or an undeclared tag.
- A role names a tag that is neither declared nor built in.

A declared tag that no machine has is a warning.

## Networks

Each `networks.<name>` declares the addresses of machines on one network.
You can set addresses directly or compute them in an inventory module.
flops leaves interface setup, address assignment, and routing to your
machine or service modules. Network membership does not change `targetHost`.

| Option | Type | Default | Meaning |
|---|---|---|---|
| `interface` | nonempty string | required | The interface name available to machine modules |
| `domain` | string | required | The suffix in `<machine>.<domain>`, for example `lan` or `lan.example` |
| `hosts` | boolean | `true` | Add all members to each member's hosts file |
| `members` | attribute set | `{ }` | Members keyed by machine name |
| `members.<machine>.ipv4` | null or string | `null` | An IPv4 address without a prefix length |
| `members.<machine>.ipv6` | null or string | `null` | An IPv6 address without a prefix length |

Every member must be a declared machine and have at least one address.
One member can have both an IPv4 and an IPv6 address. Addresses must be
unique within a network. Across networks, the same name can have only one
address per family. Name comparisons ignore case. The domain and the full
name must each fit in 253 characters. Each dot-separated label must have
1 to 63 ASCII letters, digits, or hyphens and start and end with a letter
or digit.

Evaluating any machine configuration or `flops.externalModules.<machine>`
checks every network, including those with `hosts = false`. Machine modules
can read every network through [`inventory.networks`](module.md#the-inventory-argument).
The CLI does not use network addresses, so `flops.data` omits networks and
does not evaluate their addresses.

With `hosts = true`, each member gets an entry for every member, including
itself, under `<machine>.<domain>`. External machines get the same entries
when they import their flops module. Nonmembers get no entries. Set
`hosts = false` when another tool manages names for that network.

- On NixOS, flops adds the names to `networking.hosts`.
- The pinned nix-darwin has no `networking.hosts` option. In
  `system.activationScripts.postActivation`, flops replaces the lines in
  `/etc/hosts` that end in ` # flops inventory`. It removes those lines when
  the machine leaves its last network. If `/etc/hosts` is a symlink, flops
  refuses to replace it.

## Inventory assertions

Use `assertions` for rules that depend on more than one machine. An inventory
module can read the merged declaration through `config`.

```nix
{ config, lib, ... }:
{
  assertions = [
    {
      name = "retired-monitored";
      assertion = lib.all (
        machine: !(lib.elem "retired" machine.tags && lib.elem "monitored" machine.tags)
      ) (lib.attrValues config.machines);
      message = "Remove retired machines from monitoring.";
    }
  ];
}
```

Each assertion requires a string `name`, a Boolean `assertion`, and a string
`message`. Names must be unique across inventory modules. Duplicate names
fail evaluation even when both rules pass.

`flops.data.assertions` lists the rules whose `assertion` is false. A direct
build stops during evaluation and prints each failed rule's name and message.
This also applies to a configuration that imports `flops.externalModules.<machine>`.

## Service instances

`instances.<name>.service` names the service module. The instance applies
the module to the machines that its roles select.

| Option | Type | Default | Meaning |
|---|---|---|---|
| `service` | path or service module | required | The service module. Its format is in [Service module](service.md). |
| `roles.<role>.machines.<machine>.settings` | lazy attribute set of anything | `{ }` | Puts the machine in the role, with settings for this machine |
| `roles.<role>.tags` | list of tags | `[ ]` | Puts every machine with one of these tags in the role |
| `roles.<role>.exclude` | list of machine names | `[ ]` | Removes these machines from the role |
| `roles.<role>.settings` | lazy attribute set of anything | `{ }` | Settings for every machine in the role |

A machine is in a role when `machines` names it or `tags` matches it, and
`exclude` does not name it. A machine that `machines` names and `exclude` also
names is not in the role.

Evaluation of `flops.data` and of every machine configuration fails when:

- `machines` or `exclude` names a machine that the inventory does not declare.
- `tags` names a tag that is neither declared nor built in.
- The instance names a role that the service module does not declare.
- The service module violates a constraint of its manifest. See
  [Manifest](service.md#manifest).
- The service module has no `_class = "flops.service"`.
- An [interface declaration](service.md#interfaces) conflicts with another
  service, or an [export](service.md#exports-result) has a duplicate key,
  an invalid value, or no unique receiver.

flops merges the settings of a machine in a role from three layers:

1. The option defaults of the role's `interface` in the service module.
2. `roles.<role>.settings`, at the priority of `lib.mkDefault`.
3. `roles.<role>.machines.<machine>.settings`, at normal priority.

The priority applies per option. A machine that defines an option replaces the
role's whole value for that option, including an `attrsOf` or a list:

| Role settings | Machine settings | Result |
|---|---|---|
| `{ labels.env = "prod"; targets = [ "a" ]; }` | `{ labels.rack = "r1"; targets = [ "b" ]; }` | `{ labels.rack = "r1"; targets = [ "b" ]; }` |
| `{ labels.env = "prod"; port = 80; }` | `{ port = 8080; }` | `{ labels.env = "prod"; port = 8080; }` |

## Outputs

| Output | Content |
|---|---|
| `nixosConfigurations.<machine>` | For each machine with `class = "nixos"` and `external = false`: `nixpkgs.lib.nixosSystem` with the machine's `modules`, the machine module, `flops.flake`, `flops.revision`, the [`inventory` module argument](module.md#the-inventory-argument), the modules that the machine's services contribute, and `specialArgs` |
| `darwinConfigurations.<machine>` | The same for `class = "darwin"`, with `nix-darwin.lib.darwinSystem` |
| `flops.externalModules.<machine>` | For each machine with `external = true`: one module of the machine's class with the machine module, `flops.flake`, `flops.revision`, the `inventory` module argument, the internal option `flops.machine` set to the machine's name, and the service modules |
| `flops.data` | The [inventory data](#flopsdata) that the CLI reads. It contains no configuration and no module. |
| `flops.checks.<system>` | A `flops-<machine>` check for every machine and a `toplevel-<machine>` check for each machine on this system. See [Checks](#checks). |

Each output is computed per machine on demand. Evaluating one machine calls
`perInstance` only for that machine. It still checks the manifests, roles,
and exports of all service instances, because the errors in
[Service instances](#service-instances) apply to every machine.

`flops.data` and `flops.externalModules` read only the inventory declaration. They
never read a machine configuration. Machine configurations depend on the
inventory, and the inventory does not depend on them.

### `flops.data`

`nix eval --json .#flops.data` prints an object with these keys.

| Key | Content |
|---|---|
| `machines.<name>` | Only `class`, `system`, `tags`, `external`, `attrPath`, `targetHost`, and `buildHost`. The list in `tags` excludes built-in tags. |
| `tags.<name>` | Every declared and built-in tag, with its `description` and the sorted names of its `machines` |
| `assertions` | The `name` and `message` of each failed [inventory assertion](#inventory-assertions) in list order. The list is empty when all assertions pass. |

The CLI resolves `@tag` through `tags`, so a tag that is missing there is a
usage error.

## Fetch metadata

The `self` that generated configurations receive has no `rev`, `shortRev`,
`dirtyRev`, `dirtyShortRev`, `revCount`, `lastModified`, `lastModifiedDate`,
or `submodules`, and neither has its `sourceInfo`. These values depend on how
the flake was fetched, and a module that reads them would make the system path
depend on it. `self.outPath`, `self.narHash`, `self.inputs`, and the flake's
outputs stay. `flops.flake` of every machine and `inputs.self` in
`specialArgs` are the same copy. The inventory sets `flops.revision` from the
`rev` or `dirtyRev` of the flake instead, so the commit reaches only
[`flops/revision`](files.md#revision).

External machines receive whatever `self` the other tool passes.

## Configurations built elsewhere

Set `external = true` for a machine whose configuration another tool builds,
for example clan. flops then produces no configuration for the machine. Import
`flops.externalModules.<machine>` into the configuration that the other tool
builds.

With clan, one binding imports the module into every external machine:

```nix
clan.machines = lib.mapAttrs (_: module: {
  imports = [ module ];
}) inputs.self.flops.externalModules;
```

In a flake-parts flake, `inputs.self` is the flake itself. The CLI evaluates
the configuration at `attrPath`. A configuration that does not import its
module still evaluates and builds. `flops.checks` is where the omission fails.

## Checks

For each system in `lib.systems.flakeExposed`, `flops.checks.<system>` contains
`toplevel-<machine>` for every machine whose `system` matches, including
external machines. The check builds `config.system.build.toplevel` of the
configuration at the machine's `attrPath`.

Each system also has a `flops-<machine>` check for every machine in the
inventory. This check fails in the following cases.

- An external machine has no configuration at its `attrPath`.
- An external machine's configuration does not import
  `flops.externalModules.<machine>`, or imports the module of another machine.
  Each module sets the internal option `flops.machine` to the name of its
  machine, and the check compares that name.
- An external machine's configuration has a class that differs from the
  machine's `class`.
- A configuration's final `nixpkgs.hostPlatform` differs from the machine's
  `system`.

Every system in `flops.checks` shares one evaluation of the inventory.

Unknown tags, unknown machine names, and violated service constraints are not
checks. They fail evaluation, as [Tags](#tags) and
[Service module](service.md#manifest) describe.

## Planned

| Feature | Meaning |
|---|---|
| `machines/<name>/configuration.nix` | Added to `modules` when the file exists |
| `flops.nix` | Imported by the flake-parts module when the file exists |
