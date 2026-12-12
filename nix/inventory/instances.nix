{ lib }:
{ inventory, tags }:
let
  classOf =
    module: args:
    let
      value = if builtins.isPath module || builtins.isString module then import module else module;
      attrs = if lib.isFunction value then value args else value;
    in
    attrs._class or null;

  unselected = {
    machines = { };
    tags = [ ];
    exclude = [ ];
  };

  instances = lib.mapAttrs (
    instanceName: instance:
    let
      prefix = [
        "instances"
        instanceName
        "service"
      ];
      evaluation = lib.evalModules {
        class = "flops.service";
        inherit prefix;
        modules = [
          ./service.nix
          instance.service
        ];
      };
      service = evaluation.config;

      settingsOf =
        roleName: role: machineName:
        removeAttrs
          (lib.evalModules {
            prefix = [
              "instances"
              instanceName
              "roles"
              roleName
              "machines"
              machineName
              "settings"
            ];
            modules = [
              service.roles.${roleName}.interface
              {
                _file = "instances.${instanceName}.roles.${roleName}.settings";
                config = lib.mapAttrs (_: lib.mkDefault) role.settings;
              }
              {
                _file = "instances.${instanceName}.roles.${roleName}.machines.${machineName}.settings";
                config = role.machines.${machineName}.settings or { };
              }
            ];
          }).config
          [ "_module" ];

      members = lib.mapAttrs (
        roleName: _:
        let
          role = instance.roles.${roleName} or unselected;
          selected =
            lib.attrNames role.machines ++ lib.concatMap (tag: tags.${tag}.machines or [ ]) role.tags;
        in
        {
          machines =
            lib.mapAttrs
              (machineName: _: {
                settings = settingsOf roleName role machineName;
              })
              (
                lib.filterAttrs (name: _: lib.elem name selected && !lib.elem name role.exclude) inventory.machines
              );
        }
      ) service.roles;

      exports = lib.mapAttrs (
        roleName: _:
        let
          publish = service.roles.${roleName}.exports;
        in
        if publish == null then
          { }
        else
          lib.mapAttrs (
            name: member:
            publish {
              inherit instanceName roleName;
              machine = { inherit name; };
              inherit (member) settings;
              roles = members;
            }
          ) members.${roleName}.machines
      ) instance.roles;

      problem = "flops: service instance ${instanceName}:";

      class = classOf instance.service (
        evaluation._module.args
        // {
          inherit lib;
          inherit (evaluation) config options;
          specialArgs = { };
          _class = "flops.service";
          _prefix = prefix;
        }
      );

      roleErrors = lib.concatLists (
        lib.mapAttrsToList (
          roleName: role:
          if !(service.roles ? ${roleName}) then
            [ "${problem} role ${roleName} is not a role of service ${service.manifest.name}" ]
          else
            map (machine: "${problem} role ${roleName} names undeclared machine ${machine}") (
              lib.filter (machine: !(inventory.machines ? ${machine})) (
                lib.attrNames role.machines ++ role.exclude
              )
            )
            ++ map (tag: "${problem} role ${roleName} selects undeclared tag ${tag}") (
              lib.filter (tag: !(tags ? ${tag})) role.tags
            )
        ) instance.roles
      );

      constraintErrors = lib.concatLists (
        lib.mapAttrsToList (
          roleName: limits:
          let
            count = lib.length (lib.attrNames members.${roleName}.machines or { });
            found = "${problem} role ${roleName} has ${toString count} machines, but service ${service.manifest.name}";
          in
          lib.optional (count < limits.min) "${found} needs at least ${toString limits.min}"
          ++ lib.optional (
            limits.max != null && count > limits.max
          ) "${found} allows at most ${toString limits.max}"
        ) service.manifest.constraints.roles
      );
    in
    {
      inherit service exports;
      roles = lib.mapAttrs (roleName: role: {
        machines = lib.mapAttrs (
          name: member:
          member
          // {
            inherit (inventory.machines.${name}) class tags;
            exports.local = exports.${roleName}.${name}.local or { };
          }
        ) role.machines;
      }) members;
      errors =
        if class == null then
          [ ''${problem} the service module does not declare _class = "flops.service"'' ]
        else if class != "flops.service" then
          [ ''${problem} the service module has _class = "${class}", not "flops.service"'' ]
        else if service.roles == { } then
          [ "${problem} service ${service.manifest.name} declares no role" ]
        else if roleErrors != [ ] then
          roleErrors
        else
          constraintErrors;
    }
  ) inventory.instances;

  instanceErrors = lib.concatLists (lib.mapAttrsToList (_: instance: instance.errors) instances);

  countErrors = lib.concatLists (
    lib.mapAttrsToList
      (
        name: group:
        let
          limits = lib.filter (limit: limit != null) (
            map (service: service.manifest.constraints.maxInstances) group
          );
          limit = lib.foldl' lib.min (lib.head limits) limits;
          count = lib.length group;
        in
        lib.optional (
          limits != [ ] && count > limit
        ) "flops: service ${name} has ${toString count} instances, but allows at most ${toString limit}"
      )
      (
        lib.groupBy (service: service.manifest.name) (
          lib.mapAttrsToList (_: instance: instance.service) instances
        )
      )
  );

  errors = if instanceErrors != [ ] then instanceErrors else countErrors;

  collection = import ./interfaces.nix { inherit lib; } instances;

  check = if errors == [ ] then collection.check else throw (lib.concatStringsSep "\n" errors);

  moduleOption = {
    nixos = "nixosModule";
    darwin = "darwinModule";
  };
in
{
  inherit check;

  modules =
    name: machine:
    builtins.seq check (
      lib.concatLists (
        lib.mapAttrsToList (
          instanceName: instance:
          lib.concatLists (
            lib.mapAttrsToList (
              roleName: role:
              lib.optional (role.machines ? ${name}) (
                lib.setDefaultModuleLocation "flops: instances.${instanceName}.roles.${roleName}"
                  (instance.service.roles.${roleName}.perInstance {
                    inherit instanceName;
                    machine = {
                      inherit name;
                      inherit (machine) class tags;
                    };
                    inherit (role.machines.${name}) settings;
                    inherit (instance) roles;
                    interfaces = collection.received.${instanceName};
                  }).${moduleOption.${machine.class}}
              )
            ) instance.roles
          )
        ) instances
      )
    );
}
