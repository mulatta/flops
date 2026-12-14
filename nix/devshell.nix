{
  pkgs,
  formatter,
}:
pkgs.mkShell {
  packages = [
    pkgs.cargo
    pkgs.quint
    pkgs.rustc
    pkgs.iets
    formatter
  ];
}
