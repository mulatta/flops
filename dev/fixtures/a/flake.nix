{
  inputs.flops.url = "github:mulatta/flops";
  inputs.nixpkgs.follows = "flops/nixpkgs";

  outputs =
    {
      self,
      flops,
      nixpkgs,
    }:
    {
      nixosConfigurations.machine = nixpkgs.lib.nixosSystem {
        modules = [
          flops.nixosModules.default
          {
            nixpkgs.hostPlatform = "x86_64-linux";
            boot.loader.grub.enable = false;
            fileSystems."/" = {
              device = "none";
              fsType = "tmpfs";
            };
            system.stateVersion = "26.05";
            flops.flake = self;
          }
        ];
      };
    };
}
