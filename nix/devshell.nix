{
  pkgs,
  self,
  formatter,
}:
pkgs.mkShell {
  packages = [
    pkgs.cargo
    pkgs.rustc
    self.inputs.iets.packages.${pkgs.stdenv.hostPlatform.system}.default
    formatter
  ];
}
