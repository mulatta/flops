{
  pkgs,
  flops,
  nixos,
  darwin,
}:
let
  evaluates = system: (builtins.tryEval system.config.flops.source.enable).success;
in
assert evaluates (nixos [ flops.nixosModules.default ]);
assert evaluates (darwin [ flops.darwinModules.default ]);
assert !evaluates (nixos [ flops.darwinModules.default ]);
assert !evaluates (darwin [ flops.nixosModules.default ]);
pkgs.runCommand "class" { } "touch $out"
