{
  pkgs,
  lib,
  flops,
  nixpkgs,
  source,
}:
pkgs.runCommand "flake-twice" { nativeBuildInputs = [ pkgs.nix ]; } ''
  export HOME=$TMPDIR NIX_STATE_DIR=$TMPDIR/state NIX_LOG_DIR=$TMPDIR/log
  if nix-instantiate --store dummy:// --eval --strict --expr ${lib.escapeShellArg ''
    (import ${nixpkgs}/nixos/lib/eval-config.nix {
      system = null;
      modules = [
        ${flops}/nix/module/nixos.nix
        { nixpkgs.hostPlatform = "x86_64-linux"; }
        {
          _file = "first.nix";
          flops.flake.outPath = ${source};
        }
        {
          _file = "second.nix";
          flops.flake = {
            outPath = ${source};
            outputs = abort "the flake was printed";
          };
        }
      ];
    }).config.flops.flake.outPath
  ''} 2> error; then
    echo "evaluation succeeded" >&2
    exit 1
  fi
  cat error >&2
  grep -F 'flops.flake is defined more than once' error
  grep -F first.nix error
  grep -F second.nix error
  ! grep -F 'the flake was printed' error
  touch $out
''
