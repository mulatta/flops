{ lib, ... }:
let
  inherit (lib) types mkOption;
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
