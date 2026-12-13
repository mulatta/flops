{
  lib,
  inputs,
  ...
}:
let
  inherit (lib) types mkOption;
in
{
  options = {
    assertions = mkOption {
      default = [ ];
      description = "Named rules that the inventory must satisfy.";
      type = types.listOf (
        types.submodule {
          options = {
            name = mkOption {
              type = types.str;
              description = "A name unique across all inventory assertions.";
            };
            assertion = mkOption {
              type = types.bool;
              description = "Whether the inventory satisfies the rule.";
            };
            message = mkOption {
              type = types.str;
              description = "What to report when the rule fails.";
            };
          };
        }
      );
      apply =
        assertions:
        let
          byName = builtins.groupBy (rule: rule.name) assertions;
          duplicates = lib.attrNames (lib.filterAttrs (_: rules: lib.length rules > 1) byName);
        in
        if duplicates == [ ] then
          assertions
        else
          throw "flops: duplicate inventory assertion names: ${lib.concatStringsSep ", " duplicates}";
    };

    tags = mkOption {
      type = types.attrsOf types.str;
      default = { };
      example.server = "Runs services that other machines use.";
      description = "Declared tags, each with a one-line description.";
    };

    machines = mkOption {
      default = { };
      description = "The machines of the inventory, keyed by machine name.";
      type = types.attrsOf (
        types.submodule (
          { name, config, ... }:
          let
            systemClass = if lib.hasSuffix "-darwin" config.system then "darwin" else "nixos";
          in
          {
            options = {
              class = mkOption {
                type = types.enum [
                  "nixos"
                  "darwin"
                ];
                default = systemClass;
                defaultText = lib.literalMD "`darwin` for `*-darwin` systems, `nixos` otherwise";
                apply =
                  class:
                  if class == systemClass then
                    class
                  else
                    throw "flops: machine ${name} has class ${class}, but system ${config.system} requires ${systemClass}";
                description = "The machine class. An explicit value must match `system`.";
              };
              system = mkOption {
                type = types.str;
                example = "x86_64-linux";
                description = "The platform string. flops sets `nixpkgs.hostPlatform` to it with `lib.mkDefault`.";
              };
              targetHost = mkOption {
                type = types.str;
                default = "root@${name}";
                defaultText = lib.literalMD "`root@<name>`";
                example = "root@web1.example";
                description = "SSH destination for this machine, even when it runs the CLI.";
              };
              buildHost = mkOption {
                type = types.str;
                default = config.targetHost;
                defaultText = lib.literalExpression "config.targetHost";
                example = "root@builder.example";
                description = "SSH destination on which to build derivations the target cannot substitute.";
              };
              tags = mkOption {
                type = types.listOf types.str;
                default = [ ];
                description = "Declared tags of this machine.";
              };
              modules = mkOption {
                type = types.listOf types.deferredModule;
                default = [ ];
                description = "The machine's own configuration.";
              };
              external = mkOption {
                type = types.bool;
                default = false;
                description = "The configuration is built outside flops.";
              };
              attrPath = mkOption {
                type = types.listOf types.str;
                default = [
                  {
                    nixos = "nixosConfigurations";
                    darwin = "darwinConfigurations";
                  }
                  .${config.class}
                  name
                ];
                defaultText = lib.literalExpression ''[ "nixosConfigurations" name ] or [ "darwinConfigurations" name ]'';
                description = "Where the CLI finds the configuration in the flake.";
              };
            };
          }
        )
      );
    };

    networks = mkOption {
      default = { };
      description = "Networks keyed by name.";
      type = types.attrsOf (
        types.submodule {
          options = {
            interface = mkOption {
              type = types.nonEmptyStr;
              example = "wg0";
              description = "The interface name that machine modules use for this network.";
            };
            domain = mkOption {
              type = types.str;
              example = "lan.example";
              description = "The domain appended to each member's machine name.";
            };
            hosts = mkOption {
              type = types.bool;
              default = true;
              description = "Add all members to each member's hosts file.";
            };
            members = mkOption {
              default = { };
              description = "Addresses on this network, keyed by machine name.";
              type = types.attrsOf (
                types.submodule {
                  options = {
                    ipv4 = mkOption {
                      type = types.nullOr types.str;
                      default = null;
                      description = "The member's IPv4 address without a prefix length.";
                    };
                    ipv6 = mkOption {
                      type = types.nullOr types.str;
                      default = null;
                      description = "The member's IPv6 address without a prefix length.";
                    };
                  };
                }
              );
            };
          };
        }
      );
    };

    instances = mkOption {
      default = { };
      description = "Service instances, keyed by instance name.";
      type = types.attrsOf (
        types.submodule {
          options = {
            service = mkOption {
              type = types.raw;
              example = lib.literalExpression "./services/monitoring";
              description = "The service module, a path or a module of class `flops.service`.";
            };
            roles = mkOption {
              default = { };
              description = "The machines of each role.";
              type = types.attrsOf (
                types.submodule {
                  options = {
                    machines = mkOption {
                      default = { };
                      description = "Machines in the role, with settings for each.";
                      type = types.attrsOf (
                        types.submodule {
                          options.settings = mkOption {
                            type = types.lazyAttrsOf types.anything;
                            default = { };
                            example.retention = "90d";
                            description = "Settings for this machine.";
                          };
                        }
                      );
                    };
                    tags = mkOption {
                      type = types.listOf types.str;
                      default = [ ];
                      example = [ "nixos" ];
                      description = "Puts every machine with one of these tags in the role.";
                    };
                    exclude = mkOption {
                      type = types.listOf types.str;
                      default = [ ];
                      example = [ "web2" ];
                      description = "Removes these machines from the role.";
                    };
                    settings = mkOption {
                      type = types.lazyAttrsOf types.anything;
                      default = { };
                      example.retention = "30d";
                      description = "Settings for every machine in the role.";
                    };
                  };
                }
              );
            };
          };
        }
      );
    };

    pkgs = mkOption {
      type = types.lazyAttrsOf types.raw;
      default = inputs.nixpkgs.legacyPackages;
      defaultText = lib.literalExpression "inputs.nixpkgs.legacyPackages";
      description = "The package sets that machines built by flops share, keyed by system.";
    };

    nixpkgs = mkOption {
      type = types.raw;
      default = inputs.nixpkgs;
      defaultText = lib.literalExpression "inputs.nixpkgs";
      description = "The flake that provides `lib.nixosSystem`.";
    };

    nix-darwin = mkOption {
      type = types.nullOr types.raw;
      default = inputs.nix-darwin or null;
      defaultText = lib.literalExpression "inputs.nix-darwin or null";
      description = "The flake that provides `lib.darwinSystem`.";
    };

    specialArgs = mkOption {
      type = types.lazyAttrsOf types.raw;
      default = {
        inherit inputs;
        inherit (inputs) self;
      };
      defaultText = lib.literalExpression "{ inherit inputs self; }";
      description = "Passed to every generated configuration. flops replaces `self`, and `inputs.self`, with a copy that has no fetch metadata.";
    };
  };
}
