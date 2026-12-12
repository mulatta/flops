{ lib }:
inventory:
let
  networks = lib.mapAttrs (_: network: {
    inherit (network) interface domain hosts;
    members = lib.mapAttrs (_: member: { inherit (member) ipv4 ipv6; }) network.members;
  }) inventory.networks;

  validName =
    name:
    builtins.stringLength name <= 253
    && lib.all (label: builtins.match "[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?" label != null) (
      lib.splitString "." name
    );

  validIPv4 =
    address:
    let
      octets = lib.splitString "." address;
    in
    lib.length octets == 4
    && lib.all (
      octet: builtins.match "0|[1-9][0-9]{0,2}" octet != null && lib.toInt octet <= 255
    ) octets;

  ipv6Key =
    address:
    let
      mixed = builtins.match "(.*:)([0-9.]+)" address;
      hex =
        if mixed != null && validIPv4 (lib.last mixed) then
          let
            octets = map lib.toInt (lib.splitString "." (lib.last mixed));
            pair = i: lib.toHexString (256 * lib.elemAt octets i + lib.elemAt octets (i + 1));
          in
          "${lib.head mixed}${pair 0}:${pair 2}"
        else
          address;
      parsed = builtins.tryEval (lib.network.ipv6.fromString hex).address;
    in
    if builtins.match "([0-9A-Fa-f]{0,4}:)+[0-9A-Fa-f]{0,4}" hex != null && parsed.success then
      parsed.value
    else
      null;

  entries = lib.mapAttrs (
    name: network:
    let
      problem = "flops: network ${name}:";
      memberEntries =
        machine: member:
        let
          host = "${machine}.${network.domain}";
          entry =
            family: address: key:
            if key == null then
              throw "${problem} member ${machine} has invalid ${family} address ${address}"
            else
              {
                inherit
                  host
                  family
                  address
                  key
                  machine
                  ;
                network = name;
              };
        in
        if !(inventory.machines ? ${machine}) then
          throw "${problem} undeclared machine ${machine}"
        else if !validName host then
          throw "${problem} invalid host name ${host}"
        else if member.ipv4 == null && member.ipv6 == null then
          throw "${problem} member ${machine} needs an IPv4 or IPv6 address"
        else
          lib.optional (member.ipv4 != null) (
            entry "IPv4" member.ipv4 (if validIPv4 member.ipv4 then member.ipv4 else null)
          )
          ++ lib.optional (member.ipv6 != null) (entry "IPv6" member.ipv6 (ipv6Key member.ipv6));

      records = lib.concatLists (lib.mapAttrsToList memberEntries network.members);
      duplicate = lib.findFirst (group: lib.length group > 1) null (
        lib.attrValues (lib.groupBy (record: record.key) records)
      );
      sharing = lib.sort (a: b: a.machine < b.machine) duplicate;
    in
    if !validName network.domain then
      throw "${problem} invalid domain ${network.domain}"
    else if duplicate != null then
      throw "${problem} members ${
        lib.concatMapStringsSep " and " (record: record.machine) sharing
      } share address ${(lib.head sharing).address}"
    else
      records
  ) networks;

  byName = lib.groupBy (record: "${record.family}:${lib.toLower record.host}") (
    lib.concatLists (lib.attrValues entries)
  );
  conflict = lib.findFirst (group: lib.any (record: record.key != (lib.head group).key) group) null (
    lib.attrValues byName
  );

  darwinHosts =
    hosts:
    let
      lines = lib.mapAttrsToList (
        address: names: "${address} ${lib.concatStringsSep " " names} # flops inventory"
      ) hosts;
    in
    ''
      (
        hosts=/etc/hosts
        ${lib.optionalString (lines == [ ]) ''grep -q ' # flops inventory$' "$hosts" || exit 0''}
        if [ -L "$hosts" ]; then
          echo "flops: cannot update $hosts because it is a symlink" >&2
          exit 1
        fi
        tmp=$(mktemp "$hosts.XXXXXX")
        trap 'rm -f "$tmp"' EXIT
        cp -p "$hosts" "$tmp"
        awk '!/ # flops inventory$/' "$hosts" > "$tmp"
        ${lib.optionalString (lines != [ ]) ''printf '%s\n' ${lib.escapeShellArgs lines} >> "$tmp"''}
        cmp -s "$hosts" "$tmp" || mv "$tmp" "$hosts"
      )
    '';
in
{
  inherit networks;

  check =
    if conflict != null then
      let
        first = lib.head conflict;
        other = lib.findFirst (record: record.key != first.key) null conflict;
      in
      throw "flops: ${first.host} has ${first.family} ${first.address} in network ${first.network} and ${other.address} in network ${other.network}"
    else
      builtins.deepSeq networks true;

  module =
    machine: class:
    let
      joined = lib.filterAttrs (_: network: network.hosts && network.members ? ${machine}) networks;
      records = lib.concatMap (name: entries.${name}) (lib.attrNames joined);
      hosts = lib.mapAttrs' (
        _: group: lib.nameValuePair (lib.head group).address (lib.unique (map (record: record.host) group))
      ) (lib.groupBy (record: record.key) records);
    in
    {
      nixos.networking.hosts = hosts;
      darwin.system.activationScripts.postActivation.text = darwinHosts hosts;
    }
    .${class};
}
