{
  description = "Inputs that only the flops tests use";

  inputs.nix-darwin = {
    url = "github:nix-darwin/nix-darwin";
    inputs.nixpkgs.follows = "";
  };

  outputs = _: { };
}
