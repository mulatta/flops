# Service module

Status: implemented, except the attributes under [Planned](#planned).

A service module describes a service that spans machines. Set
[`instances.<name>.service`](inventory.md#service-instances) in the inventory
to this module. The instance's roles select the machines that run the service.
A service module has `_class = "flops.service"`.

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
| `_class` | `"flops.service"` | Required. Evaluation fails when a service module has no `_class` or another class. To read `_class` from a service module that is a function, flops calls the function with the arguments that the module system passes to a module: `lib`, `config`, `options`, and the module system's own arguments. flops evaluates a service module without `specialArgs`, so a service module cannot take `pkgs`, `inputs`, or `self`. Take them in `nixosModule` or `darwinModule`, which the machine's configuration evaluates. |
| `manifest` | attribute set | See [Manifest](#manifest) |
| `roles.<role>` | attribute set | See [Roles](#roles). Evaluation fails when a service has no role. |

## Manifest

| Attribute | Type | Default | Meaning |
|---|---|---|---|
| `name` | string | required | The service name |
| `description` | string | `""` | One line |
| `constraints.maxInstances` | null or non-negative integer | `null` | The largest number of instances of this service in one inventory. flops counts the instances whose service has the same `manifest.name`, and the smallest `maxInstances` among them applies. |
| `constraints.roles.<role>.min` | non-negative integer | `0` | The smallest number of machines in the role |
| `constraints.roles.<role>.max` | null or non-negative integer | `null` | The largest number of machines in the role |

A violated constraint fails evaluation of `flops.data` and of every machine
configuration. Role membership comes from the inventory declaration alone, so the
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
| `instanceName` | The instance name in the inventory |
| `machine` | `{ name, class, tags }` of the machine that this call is for |
| `settings` | The merged settings of this machine in this role. The merge order is in [Service instances](inventory.md#service-instances). |
| `roles.<role>.machines.<machine>` | `{ class, tags, settings }` of every machine in every role of this instance. Every role of the service module is present. A role that the instance leaves empty has `machines = { }`. |

`tags` lists the declared tags that the machine lists, without built-in tags,
as in [`flops.data`](inventory.md#flopsdata). Call `perInstance` with an attribute
set pattern that ends in `...`, so that a later argument does not break the
service.

Every argument comes from the inventory declaration. No argument reads a machine
configuration.

### `perInstance` result

| Attribute | Type | Meaning |
|---|---|---|
| `nixosModule` | module | Added to the machine's configuration when the machine's class is `nixos` |
| `darwinModule` | module | Added to the machine's configuration when the machine's class is `darwin` |

A machine whose class has no module in the result gets nothing from this call.
Any other attribute in the result fails evaluation.

## Planned

These attributes are not part of v0.

| Attribute | Meaning |
|---|---|
| `roles.<role>.exports` | Typed values that a machine in the role publishes to the other roles |
| `roles.<role>.checks` | Checks that compare the role's intent with the finished configurations, for example that the server scrapes every agent |
| `roles.<role>.deployAfter` | Roles whose machines deploy before this role's machines |
