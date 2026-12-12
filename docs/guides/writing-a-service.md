# Write a service

A service configures several machines that work together, such as a metrics
server and the agents that it scrapes. This guide writes a `monitoring`
service with a `server` role and an `agent` role and applies it to an inventory.
The exact attributes are in [Service module](../reference/service.md) and
[Service instances](../reference/inventory.md#service-instances).

## Write the service module

1. Create `services/monitoring/default.nix`:

	```nix
	{
		_class = "flops.service";

		manifest = {
			name = "monitoring";
			description = "Collect metrics from every agent on one server.";
			constraints.roles.server = {
				min = 1;
				max = 1;
			};
		};

		roles.server = {
			description = "Scrape every agent.";
			interface =
				{ lib, ... }:
				{
					options.retention = lib.mkOption {
						type = lib.types.str;
						default = "30d";
					};
				};
			perInstance =
				{ roles, settings, ... }:
				{
					nixosModule = import ./server.nix {
						agents = builtins.attrNames roles.agent.machines;
						inherit (settings) retention;
					};
				};
		};

		roles.agent = {
			description = "Expose metrics to the server.";
			perInstance =
				{ roles, ... }:
				{
					nixosModule = import ./agent.nix {
						servers = builtins.attrNames roles.server.machines;
					};
				};
		};
	}
	```

	`_class = "flops.service"` is required. Without it, evaluation fails.

2. Write `server.nix` and `agent.nix` as functions that return a NixOS
	module. `perInstance` passes them the machine names they need.
	`server.nix`:

	```nix
	{ agents, retention }:
	{ inventory, ... }:
	let
		inherit (inventory.networks.metrics) domain;
	in
	{
		services.prometheus = {
			enable = true;
			retentionTime = retention;
			scrapeConfigs = [
				{
					job_name = "node";
					static_configs = [
						{ targets = map (agent: "${agent}.${domain}:9100") agents; }
					];
				}
			];
		};
	}
	```

	`agent.nix`:

	```nix
	{ servers }:
	{
		services.prometheus.exporters.node = {
			enable = true;
			openFirewall = servers != [ ];
		};
	}
	```

`perInstance` gets only what the inventory declares: the instance name, this
machine's name, class, and tags, its settings, and the same for every machine
in every role. It cannot read another machine's configuration.

To support nix-darwin machines, return `darwinModule` beside `nixosModule`.
A machine whose class has no module in the result gets nothing.

## Apply the service in the inventory

Declare the [network](../reference/inventory.md#networks) that connects the
server and agents in `flops.nix`. Use the interface and addresses you
configured on the machines. Choose an instance name and set
`instances.<name>.service` to the module you wrote.

```nix
{
	tags.server = "Runs services that other machines use.";

	machines.web1 = {
		system = "x86_64-linux";
		tags = [ "server" ];
		modules = [ ./machines/web1 ];
	};

	machines.web2 = {
		system = "x86_64-linux";
		modules = [ ./machines/web2 ];
	};

	networks.metrics = {
		interface = "wg0";
		domain = "metrics.example";
		members.web1.ipv4 = "192.0.2.1";
		members.web2.ipv4 = "192.0.2.2";
	};

	instances.monitoring = {
		service = ./services/monitoring;
		roles.server.machines.web1.settings.retention = "90d";
		roles.agent.tags = [ "nixos" ];
	};
}
```

`web1` is the server. Every NixOS machine, `web1` included, is an agent.
flops adds `web1.metrics.example` and `web2.metrics.example` to both hosts
files. Prometheus uses those names to reach the agents on port 9100.
Run `flops machines` to check the default SSH destinations, `root@web1`
and `root@web2`. If those names need a domain, you can
[set a common suffix](../reference/inventory.md#adding-fields-to-machines).

To leave a machine out of a role that selects by tag, add it to `exclude`:

```nix
{
	instances.monitoring.roles.agent.exclude = [ "web2" ];
}
```

## Set settings for a role and for one machine

Settings in `roles.<role>.settings` apply to every machine in the role.
Settings in `roles.<role>.machines.<machine>.settings` apply to one machine
and override the role's value for each option they set:

```nix
{
	instances.monitoring.roles.server = {
		settings.retention = "30d";
		machines.web1.settings.retention = "90d";
	};
}
```

A machine that sets one key of an attribute set option replaces the role's
whole value for that option. The role's other keys of that option do not
reach the machine. Restate them in the machine's settings when you need them.

## Check what the service does

Evaluate an option that the service sets on a machine:

```console
$ nix eval .#nixosConfigurations.web1.config.services.prometheus.retentionTime
"90d"
```

Evaluation fails when the inventory declaration breaks the service. For example,
a tag that the inventory does not declare:

```console
$ nix eval .#flops.data
error:
       … while evaluating the attribute 'flops.data'

       error: flops: service instance monitoring: role agent selects undeclared tag nixsos
```

A violated constraint fails the same way:

```console
$ nix eval .#flops.data
error:
       … while evaluating the attribute 'flops.data'

       error: flops: service instance monitoring: role server has 2 machines, but service monitoring allows at most 1
```

Every machine configuration fails with the same error, so a build of any
machine stops before it deploys a broken service.
