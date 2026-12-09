{ lib, ... }:
let
  inherit (lib) types mkOption;

  limit = mkOption {
    type = types.nullOr types.ints.unsigned;
    default = null;
  };
in
{
  options = {
    manifest = {
      name = mkOption {
        type = types.str;
        description = "The service name.";
      };
      description = mkOption {
        type = types.str;
        default = "";
        description = "One line.";
      };
      constraints = {
        maxInstances = limit // {
          description = "The largest number of instances of this service in one fleet.";
        };
        roles = mkOption {
          default = { };
          description = "Limits on the number of machines in each role.";
          type = types.attrsOf (
            types.submodule {
              options = {
                min = mkOption {
                  type = types.ints.unsigned;
                  default = 0;
                  description = "The smallest number of machines in the role.";
                };
                max = limit // {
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
              description = "Called once for each machine in the role, in each instance.";
            };
          };
        }
      );
    };
  };
}
