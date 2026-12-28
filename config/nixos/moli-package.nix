# The published build of moli, pinned to one release.
{ lib, stdenv, fetchurl, autoPatchelfHook, fontconfig, zlib }:

stdenv.mkDerivation rec {
  pname = "moli";
  version = "1.1.37";

  src = fetchurl {
    url = "https://github.com/lexmount/moli/releases/download/v${version}/moli-x86_64-unknown-linux-gnu.tar.gz";
    hash = "sha256-7WOsncuDyKBRP6bzxeC/Vz6vfnSVVcj+XcQrmkj6AgM=";
  };

  nativeBuildInputs = [ autoPatchelfHook ];
  buildInputs = [ stdenv.cc.cc.lib fontconfig zlib ];
  sourceRoot = ".";
  installPhase = "install -Dm755 $(find . -name moli -type f) $out/bin/moli";

  meta = {
    description = "Headless browser for reading web pages as text";
    homepage = "https://github.com/lexmount/moli";
    license = lib.licenses.asl20;
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
    platforms = [ "x86_64-linux" ];
    mainProgram = "moli";
  };
}
