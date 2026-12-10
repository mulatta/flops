{ extendModules, ... }:
{
  _class = "flops.service";
  manifest.name = builtins.seq extendModules "arguments";
  roles.server = { };
}
