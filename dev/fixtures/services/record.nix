role: args: {
  nixosModule = {
    imports = [ ./option.nix ];
    probe.${args.instanceName}.${role} = args // {
      via = "nixosModule";
    };
  };
  darwinModule = {
    imports = [ ./option.nix ];
    probe.${args.instanceName}.${role} = args // {
      via = "darwinModule";
    };
  };
}
