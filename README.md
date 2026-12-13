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

Deploy the new system once with the flops version that built the running
system. After that deployment succeeds, use the new CLI. If the old CLI
is unavailable, use `nixos-rebuild switch --target-host`. On nix-darwin,
install the new module with `darwin-rebuild switch` on the machine.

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
