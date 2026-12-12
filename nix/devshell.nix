{
  pkgs,
  self,
  formatter,
}:
pkgs.mkShell {
  packages = [
    pkgs.cargo
    pkgs.quint
    pkgs.rustc
    self.inputs.iets.packages.${pkgs.stdenv.hostPlatform.system}.default
    formatter
  ];
}
