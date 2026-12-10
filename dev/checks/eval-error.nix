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
      fleet = import ${flops}/nix/fleet { inherit lib; } {
        inputs = {
          inherit nixpkgs;
          self = {
            outPath = ${source};
            sourceInfo = { };
          };
        };
        modules = [
          ${../fixtures/fleet}/flops.nix
          ${module}
        ];
      };
    in
    fleet.${attribute}
  ''} 2> error; then
    echo "evaluation succeeded" >&2
    exit 1
  fi
  grep -F ${lib.escapeShellArg message} error
  touch $out
''
