{ lib, ... }:
let
  inherit (lib) types mkOption;

  hasModule =
    value:
    if lib.isDerivation value then
      false
    else if builtins.isAttrs value then
      value ? _module || lib.any hasModule (lib.attrValues value)
    else if builtins.isList value then
      lib.any hasModule value
    else
      false;

  export = types.submodule {
    options = {
      value = mkOption {
        type = types.raw;
        apply =
          value:
          if !builtins.isAttrs value then
            throw "flops: an exported value must be an attribute set"
          else if hasModule value then
            throw "flops: an exported value must not contain _module"
          else
            value;
        description = "The value to check against the receiving service's interface.";
      };
      to = mkOption {
        type = types.nullOr types.str;
        default = null;
        description = "The receiving instance. Omit it when only one instance declares the interface.";
      };
    };
  };
in
{
  options = {
    manifest = {
      name = mkOption {
        type = types.str;
        example = "monitoring";
        description = "The service name.";
      };
      description = mkOption {
        type = types.str;
        default = "";
        example = "Collect metrics from every agent on one server.";
        description = "One line.";
      };
      constraints = {
        maxInstances = mkOption {
          type = types.nullOr types.ints.unsigned;
          default = null;
          example = 1;
          description = "The largest number of instances of this service in one inventory.";
        };
        roles = mkOption {
          default = { };
          example.server = {
            min = 1;
            max = 1;
          };
          description = "Limits on the number of machines in each role.";
          type = types.attrsOf (
            types.submodule {
              options = {
                min = mkOption {
                  type = types.ints.unsigned;
                  default = 0;
                  example = 1;
                  description = "The smallest number of machines in the role.";
                };
                max = mkOption {
                  type = types.nullOr types.ints.unsigned;
                  default = null;
                  example = 1;
                  description = "The largest number of machines in the role.";
                };
              };
            }
          );
        };
      };
    };

    interfaces = mkOption {
      default = { };
      description = "The interfaces that this service receives, keyed by interface name.";
      type = types.attrsOf (
        types.submodule {
          options = {
            description = mkOption {
              type = types.str;
              default = "";
              description = "One line.";
            };
            type = mkOption {
              type = types.deferredModule;
              description = "Declares the options of one received value.";
            };
          };
        }
      );
    };

    roles = mkOption {
      description = "The roles of the service.";
      type = types.attrsOf (
        types.submodule {
          options = {
            description = mkOption {
              type = types.str;
              default = "";
              description = "One line.";
            };
            interface = mkOption {
              type = types.deferredModule;
              default = { };
              example = lib.literalExpression ''
                { lib, ... }:
                {
                  options.retention = lib.mkOption {
                    type = lib.types.str;
                    default = "30d";
                  };
                }
              '';
              description = "Declares the options of the role's settings, with their defaults.";
            };
            exports = mkOption {
              type = types.nullOr (
                types.functionTo (
                  types.submodule {
                    freeformType = types.attrsOf (types.attrsOf export);
                    options.local = mkOption {
                      type = types.attrsOf types.raw;
                      default = { };
                      description = "Values shared with roles in this instance only.";
                    };
                  }
                )
              );
              default = null;
              description = "Values this role publishes by interface and key, before any machine is evaluated.";
            };
            perInstance = mkOption {
              type = types.functionTo (
                types.submodule {
                  options = {
                    nixosModule = mkOption {
                      type = types.deferredModule;
                      default = { };
                      description = "Added to the machine's configuration when the machine's class is nixos.";
                    };
                    darwinModule = mkOption {
                      type = types.deferredModule;
                      default = { };
                      description = "Added to the machine's configuration when the machine's class is darwin.";
                    };
                  };
                }
              );
              default = _: { };
              example = lib.literalExpression ''
                { roles, ... }:
                {
                  nixosModule = import ./agent.nix { servers = builtins.attrNames roles.server.machines; };
                }
              '';
              description = "Called once for each machine in the role, in each instance.";
            };
          };
        }
      );
    };
  };
}
