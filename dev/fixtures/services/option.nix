{ lib, ... }:
{
  options.probe = lib.mkOption {
    type = lib.types.attrsOf (lib.types.attrsOf lib.types.raw);
    default = { };
  };
}
