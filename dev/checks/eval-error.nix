{
  pkgs,
  lib,
  flops,
  nixpkgs,
  source,
}:
name: message: module: attribute:
pkgs.runCommand name { nativeBuildInputs = [ pkgs.nix ]; } ''
  export HOME=$TMPDIR NIX_STATE_DIR=$TMPDIR/state NIX_LOG_DIR=$TMPDIR/log
  if nix-instantiate --store dummy:// --eval --strict --expr ${lib.escapeShellArg ''
    let
      lib = import ${nixpkgs}/lib;
      nixpkgs.lib.nixosSystem = args: import ${nixpkgs}/nixos/lib/eval-config.nix ({ system = null; } // args);
      inventory = import ${flops}/nix/inventory { inherit lib; } {
        inputs = {
          inherit nixpkgs;
          self = {
            outPath = ${source};
            sourceInfo = { };
          };
        };
        modules = [
          ${../fixtures/inventory}/flops.nix
          ${module}
        ];
      };
    in
    inventory.${attribute}
  ''} 2> error; then
    echo "evaluation succeeded" >&2
    exit 1
  fi
  ${lib.concatMapStringsSep "\n" (line: "grep -F ${lib.escapeShellArg line} error") (
    lib.toList message
  )}
  touch $out
''
