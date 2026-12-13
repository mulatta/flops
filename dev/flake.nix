{
  description = "Inputs that only the flops tests use";

  inputs = {
    previous-flops = {
      url = "github:mulatta/flops/ccd77b4b806428493d87dad5aae2c7d37e8164a0";
      inputs.nixpkgs.follows = "";
    };
    nix-darwin = {
      url = "github:nix-darwin/nix-darwin";
      inputs.nixpkgs.follows = "";
    };
    flake-parts = {
      url = "github:hercules-ci/flake-parts";
      inputs.nixpkgs-lib.follows = "";
    };
    clan-core = {
      url = "https://git.clan.lol/clan/clan-core/archive/main.tar.gz";
      inputs.nixpkgs.follows = "";
      inputs.nix-darwin.follows = "nix-darwin";
      inputs.flake-parts.follows = "flake-parts";
      inputs.treefmt-nix.follows = "";
    };
  };

  outputs = _: { };
}
