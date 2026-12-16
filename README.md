# flops

Ops for flakes. flops tells you what runs on each machine built from your
flake, what a deploy of a given commit changes, and which of those answers
were computed and which the machine reported. Use `plan` to preview unit changes
on NixOS. After a merge, `flops apply web1` checks that `HEAD` is in
`origin/main` and deploys it. The target worker verifies the trial. flops confirms
it over a fresh SSH connection before the worker commits the change.

Declare the inventory in `flops.nix`. flops derives each machine's `class`
from its `system`.

```nix
{
  tags.server = "Runs services that other machines use.";

  machines.web1 = {
    system = "x86_64-linux";
    targetHost = "root@web1.example";
    tags = [ "server" ];
    modules = [ ./machines/web1 ];
  };
}
```

Import the file with `flops.inventory` in `flake.nix`.

```nix
{
  inputs.flops.url = "github:mulatta/flops";
  inputs.flops.inputs.nixpkgs.follows = "nixpkgs";

  outputs =
    inputs@{ flake-parts, ... }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      imports = [ inputs.flops.flakeModules.default ];
      flops.inventory.imports = [ ./flops.nix ];
    };
}
```

Commit the flake and inventory before you run flops. The CLI reads the
inventory at `HEAD` and ignores uncommitted changes. flops builds
`nixosConfigurations.web1`. `flops machines` lists the inventory
without connecting. The other commands below use SSH, even on `web1` itself.
The default `targetHost` is `root@web1`. This example sets it to
`root@web1.example`. You can also
[set a common suffix](docs/reference/inventory.md#adding-fields-to-machines).

```sh
flops machines
flops status web1
flops diff web1
flops plan web1
```

`flops diff web1` compares the running system with `HEAD`. To inspect a
pull request without contacting the machine, run
`flops diff web1 --from main --to '#12'`. flops fetches the pull request
from `origin`. See [References](docs/reference/cli.md#references) for
store paths and profile generations.

Without flake-parts, use `flops.lib.inventory` as in
[Inventory](docs/reference/inventory.md#entry-points). `nix flake check` warns that
the output `flops` is unknown. The warning is harmless.

## Upgrading flops

Before 1.0, the worker protocol and trial record format may change without
notice. The CLI requires the running worker to report the same protocol
number. The worker refuses to read an unfamiliar trial record.

When the running system has no worker, or its worker reports another
protocol, the CLI builds the worker of its own revision on the machine with
`nix build` and uses it for the rest of the run. The build stays rooted at
`/var/lib/flops/fallback-worker-<protocol>`. A machine that never had the
flops module gets it with the first `apply`. If the machine reboots into
its original system during that `apply`, nothing recovers it until the next
`apply` or `rollback`, which recovers it first and stops. After a confirmed
switch, flops looks for the link of its own protocol and does nothing more
without it. If the link exists and the new system's worker matches, flops
removes the link. Links of other protocols stay. If the new system's worker
still reports another protocol, flops keeps the link and warns: update the
flops input in the flake lock to the CLI's revision.

Update the flops input before the first `apply` to a machine without the
module, too. The target system brings the worker and the `flops-recover`
service of the revision its flake locks. An older revision can report the
same protocol and still lack the recovery of an interrupted first install.
If the machine reboots into such a target after its boot entry is installed
but before the worker removes the trial record, that recovery can stop
partway, and the next `apply` or `rollback` can report that recovery
failed. Run it again. Once the original system is active, flops builds the
worker of its own revision, and that worker finishes the recovery.

The build needs three things:

- A CLI built from the flops flake at a commit that
  `github:mulatta/flops` has. `flops --json version` names the worker it
  builds. A CLI built from a dirty tree has no commit. A CLI built from a
  fork or from an unpushed commit names a commit GitHub lacks. Set
  `FLOPS_WORKER_FLAKE` to a flake that the machine can fetch, such as
  `github:me/flops/<rev>`.
- A machine that can fetch that flake and either substitute the worker
  from a cache it trusts or build it.
- Root over SSH. Without root, the machine builds the worker without
  rooting it, and a garbage collection can remove it.

`rollback` refuses a generation without the flops module. Roll back on the
machine instead. On nix-darwin, flops reads the machine through the built
worker and tells you to install the new module with `darwin-rebuild switch`
on the machine.

When the build is not possible, deploy the new system once with the flops
version that built the running system, or use
`nixos-rebuild switch --target-host`. After that, use the new CLI.

## Documentation

- [Design](docs/design.md) explains why flops works the way it does.
- [Inventory](docs/reference/inventory.md) declares machines, tags, and service
  instances.
- [Service module](docs/reference/service.md) describes services that span
  machines.
- [Machine module](docs/reference/module.md) lists the `flops.*` options of
  each configuration.
- [CLI](docs/reference/cli.md) lists the commands, references, and exit codes.
- [JSON output](docs/reference/json.md) gives the `--json` format.
- [Files on the machine](docs/reference/files.md) gives the formats that
  monitoring can read.
