{ lib }:
instances:
let
  declarations = lib.mapAttrsToList (
    name: instance:
    lib.mapAttrs (_: declaration: builtins.seq declaration.type name) instance.service.interfaces
  ) instances;

  receivers = lib.zipAttrsWith (
    interface: names:
    let
      services = lib.unique (map (name: instances.${name}.service.manifest.name) names);
    in
    if interface == "local" then
      throw "flops: interface local is reserved for exports within an instance"
    else if lib.length services > 1 then
      throw "flops: interface ${interface} declared by services ${lib.concatStringsSep ", " services}"
    else
      names
  ) declarations;

  concatMapAttrsToList = f: attrs: lib.concatLists (lib.mapAttrsToList f attrs);

  withSource =
    from: exports:
    lib.mapAttrs (_: lib.mapAttrs (_: export: { inherit export from; })) (
      removeAttrs exports [ "local" ]
    );

  published = concatMapAttrsToList (
    instance: source:
    concatMapAttrsToList (
      role: machines: lib.mapAttrsToList (machine: withSource { inherit instance role machine; }) machines
    ) source.exports
  ) instances;

  sourceName =
    {
      instance,
      role,
      machine,
    }:
    "${instance}.${role}.${machine}";

  route =
    interface: key: entries:
    let
      inherit (lib.head entries) export from;
      candidates = receivers.${interface} or [ ];
      name = "${interface}.${key}";
      target =
        if candidates == [ ] then
          throw "flops: ${sourceName from} exports to unknown interface ${interface}"
        else if export.to == null && lib.length candidates > 1 then
          throw "flops: ambiguous receiver for ${name}: ${lib.concatStringsSep ", " candidates}"
        else if export.to == null then
          lib.head candidates
        else if lib.elem export.to candidates then
          export.to
        else
          throw "flops: invalid target ${export.to} for ${name}, expected one of ${lib.concatStringsSep ", " candidates}";
    in
    if lib.length entries > 1 then
      throw "flops: duplicate key ${name} from ${
        lib.concatMapStringsSep ", " (entry: sourceName entry.from) entries
      }"
    else
      {
        inherit target from;
        value =
          (lib.evalModules {
            prefix = [
              "instances"
              target
              "interfaces"
              interface
              key
              "value"
            ];
            modules = [
              instances.${target}.service.interfaces.${interface}.type
              {
                _file = "instances.${from.instance}.roles.${from.role}.machines.${from.machine}.exports.${name}";
                config = export.value;
              }
            ];
          }).config;
      };

  deliveries = lib.zipAttrsWith (interface: lib.zipAttrsWith (route interface)) published;

  force =
    value:
    if lib.isDerivation value then
      true
    else if builtins.isAttrs value then
      lib.all force (lib.attrValues (removeAttrs value [ "_module" ]))
    else if builtins.isList value then
      lib.all force value
    else
      builtins.seq value true;
in
{
  check = force [
    receivers
    deliveries
  ];

  received = lib.mapAttrs (
    name: instance:
    lib.mapAttrs (
      interface: _:
      lib.mapAttrs (_: entry: { inherit (entry) value from; }) (
        lib.filterAttrs (_: entry: entry.target == name) (deliveries.${interface} or { })
      )
    ) instance.service.interfaces
  ) instances;
}
