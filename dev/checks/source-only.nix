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
        echo "${name}: expect equal modulo source = ${pkgs.lib.boolToString pair.equal}"
        iets diff --json ${drv pair.a} ${drv pair.b} > ${name}.json || [ $? = 1 ]
        jq -e --argjson equal ${pkgs.lib.boolToString pair.equal} -f ${./source-only.jq} ${name}.json
      '') pairs
    )}
    touch $out
  ''
