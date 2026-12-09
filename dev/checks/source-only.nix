{
  pkgs,
  iets,
  pairs,
}:
let
  drv = machine: builtins.unsafeDiscardOutputDependency machine.config.system.build.toplevel.drvPath;
in
pkgs.runCommand "source-only"
  {
    nativeBuildInputs = [
      iets
      pkgs.jq
    ];
  }
  ''
    ${pkgs.lib.concatStrings (
      pkgs.lib.mapAttrsToList (name: pair: ''
        echo ${name}: expect failed conditions ${pkgs.lib.escapeShellArg (builtins.toJSON pair.fails)}
        iets diff --json ${drv pair.a} ${drv pair.b} > ${name}.json || [ $? = 1 ]
        jq -e --argjson fails ${pkgs.lib.escapeShellArg (builtins.toJSON pair.fails)} -f ${./source-only.jq} ${name}.json
      '') pairs
    )}
    touch $out
  ''
