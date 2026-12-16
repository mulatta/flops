{
  config,
  options,
  lib,
  ...
}:
let
  inherit (config.networking) firewall nftables;

  services = lib.mapAttrs' (name: lib.nameValuePair "${name}.service") config.systemd.services;

  enabled = lib.filterAttrs (_: unit: unit.enable);

  strings = map builtins.unsafeDiscardStringContext;

  ranges = map (range: {
    inherit (range) from to;
  });

  ports = settings: {
    tcp = settings.allowedTCPPorts;
    udp = settings.allowedUDPPorts;
    tcpRanges = ranges settings.allowedTCPPortRanges;
    udpRanges = ranges settings.allowedUDPPortRanges;
  };

  fromNixpkgs =
    module: definition: lib.hasSuffix "/nixos/modules/services/networking/${module}" definition.file;

  stateDirectories =
    service:
    map (dir: "/var/lib/${lib.head (lib.splitString ":" dir)}") (
      lib.filter (dir: dir != "") (
        lib.concatMap (lib.splitString " ") (lib.toList (service.serviceConfig.StateDirectory or [ ]))
      )
    );
in
{
  flops.model = {
    class = "nixos";

    inherit (config.system) stateVersion;

    units = lib.mapAttrs (name: unit: {
      textHash = builtins.hashString "sha256" unit.text;
      restartIfChanged = services.${name}.restartIfChanged or null;
      reloadIfChanged = services.${name}.reloadIfChanged or null;
      stopIfChanged = services.${name}.stopIfChanged or null;
      wantedBy = strings (lib.unique unit.wantedBy);
    }) (enabled config.systemd.units);

    firewall = ports firewall // {
      inherit (firewall) enable;
      interfaces = lib.mapAttrs (_: ports) firewall.interfaces;
      trustedInterfaces = strings firewall.trustedInterfaces;
      unmodeled = lib.attrNames (
        lib.filterAttrs (_: lib.id) (
          {
            "networking.firewall.extraCommands" = lib.any (
              definition:
              definition.value != ""
              # nixpkgs' nat-iptables.nix adds a script that only flushes its chains, even with NAT off.
              && !(fromNixpkgs "nat-iptables.nix" definition && !config.networking.nat.enable)
            ) options.networking.firewall.extraCommands.definitionsWithLocations;
            "networking.firewall.extraInputRules" = firewall.extraInputRules != "";
            "networking.firewall.extraForwardRules" = firewall.extraForwardRules != "";
            "networking.nftables.ruleset" = nftables.ruleset != "";
            "networking.nftables.rulesetFile" = nftables.rulesetFile != null;
          }
          // lib.mapAttrs' (
            name: table:
            lib.nameValuePair "networking.nftables.tables.${name}" (
              table.enable
              &&
                lib.any (definition: definition.value != "" && !fromNixpkgs "firewall-nftables.nix" definition)
                  options.networking.nftables.tables.valueMeta.attrs.${name}.configuration.options.content.definitionsWithLocations
            )
          ) nftables.tables
        )
      );
    };

    vhosts = lib.optionals config.services.nginx.enable (
      strings (
        lib.unique (
          lib.concatLists (
            lib.mapAttrsToList (
              name: vhost:
              [ (if vhost.serverName == null then name else vhost.serverName) ] ++ vhost.serverAliases
            ) config.services.nginx.virtualHosts
          )
        )
      )
    );

    stateDirs = strings (
      lib.unique (
        lib.concatMap stateDirectories (lib.attrValues (enabled config.systemd.services))
        ++ lib.filter (lib.hasPrefix "/var/lib/") (
          lib.concatMap lib.attrNames (lib.attrValues config.systemd.tmpfiles.settings)
        )
      )
    );
  };
}
