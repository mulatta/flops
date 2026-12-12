# Write a service

Configure a Prometheus server that scrapes a node exporter on each NixOS
machine. Each agent sends its port to the monitoring service. The server
uses the sender's machine name and port to build its list of targets.
See [Service module](../reference/service.md) for the option definitions.

## Receive targets on the server

1. Create `services/monitoring/default.nix`. Declare the fields of one
   scrape target in `interfaces.scrape-target.type`.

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

     interfaces.scrape-target.type =
       { lib, ... }:
       {
         options.port = lib.mkOption { type = lib.types.port; };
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
         { interfaces, settings, ... }:
         {
           nixosModule = import ./server.nix {
             agents = builtins.attrValues interfaces.scrape-target;
             inherit (settings) retention;
           };
         };
     };
   }
   ```

   `_class = "flops.service"` is required. Without it, evaluation fails.

2. Create `services/monitoring/server.nix`. Use `from.machine` and
   `value.port` from each target.

   ```nix
   { agents, retention }:
   { inventory, ... }:
   let
     inherit (inventory.networks.metrics) domain;
     target = agent: "${agent.from.machine}.${domain}:${toString agent.value.port}";
   in
   {
     services.prometheus = {
       enable = true;
       retentionTime = retention;
       scrapeConfigs = [
         {
           job_name = "node";
           static_configs = [
             { targets = map target agents; }
           ];
         }
       ];
     };
   }
   ```

## Publish a target from each agent

Create `services/agent/default.nix`. Use the same setting for the port
that the agent listens on and the port it publishes. Key each export by
machine name so that two agents send distinct targets.

```nix
{
  _class = "flops.service";
  manifest.name = "agent";

  roles.agent = {
    interface =
      { lib, ... }:
      {
        options.port = lib.mkOption {
          type = lib.types.port;
          default = 9100;
        };
      };
    exports =
      { machine, settings, ... }:
      {
        scrape-target.${machine.name}.value.port = settings.port;
      };
    perInstance =
      { settings, ... }:
      {
        nixosModule =
          { inventory, ... }:
          {
            services.prometheus.exporters.node = {
              enable = true;
              inherit (settings) port;
            };
            networking.firewall.interfaces.${inventory.networks.metrics.interface}.allowedTCPPorts = [
              settings.port
            ];
          };
      };
  };
}
```

Only one instance in this inventory receives `scrape-target`. If you add
another, set `scrape-target.${machine.name}.to = "monitoring";` beside
`value.port` to select the receiver.

To support nix-darwin machines, return `darwinModule` beside `nixosModule`.
A machine whose class has no module in the result gets nothing.

## Declare both instances in the inventory

Declare the [network](../reference/inventory.md#networks) that connects the
server and agents in `flops.nix`. Use the interface and addresses you
configured on the machines. Set each [instance's service](../reference/inventory.md#service-instances)
to the corresponding module.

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
  };

  instances.nodes = {
    service = ./services/agent;
    roles.agent.tags = [ "nixos" ];
    roles.agent.machines.web2.settings.port = 9200;
  };
}
```

`web1` is the server. Every NixOS machine, `web1` included, is an agent.
flops adds `web1.metrics.example` and `web2.metrics.example` to both hosts
files. Prometheus scrapes `web1` on the default port and `web2` on port 9200.
Commit the service and inventory. Run `flops machines` to check the
default SSH destinations at `HEAD`, `root@web1`
and `root@web2`. If those names need a domain, you can
[set a common suffix](../reference/inventory.md#adding-fields-to-machines).

To leave a machine out of a role that selects by tag, add it to `exclude`:

```nix
{
  instances.nodes.roles.agent.exclude = [ "web2" ];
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

With both agents selected, check the targets on the server.

```console
$ nix eval --json .#nixosConfigurations.web1.config.services.prometheus.scrapeConfigs --apply 'jobs: (builtins.head (builtins.head jobs).static_configs).targets'
["web1.metrics.example:9100","web2.metrics.example:9200"]
$ nix eval .#nixosConfigurations.web1.config.services.prometheus.retentionTime
"90d"
```

Evaluation fails when the inventory declaration breaks the service. For example,
a tag that the inventory does not declare:

```console
$ nix eval .#flops.data
error:
       … while evaluating the attribute 'flops.data'

       error: flops: service instance nodes: role agent selects undeclared tag nixsos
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
