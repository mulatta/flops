{
  pkgs,
  self,
  formatter,
}:
pkgs.mkShellNoCC {
  packages = [
    self.inputs.iets.packages.${pkgs.stdenv.hostPlatform.system}.default
    formatter
  ];
}
