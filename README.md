# flops

Ops for flakes. flops tells you what runs on each machine built from your
flake, what a deploy of a given commit changes, and which of those answers
were computed and which the machine reported. It then deploys and rolls back
on the basis of those answers.

Status: design. Only the machine module's source link and `inputs.json`
are implemented.

Declare the fleet in `flops.nix`:

```nix
{
	tags.server = "Runs services that other machines use.";

	machines.web1 = {
		class = "nixos";
		system = "x86_64-linux";
		targetHost = "root@web1.example";
		tags = [ "server" ];
		modules = [ ./machines/web1 ];
	};
}
```

Import it in `flake.nix`:

```nix
{
	inputs.flops.url = "github:mulatta/flops";
	inputs.flops.inputs.nixpkgs.follows = "nixpkgs";

	outputs = inputs@{ flake-parts, ... }:
		flake-parts.lib.mkFlake { inherit inputs; } {
			imports = [ inputs.flops.flakeModules.default ];
			flops.imports = [ ./flops.nix ];
		};
}
```

flops builds `nixosConfigurations.web1`. Then:

```sh
flops status web1
flops diff web1 --to main
flops plan web1 --to main -o web1.plan
flops apply web1.plan
flops verify web1
```

Without flake-parts, use `flops.lib.fleet` as in
[Fleet](docs/reference/fleet.md#entry-points). `nix flake check` warns that
the output `flops` is unknown. The warning is harmless.

## Documentation

- [Design](docs/design.md) explains why flops works the way it does.
- [Fleet](docs/reference/fleet.md) declares machines, tags, and service
  instances.
- [Service module](docs/reference/service.md) describes services that span
  machines.
- [Machine module](docs/reference/module.md) lists the `flops.*` options of
  each configuration.
- [CLI](docs/reference/cli.md) lists the commands, references, and exit codes.
- [JSON output](docs/reference/json.md) gives the `--json` format and the plan
  file.
- [Files on the machine](docs/reference/files.md) gives the formats that
  monitoring can read.
