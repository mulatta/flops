let
  record = import ./record.nix;
in
{
  _class = "flops.service";
  manifest.name = "probe";
  roles.server.perInstance = record "server";
  roles.agent.perInstance = record "agent";
  roles.viewer.perInstance = args: { inherit (record "viewer" args) nixosModule; };
}
