# Ghostty's terminal library, built by scripts/build-libghostty-vt.sh from the
# pinned release tarballs. Keep the version and hashes in step with that
# script and packaging/arch/PKGBUILD.
{
  lib,
  stdenv,
  fetchurl,
  linkFarm,
  zig_0_17,
}:

let
  version = "1.0.2";
  release = "https://release.files.ghostty.org/libghostty-vt/${version}";
  # The tarballs under the names the script looks for in LIBGHOSTTY_VT_SOURCES.
  sources = linkFarm "libghostty-vt-sources" {
    "libghostty-vt-${version}.tar.gz" = fetchurl {
      url = "${release}/libghostty-vt-${version}.tar.gz";
      sha256 = "1dcafa8a3357f3a6bbf4f2696e61de611400c5469518716793dfffd35f008b3e";
    };
    "libghostty-vt-${version}-deps.tar.gz" = fetchurl {
      url = "${release}/libghostty-vt-${version}-deps.tar.gz";
      sha256 = "c56156dbea82fdf71f13bf0d704cdf4393b6a04208d7f9691e0d7f60c7f9ca4d";
    };
  };
in
stdenv.mkDerivation {
  pname = "libghostty-vt";
  inherit version;

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../scripts/build-libghostty-vt.sh
      ../../scripts/patches
      ../../LICENSES
    ];
  };

  nativeBuildInputs = [ zig_0_17 ];
  # The script drives zig itself.
  dontUseZigBuild = true;
  dontUseZigInstall = true;
  dontUseZigCheck = true;

  buildPhase = ''
    runHook preBuild
    patchShebangs scripts
    ZIG_GLOBAL_CACHE_DIR=$TMPDIR/zig-cache LIBGHOSTTY_VT_SOURCES=${sources} \
      scripts/build-libghostty-vt.sh $out
    runHook postBuild
  '';
  dontInstall = true;
}
