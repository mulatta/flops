{
  lib,
  rustPlatform,
  makeBinaryWrapper,
  git,
  iets,
  quint,
  versionCheckHook,
}:
rustPlatform.buildRustPackage {
  pname = "flops";
  inherit ((lib.importTOML ../Cargo.toml).package) version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../flops-protocol
      ../flops-worker
      ../docs/spec/apply.qnt
      ../src
      ../tests
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "-p"
    "flops"
  ];
  cargoTestFlags = [
    "-p"
    "flops"
  ];

  __structuredAttrs = true;
  strictDeps = true;

  nativeBuildInputs = [ makeBinaryWrapper ];

  nativeCheckInputs = [
    git
    iets
    quint
  ];

  postInstall = ''
    wrapProgram $out/bin/flops --prefix PATH : ${
      lib.makeBinPath [
        git
        iets
      ]
    }
  '';

  nativeInstallCheckInputs = [ versionCheckHook ];
  doInstallCheck = true;

  meta = {
    description = "Compare, plan, and deploy the machines that a Nix flake builds";
    homepage = "https://github.com/mulatta/flops";
    mainProgram = "flops";
    platforms = lib.platforms.unix;
  };
}
