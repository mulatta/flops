{
  lib,
  inventory,
  services,
  probes,
  pass,
  evalError,
}:
let
  fleet = name: inventory [ (import (services + "/collection.nix") name) ];
  receiver = name: (fleet name).nixosConfigurations.web1.config;
  received = name: (receiver name).probe;
  site = {
    value.upstream = "blue";
    from = {
      instance = "web";
      role = "server";
      machine = "alpha";
    };
  };
  east = {
    site.web = site;
  };
  selected = received "selected";
  mixed = received "differentInterfaces";
  both = received "differentKeys";
  sender = probes (fleet "implicit").nixosConfigurations.alpha;

  fails =
    name: message:
    evalError "interfaces-${name}" message ''(import ${services}/collection.nix "${name}")'';
  rejects = name: message: fails name message "flops.data";
in
{
  interfaces =
    assert (received "empty").web.server.interfaces == { };
    assert (received "implicit").east.edge.interfaces == east;
    assert (received "explicit").east.edge.interfaces == east;
    assert selected.west.edge.interfaces == east;
    assert selected.east.edge.interfaces == { site = { }; };
    assert (received "defaults").east.edge.interfaces.site.web.value.upstream == "gray";
    assert (received "package").east.edge.interfaces.site.web.value.package.name == "site";
    assert (fleet "package").flops.data ? machines;
    assert mixed.east.edge.interfaces == east;
    assert
      mixed.north.store.interfaces == {
        port.web = {
          value.port = 8000;
          from = site.from // {
            machine = "beta";
          };
        };
      };
    assert both.east.edge.interfaces == east;
    assert
      both.west.edge.interfaces == {
        site.api = {
          value.upstream = "green";
          from = site.from // {
            instance = "api";
            machine = "beta";
          };
        };
      };
    assert
      both.web.viewer.roles.server.machines.alpha.exports == {
        local = {
          instanceName = "web";
          roleName = "server";
          name = "alpha";
          peers.alpha.upstream = "blue";
        };
      };
    assert lib.attrNames both.api.viewer.roles.server.machines == [ "beta" ];
    assert both.api.viewer.roles.server.machines.beta.exports.local.peers.beta.upstream == "green";
    assert sender.web.server.interfaces == { };
    assert lib.attrNames sender == [ "web" ];
    assert (fleet "lazy").flops.data == (fleet "empty").flops.data;
    assert (receiver "lazy").seen == (receiver "empty").seen;
    assert (received "lazy").east.edge.interfaces == east;
    pass "interfaces" [
      (fails "lazy" "server perInstance forced" "nixosConfigurations.alpha.config.probe")
      (fails "returned" "senderModules" "nixosConfigurations.web1.config.probe")
    ];

  interfaces-errors = pass "interfaces-errors" [
    (rejects "unknown" "unknown interface site")
    (rejects "ambiguous" "ambiguous receiver for site.web: east, west")
    (rejects "missing" "invalid target missing for site.web")
    (rejects "wrongInterface" "invalid target north for site.web")
    (rejects "conflict" "interface site declared by services proxy, mirror")
    (rejects "missingType" [
      "interfaces.site.type"
      "has no value defined"
    ])
    (rejects "reserved" "interface local is reserved")
    (rejects "override" "flops: an exported value must not contain _module")
    (rejects "overrideNested" "flops: an exported value must not contain _module")
    (rejects "overrideInList" "flops: an exported value must not contain _module")
    (rejects "missingValue" [
      "site.web.value"
      "has no value defined"
    ])
    (rejects "sameTarget" "duplicate key site.web")
    (rejects "differentTargets" "duplicate key site.web from web.server.alpha, web.server.beta")
    (rejects "wrongType" "interfaces.site.web.value.port")
    (rejects "wrongField" [
      "interfaces.site.web.value.upstream"
      "not of type"
    ])
    (evalError "interfaces-before-machine" "unknown interface site"
      ''(import ${services}/collection.nix "unknown")''
      "nixosConfigurations.web1.config.networking.hostName"
    )
  ];
}
