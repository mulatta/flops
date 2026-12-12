{ pkgs }:
pkgs.runCommand "spec-collect" { nativeBuildInputs = [ pkgs.tlaplus ]; } ''
  cp ${../../docs/spec/collect.tla} collect.tla
  tlc -config ${../../docs/spec/collect.cfg} collect
  touch "$out"
''
