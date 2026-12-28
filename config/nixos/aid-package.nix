# Builds the `aid` command from this repository and runs its unit tests.
{ lib, rustPlatform, pkg-config, sqlite }:

let
  root = ../..;
in
rustPlatform.buildRustPackage {
  pname = "aid";
  version = "0.1.0";

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      (root + "/Cargo.toml")
      (root + "/Cargo.lock")
      (root + "/crates")
    ];
  };

  cargoLock.lockFile = root + "/Cargo.lock";

  nativeBuildInputs = [ pkg-config ];
  buildInputs = [ sqlite ];

  meta = {
    description = "Command line tool for the A1990 local AI runtime";
    license = lib.licenses.mit;
    mainProgram = "aid";
    platforms = lib.platforms.linux;
  };
}
