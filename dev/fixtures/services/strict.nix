let
  record = import ./record.nix;
in
{
  _class = "flops.service";
  manifest.name = "strict";
  roles.server.perInstance = args: builtins.deepSeq args (record "server" args);
  roles.agent = {
    interface =
      { lib, ... }:
      {
        options.answer = lib.mkOption {
          type = lib.types.int;
          default = 0;
        };
      };
    perInstance = _: throw "agent perInstance forced";
  };
}
