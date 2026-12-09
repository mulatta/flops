{ lib, ... }:
let
  inherit (lib) mkOption types;
  record = import ./record.nix;
  labels = mkOption {
    type = types.attrsOf types.str;
    default = { };
  };
in
{
  _class = "flops.service";
  manifest.name = "settings";
  roles.replace = {
    interface.options = {
      inherit labels;
      targets = mkOption {
        type = types.listOf types.str;
        default = [ ];
      };
    };
    perInstance = record "replace";
  };
  roles.keep = {
    interface.options = {
      inherit labels;
      port = mkOption { type = types.port; };
    };
    perInstance = record "keep";
  };
}
