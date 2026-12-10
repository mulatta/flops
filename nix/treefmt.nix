{ lib, pkgs, ... }:
{
  settings = {
    tree-root-file = "flake.nix";
    excludes = [
      "*.lock"
      ".gitignore"
      "LICENSE"
    ];
    formatter = {
      deadnix = {
        command = lib.getExe pkgs.deadnix;
        options = [ "--edit" ];
        includes = [ "*.nix" ];
      };
      nixfmt = {
        command = lib.getExe pkgs.nixfmt;
        includes = [ "*.nix" ];
      };
      statix = {
        command = lib.getExe (
          pkgs.writeShellApplication {
            name = "statix-fix";
            runtimeInputs = [ pkgs.statix ];
            text = ''
              for file in "$@"; do
                statix fix "$file"
              done
            '';
          }
        );
        includes = [ "*.nix" ];
      };
      rustfmt = {
        command = lib.getExe pkgs.rustfmt;
        options = [
          "--edition"
          "2024"
        ];
        includes = [ "*.rs" ];
      };
      shellcheck = {
        command = lib.getExe pkgs.shellcheck;
        includes = [
          "*.sh"
          "*.bash"
          "*.envrc"
          "*.envrc.*"
        ];
      };
      shfmt = {
        command = lib.getExe pkgs.shfmt;
        options = [ "-w" ];
        includes = [
          "*.sh"
          "*.bash"
          "*.envrc"
          "*.envrc.*"
        ];
      };
    };
  };
}
