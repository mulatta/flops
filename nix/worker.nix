{
  lib,
  rustPlatform,
  quint,
}:
rustPlatform.buildRustPackage {
  pname = "flops-worker";
  inherit ((lib.importTOML ../flops-worker/Cargo.toml).package) version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../docs/spec/worker.qnt
      ../flops-protocol
      ../flops-worker
      ../src/main.rs
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "-p"
    "flops-worker"
  ];
  cargoTestFlags = [
    "-p"
    "flops-worker"
  ];

  __structuredAttrs = true;
  strictDeps = true;

  nativeCheckInputs = [ quint ];

  meta = {
    description = "Target-side worker for flops deployments";
    homepage = "https://github.com/mulatta/flops";
    mainProgram = "flops-worker";
    platforms = lib.platforms.unix;
  };
}
