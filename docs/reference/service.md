# Service module

Status: design. Nothing described here is implemented yet.

A service module describes a service that spans machines. A
[service instance](fleet.md#service-instances) in the fleet applies it to
machines through roles. A service module has `_class = "flops.service"`.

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

## Top level

| Attribute | Type | Meaning |
|---|---|---|
| `_class` | `"flops.service"` | Required. flops rejects a service module without it. The module system also rejects the module where another class is expected. flops cannot see inside a service module that is a function until it calls the function. |
| `manifest` | attribute set | See [Manifest](#manifest) |
| `roles.<role>` | attribute set | See [Roles](#roles). A service has at least one role. |

## Manifest

| Attribute | Type | Default | Meaning |
|---|---|---|---|
| `name` | string | required | The service name |
| `description` | string | `""` | One line |
| `constraints.maxInstances` | null or integer | `null` | The largest number of instances of this service in one fleet |
| `constraints.roles.<role>.min` | integer | `0` | The smallest number of machines in the role |
| `constraints.roles.<role>.max` | null or integer | `null` | The largest number of machines in the role |

A violated constraint fails evaluation of `flops.data` and of every machine
configuration. Role membership comes from the fleet declaration alone, so the
check needs no configuration.

## Roles

| Attribute | Type | Default | Meaning |
|---|---|---|---|
| `description` | string | `""` | One line |
| `interface` | module | `{ }` | Declares the options of the role's settings, with their defaults |
| `perInstance` | function | returns `{ }` | Called once for each machine in the role, in each instance |

### `perInstance` arguments

| Argument | Content |
|---|---|
| `instanceName` | The instance name in the fleet |
| `machine` | `{ name, class, tags }` of the machine that this call is for |
| `settings` | The merged settings of this machine in this role. The merge order is in [Service instances](fleet.md#service-instances). |
| `roles.<role>.machines.<machine>` | `{ class, tags, settings }` of every machine in every role of this instance |

Every argument comes from the fleet declaration. No argument reads a machine
configuration.

### `perInstance` result

| Attribute | Type | Meaning |
|---|---|---|
| `nixosModule` | module | Added to the machine's configuration when the machine's class is `nixos` |
| `darwinModule` | module | Added to the machine's configuration when the machine's class is `darwin` |

A machine whose class has no module in the result gets nothing from this call.

## Planned

These attributes are not part of v0.

| Attribute | Meaning |
|---|---|
| `roles.<role>.exports` | Typed values that a machine in the role publishes to the other roles |
| `roles.<role>.checks` | Checks that compare the role's intent with the finished configurations, for example that the server scrapes every agent |
| `roles.<role>.deployAfter` | Roles whose machines deploy before this role's machines |
