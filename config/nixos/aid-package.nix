# Builds the `aid` command from this repository and runs its unit tests.
{ lib, rustPlatform, makeWrapper, onnxruntime, pkg-config, sqlite }:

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
      (root + "/models.toml")
    ];
  };

  cargoLock.lockFile = root + "/Cargo.lock";

  nativeBuildInputs = [ makeWrapper pkg-config ];
  buildInputs = [ sqlite ];

  # Runs the model that finds names for the privacy filter.
  postInstall = ''
    wrapProgram $out/bin/aid --set ORT_DYLIB_PATH ${lib.getLib onnxruntime}/lib/libonnxruntime.so
  '';

  meta = {
    description = "Command line tool for the A1990 local AI runtime";
    license = lib.licenses.mit;
    mainProgram = "aid";
    platforms = lib.platforms.linux;
  };
}
