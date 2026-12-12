test:
{ lib, ... }:
let
  record = import ./record.nix;
  proxy = {
    _class = "flops.service";
    manifest.name = "proxy";
    interfaces.site.type.options.upstream = lib.mkOption {
      type = lib.types.str;
      default = "gray";
    };
    roles.edge.perInstance = record "edge";
  };
  nested = proxy // {
    interfaces.site.type.options = {
      upstream = lib.mkOption { type = lib.types.str; };
      labels = lib.mkOption {
        type = lib.types.submodule { options.env = lib.mkOption { type = lib.types.str; }; };
        default.env = "none";
      };
      items = lib.mkOption {
        type = lib.types.listOf (
          lib.types.submodule { options.env = lib.mkOption { type = lib.types.str; }; }
        );
        default = [ ];
      };
    };
  };
  packaged = proxy // {
    interfaces.site.type.options = {
      upstream = lib.mkOption { type = lib.types.str; };
      package = lib.mkOption { type = lib.types.package; };
    };
  };
  deepPackage =
    derivation {
      name = "site";
      system = "x86_64-linux";
      builder = "/bin/sh";
    }
    // {
      passthru = lib.foldl (inner: _: { inherit inner; }) { } (lib.range 1 20000);
    };
  one.east = {
    service = proxy;
    roles.edge.machines.web1 = { };
  };
  two = one // {
    west = one.east;
  };
  mixed = one // {
    north = {
      service = {
        _class = "flops.service";
        manifest.name = "store";
        interfaces.port.type.options.port = lib.mkOption { type = lib.types.port; };
        roles.store.perInstance = record "store";
      };
      roles.store.machines.web1 = { };
    };
  };

  sender = {
    _class = "flops.service";
    manifest.name = "app";
    roles.viewer.perInstance = record "viewer";
    roles.server = {
      interface.options = {
        interface = lib.mkOption {
          type = lib.types.str;
          default = "site";
        };
        value = lib.mkOption { type = lib.types.raw; };
        to = lib.mkOption {
          type = lib.types.nullOr lib.types.str;
          default = null;
        };
      };
      exports =
        {
          instanceName,
          roleName,
          machine,
          roles,
          settings,
        }:
        {
          ${settings.interface}.${instanceName} = {
            inherit (settings) value;
          }
          // lib.optionalAttrs (settings.to != null) { inherit (settings) to; };
          local = {
            inherit instanceName roleName;
            inherit (machine) name;
            peers = lib.mapAttrs (_: peer: peer.settings.value) roles.server.machines;
          };
        };
      perInstance = record "server";
    };
  };
  site = to: {
    service = sender;
    roles.server.settings.value.upstream = "blue";
    roles.server.machines.alpha.settings = { inherit to; };
  };
  web = site null;
  second = to: {
    inherit to;
    value.upstream = "green";
  };
  duplicate =
    first: last:
    lib.recursiveUpdate (site first) {
      roles.server.machines.beta.settings = second last;
    };
  cases = {
    empty.web = {
      service = ./probe.nix;
      roles.server.machines.web1 = { };
    };
    unknown = { inherit web; };
    implicit = one // {
      inherit web;
    };
    explicit = one // {
      web = site "east";
    };
    ambiguous = two // {
      inherit web;
    };
    selected = two // {
      web = site "west";
    };
    missing = one // {
      web = site "missing";
    };
    wrongInterface = mixed // {
      web = site "north";
    };
    conflict = one // {
      west.service = proxy // {
        manifest.name = "mirror";
      };
    };
    missingType.east.service = proxy // {
      interfaces.site = { };
    };
    reserved.east.service = proxy // {
      interfaces.local.type = { };
    };
    override = one // {
      web = lib.recursiveUpdate web {
        roles.server.machines.alpha.settings.value = {
          upstream = "blue";
          _module.freeformType = lib.types.attrsOf lib.types.str;
          extra = "green";
        };
      };
    };
    overrideNested = one // {
      east = one.east // {
        service = nested;
      };
      web = lib.recursiveUpdate web {
        roles.server.machines.alpha.settings.value = {
          upstream = "blue";
          labels = {
            env = "p";
            _module.freeformType = lib.types.attrsOf lib.types.raw;
            smuggled = 42;
          };
        };
      };
    };
    overrideInList = one // {
      east = one.east // {
        service = nested;
      };
      web = lib.recursiveUpdate web {
        roles.server.machines.alpha.settings.value = {
          upstream = "blue";
          items = [
            {
              env = "p";
              _module.freeformType = lib.types.attrsOf lib.types.raw;
              smuggled = 42;
            }
          ];
        };
      };
    };
    package = one // {
      east = one.east // {
        service = packaged;
      };
      web = lib.recursiveUpdate web {
        roles.server.machines.alpha.settings.value = {
          upstream = "blue";
          package = deepPackage;
        };
      };
    };
    missingValue = one // {
      web = lib.recursiveUpdate web {
        service.roles.server.exports = _: { site.web = { }; };
      };
    };
    defaults = one // {
      web = lib.recursiveUpdate web { roles.server.machines.alpha.settings.value = { }; };
    };
    sameTarget = one // {
      web = duplicate null null;
    };
    differentTargets = two // {
      web = duplicate "east" "west";
    };
    wrongType = one // {
      web = lib.recursiveUpdate web { roles.server.machines.alpha.settings.value.port = 42; };
    };
    wrongField = one // {
      web = lib.recursiveUpdate web { roles.server.machines.alpha.settings.value.upstream = 42; };
    };
    differentInterfaces = mixed // {
      web = lib.recursiveUpdate web {
        roles.server.machines.beta.settings = {
          interface = "port";
          value.port = 8000;
        };
      };
    };
    differentKeys = two // {
      web = lib.recursiveUpdate (site "east") { roles.viewer.machines.web1 = { }; };
      api = {
        service = sender;
        roles.server.machines.beta.settings = second "west";
        roles.viewer.machines.web1 = { };
      };
    };
    lazy = one // {
      web = lib.recursiveUpdate web {
        service.roles.server.perInstance = _: throw "server perInstance forced";
      };
    };
    returned = one // {
      inherit web;
      east = lib.recursiveUpdate one.east {
        service.roles.edge.perInstance = _: { senderModules.alpha = { }; };
      };
    };
  };
in
{
  machines.alpha.system = "x86_64-linux";
  machines.beta.system = "x86_64-linux";
  machines.web1.modules = [
    ({ inventory, ... }: {
      options.seen = lib.mkOption { type = lib.types.raw; };
      config.seen = inventory;
    })
  ];
  instances = cases.${test};
}
