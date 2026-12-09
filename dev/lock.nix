{ lib, nixpkgs }:
let
  lock = lib.importJSON ./flake.lock;

  resolve =
    ref:
    if ref == [ ] then
      nixpkgs
    else if builtins.isList ref then
      lib.foldl' (flake: name: flake.inputs.${name}) root ref
    else
      nodes.${ref};

  load =
    node:
    let
      sourceInfo = builtins.fetchTree node.locked;
      inputs = lib.mapAttrs (_: resolve) node.inputs or { };
      outputs = (import "${sourceInfo}/flake.nix").outputs (inputs // { self = flake; });
      flake =
        sourceInfo
        // outputs
        // {
          _type = "flake";
          inherit inputs outputs sourceInfo;
        };
    in
    if node.flake or true then flake else sourceInfo;

  nodes = lib.mapAttrs (_: load) (removeAttrs lock.nodes [ lock.root ]);

  root.inputs = lib.mapAttrs (_: resolve) lock.nodes.${lock.root}.inputs;
in
root.inputs
