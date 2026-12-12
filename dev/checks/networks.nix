{
  lib,
  pkgs,
  evalError,
  fixture,
  withFixture,
  nixos,
  pass,
}:
let
  lan = {
    interface = "wg0";
    domain = "lan.example";
  };

  declaration = {
    networks.lan = lan // {
      members = {
        web1 = {
          ipv4 = "192.0.2.1";
          ipv6 = "2001:db8::1";
        };
        laptop.ipv6 = "2001:db8::2";
        ext.ipv4 = "192.0.2.3";
      };
    };
    networks.backup = {
      interface = "wg1";
      domain = "b";
      members.web1.ipv4 = "192.0.2.1";
      members.ext.ipv6 = "2001:db8::3";
    };
    networks.hidden = {
      interface = "wg2";
      domain = "hidden";
      hosts = false;
      members.web1.ipv4 = "198.51.100.1";
      members.laptop.ipv4 = "198.51.100.2";
    };
    machines.web1.modules = [
      (
        { inventory, ... }:
        {
          options.seen = lib.mkOption { type = lib.types.raw; };
          config.seen = inventory.networks;
        }
      )
    ];
    machines.outside.system = "x86_64-linux";
  };

  fleet = withFixture declaration;
  web = fleet.nixosConfigurations.web1.config;
  external = nixos [
    fleet.flops.externalModules.ext
    { nixpkgs.hostPlatform = "x86_64-linux"; }
  ];

  expected = {
    "192.0.2.1" = [
      "web1.b"
      "web1.lan.example"
    ];
    "192.0.2.3" = [ "ext.lan.example" ];
    "2001:db8::1" = [ "web1.lan.example" ];
    "2001:db8::2" = [ "laptop.lan.example" ];
    "2001:db8::3" = [ "ext.b" ];
  };

  activate =
    outputs:
    lib.replaceStrings [ "/etc/hosts" ] [ "hosts" ]
      outputs.darwinConfigurations.laptop.config.system.activationScripts.postActivation.text;

  rejects =
    name: message: network:
    evalError name "flops: network lan: ${message}" (lib.generators.toPretty { } {
      networks.lan = lan // network;
    }) "nixosConfigurations.web1.config.networking.hostName";
in
{
  inventory-network-hosts =
    assert web.networking.hosts == fixture.nixosConfigurations.web1.config.networking.hosts // expected;
    assert lib.intersectAttrs expected external.config.networking.hosts == expected;
    assert
      fleet.nixosConfigurations.outside.config.networking.hosts
      == (withFixture { machines.outside.system = "x86_64-linux"; })
      .nixosConfigurations.outside.config.networking.hosts;
    pkgs.runCommand "inventory-network-hosts" { } ''
      ${lib.optionalString (pkgs.stdenv.hostPlatform.system == "x86_64-linux") ''
        hosts=${web.environment.etc.hosts.source}
        grep -Fx '192.0.2.1 web1.b web1.lan.example' "$hosts"
        grep -Fx '2001:db8::2 laptop.lan.example' "$hosts"
      ''}
      touch $out
    '';

  inventory-darwin-hosts =
    let
      disabled = withFixture { networks.hidden = declaration.networks.hidden; };
    in
    pkgs.runCommand "inventory-darwin-hosts" { } ''
      echo '127.0.0.1 localhost' > original
      cp original hosts
      ${activate disabled}
      cmp original hosts
      ${activate fleet}
      cp hosts once
      ${activate fleet}
      cmp once hosts
      sed 's/ *#.*$//' hosts | sort > actual
      diff -u - actual <<'EOF'
      127.0.0.1 localhost
      192.0.2.1 web1.lan.example
      192.0.2.3 ext.lan.example
      2001:db8::1 web1.lan.example
      2001:db8::2 laptop.lan.example
      EOF
      ${activate fixture}
      cmp original hosts
      ln -sf original hosts
      if (
        ${activate fleet}
      ); then
        exit 1
      fi
      test -L hosts
      grep -Fx '127.0.0.1 localhost' original
      touch $out
    '';

  inventory-networks =
    assert
      web.seen.lan == {
        inherit (lan) interface domain;
        hosts = true;
        members = {
          web1 = {
            ipv4 = "192.0.2.1";
            ipv6 = "2001:db8::1";
          };
          laptop = {
            ipv4 = null;
            ipv6 = "2001:db8::2";
          };
          ext = {
            ipv4 = "192.0.2.3";
            ipv6 = null;
          };
        };
      };
    assert web.seen.hidden.hosts == false;
    assert web.seen.backup.members.ext.ipv6 == "2001:db8::3";
    assert
      (withFixture {
        networks.lan = lan // {
          members.web1.ipv6 = "::ffff:192.0.2.1";
        };
        networks.other = lan // {
          interface = "wg1";
          members.web1.ipv6 = "::ffff:c000:201";
        };
      }).nixosConfigurations.web1.config.networking.hosts
      == fixture.nixosConfigurations.web1.config.networking.hosts
      // {
        "::ffff:192.0.2.1" = [ "web1.lan.example" ];
      };
    assert
      (withFixture {
        networks.lan = lan // {
          members.laptop.ipv4 = throw "unrelated address forced";
        };
      }).flops.data == fixture.flops.data;
    pass "inventory-networks" [
      (rejects "unknown-member" "undeclared machine missing" {
        members.missing.ipv4 = "192.0.2.1";
      })
      (rejects "no-address" "member web1 needs an IPv4 or IPv6 address" {
        members.web1 = { };
      })
      (rejects "bad-ipv4" "member web1 has invalid IPv4 address 192.0.2.256" {
        members.web1.ipv4 = "192.0.2.256";
      })
      (rejects "bad-ipv6" "member web1 has invalid IPv6 address 2001::db8::1" {
        members.web1.ipv6 = "2001::db8::1";
      })
      (rejects "ipv6-prefix" "member web1 has invalid IPv6 address 2001:db8::1/64" {
        members.web1.ipv6 = "2001:db8::1/64";
      })
      (rejects "long-ipv6-group" "member web1 has invalid IPv6 address ::00000" {
        members.web1.ipv6 = "::00000";
      })
      (rejects "bad-domain" "invalid domain bad..example" {
        domain = "bad..example";
        members.web1.ipv4 = "192.0.2.1";
      })
      (rejects "duplicate-ipv4" "members ext and web1 share address 192.0.2.1" {
        hosts = false;
        members.web1.ipv4 = "192.0.2.1";
        members.ext.ipv4 = "192.0.2.1";
      })
      (rejects "duplicate-ipv6" "members ext and web1 share address 2001:db8::1" {
        members.web1.ipv6 = "2001:0DB8:0:0:0:0:0:1";
        members.ext.ipv6 = "2001:db8::1";
      })
      (evalError "conflicting-networks"
        "flops: web1.lan.example has IPv4 192.0.2.1 in network lan and 192.0.2.2 in network other"
        (lib.generators.toPretty { } {
          networks.lan = lan // {
            members.web1.ipv4 = "192.0.2.1";
          };
          networks.other = {
            interface = "wg1";
            domain = "LAN.example";
            members.web1.ipv4 = "192.0.2.2";
          };
        })
        "flops.externalModules.ext._class"
      )
    ];
}
