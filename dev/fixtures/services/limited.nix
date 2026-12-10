{
  _class = "flops.service";
  manifest = {
    name = "limited";
    constraints.maxInstances = 1;
    constraints.roles.server = {
      min = 1;
      max = 1;
    };
  };
  roles.server = { };
  roles.agent = { };
}
