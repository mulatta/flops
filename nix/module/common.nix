{ config, lib, ... }:
let
  cfg = config.flops;

  lock =
    if builtins.pathExists "${cfg.flake}/flake.lock" then
      lib.importJSON "${cfg.flake}/flake.lock"
    else
      throw "flops.inputs.enable: ${cfg.flake} has no flake.lock. Commit flake.lock or set flops.inputs.enable = false.";

  resolve =
    ref:
    if builtins.isList ref then
      lib.foldl' (node: name: resolve lock.nodes.${node}.inputs.${name}) lock.root ref
    else
      ref;

  locked =
    node:
    {
      inherit (node.locked) type;
      rev = node.locked.rev or null;
      narHash = node.locked.narHash or null;
      lastModified = node.locked.lastModified or null;
    }
    // lib.optionalAttrs (node ? parent) { inherit (node.locked) path; };

  inputs = lib.mapAttrs (_: node: locked lock.nodes.${node}) (
    lib.filterAttrs (_: node: node != lock.root) (
      lib.mapAttrs (_: resolve) lock.nodes.${lock.root}.inputs
    )
  );

  flake = lib.mkOptionType {
    name = "flake";
    description = "flake";
    merge =
      loc: defs:
      if lib.length defs == 1 then
        (lib.head defs).value
      else
        throw "${lib.showOption loc} is defined more than once, in ${lib.showFiles (lib.getFiles defs)}. Define it once.";
  };

  range = lib.types.submodule {
    options = {
      from = lib.mkOption {
        type = lib.types.port;
        description = "The first port.";
      };
      to = lib.mkOption {
        type = lib.types.port;
        description = "The last port.";
      };
    };
  };

  ports = {
    tcp = lib.mkOption {
      type = lib.types.listOf lib.types.port;
      default = [ ];
      description = "`allowedTCPPorts`.";
    };
    udp = lib.mkOption {
      type = lib.types.listOf lib.types.port;
      default = [ ];
      description = "`allowedUDPPorts`.";
    };
    tcpRanges = lib.mkOption {
      type = lib.types.listOf range;
      default = [ ];
      description = "`allowedTCPPortRanges`.";
    };
    udpRanges = lib.mkOption {
      type = lib.types.listOf range;
      default = [ ];
      description = "`allowedUDPPortRanges`.";
    };
  };
in
{
  options.flops = {
    flake = lib.mkOption {
      type = lib.types.nullOr flake;
      default = null;
      description = "The flake that builds this system. While it is `null`, the module changes nothing.";
    };
    source.enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Link the source of `flops.flake` at `$out/flops/source` in the system. The whole source then reaches every machine's store.";
    };
    revision = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]+(-dirty)?");
      default = if cfg.flake == null then null else cfg.flake.rev or cfg.flake.dirtyRev or null;
      defaultText = lib.literalExpression "config.flops.flake.rev or config.flops.flake.dirtyRev or null";
      description = "The commit that the system is built from, written to `$out/flops/revision`. An inventory sets it for the machines it declares. While it is `null`, the file is absent.";
    };
    inputs.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Write `$out/flops/inputs.json` from the `flake.lock` of `flops.flake`.";
    };
    state = lib.mkOption {
      type = lib.types.attrsOf (
        lib.types.submodule {
          options.folders = lib.mkOption {
            type = lib.types.listOf (lib.types.strMatching "/.*");
            default = [ ];
            example = [ "/var/backup/postgresql" ];
            description = "Absolute paths that hold data the machine cannot rebuild.";
          };
        }
      );
      default = { };
      description = "Groups of state, usually named after the service that owns them. A backup or persistence module reads them. flops adds nothing to the system.";
    };
    model = lib.mkOption {
      readOnly = true;
      description = "The model of this system that the CLI compares, written to `$out/flops/model.json`. Every string in it is free of store path context.";
      type = lib.types.submodule {
        options = {
          class = lib.mkOption {
            type = lib.types.enum [
              "nixos"
              "darwin"
            ];
            description = "The platform.";
          };
          stateVersion = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            description = "`system.stateVersion` on NixOS. `null` on nix-darwin.";
          };
          units = lib.mkOption {
            type = lib.types.attrsOf (
              lib.types.submodule {
                options =
                  lib.genAttrs [ "restartIfChanged" "reloadIfChanged" "stopIfChanged" ] (
                    name:
                    lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      description = "`systemd.services.<name>.${name}`, or `null` for a unit that `systemd.services` does not declare.";
                    }
                  )
                  // {
                    textHash = lib.mkOption {
                      type = lib.types.str;
                      description = "The SHA-256 of the unit's text.";
                    };
                    wantedBy = lib.mkOption {
                      type = lib.types.listOf lib.types.str;
                      description = "The units that want this unit.";
                    };
                  };
              }
            );
            default = { };
            description = "The enabled units of `systemd.units`.";
          };
          firewall = lib.mkOption {
            type = lib.types.submodule {
              options = ports // {
                enable = lib.mkOption {
                  type = lib.types.bool;
                  default = false;
                  description = "`networking.firewall.enable`.";
                };
                interfaces = lib.mkOption {
                  type = lib.types.attrsOf (lib.types.submodule { options = ports; });
                  default = { };
                  description = "The ports of `networking.firewall.interfaces`.";
                };
                trustedInterfaces = lib.mkOption {
                  type = lib.types.listOf lib.types.str;
                  default = [ ];
                  description = "`networking.firewall.trustedInterfaces`. Every port is open on these interfaces.";
                };
                unmodeled = lib.mkOption {
                  type = lib.types.listOf lib.types.str;
                  default = [ ];
                  description = "The raw rule options that are not empty. A port they open is not in the lists.";
                };
              };
            };
            default = { };
            description = "The ports that `networking.firewall` opens.";
          };
          vhosts = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = "The nginx virtual host names and aliases.";
          };
          stateDirs = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = "The state directories under `/var/lib`.";
          };
        };
      };
    };
  };

  config = lib.mkIf (cfg.flake != null) {
    system.systemBuilderCommands = lib.mkMerge [
      ''
        mkdir -p $out/flops
        printf '%s' ${lib.escapeShellArg (builtins.toJSON cfg.model)} > $out/flops/model.json
      ''
      (lib.mkIf cfg.source.enable "mkdir -p $out/flops && ln -s ${cfg.flake} $out/flops/source")
      (lib.mkIf (
        cfg.revision != null
      ) "mkdir -p $out/flops && printf '%s\\n' ${lib.escapeShellArg cfg.revision} > $out/flops/revision")
      (lib.mkIf cfg.inputs.enable ''
        mkdir -p $out/flops
        printf '%s\n' ${
          lib.escapeShellArg (
            builtins.toJSON {
              version = 1;
              inherit inputs;
            }
          )
        } > $out/flops/inputs.json
      '')
    ];
  };
}
