{
  lib,
  rustPlatform,
  pkg-config,
  openssh,
  libnotify,
  qt6,
  libxkbcommon,
  wayland,
  libghostty-vt,
}:

let
  # cxx-qt-build asks qmake where Qt lives, so give it one prefix holding
  # every module the app uses.
  qtEnv = qt6.env "little-arms-qt" (
    with qt6;
    [
      qtdeclarative
      qtwayland
      qtsvg
      qtshadertools
    ]
  );
  # Shared with the dev shell. qtbase's setup hook points QMAKE at qtbase
  # alone, which lacks Qml and Quick.
  buildEnv = ''
    export QMAKE=${qtEnv}/bin/qmake
    export LIBGHOSTTY_VT_DIR=${libghostty-vt}
  '';
in
rustPlatform.buildRustPackage {
  pname = "little-arms";
  inherit ((lib.importTOML ../../Cargo.toml).workspace.package) version;

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../Cargo.toml
      ../../Cargo.lock
      ../../app
      ../../crates
      ../../packaging/little-arms.desktop
      ../../packaging/icons
      ../../LICENSE
      ../../LICENSES
    ];
  };
  cargoLock.lockFile = ../../Cargo.lock;
  cargoBuildFlags = [
    "-p"
    "little-arms"
  ];
  # The SSH agent timeout test uses ssh-add against its own Unix socket.
  nativeCheckInputs = [ openssh ];
  qtWrapperArgs = [ "--suffix PATH : ${lib.makeBinPath [ libnotify ]}" ];

  nativeBuildInputs = [
    pkg-config
    qt6.wrapQtAppsHook
  ];
  buildInputs = [
    qt6.qtbase
    qt6.qtdeclarative
    qt6.qtwayland
    qt6.qtsvg
    qt6.qtimageformats
    libxkbcommon
    wayland
  ];

  preBuild = buildEnv;

  postInstall = ''
    install -Dm644 packaging/little-arms.desktop -t $out/share/applications
    install -Dm644 packaging/icons/little-arms.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 LICENSE LICENSES/lucide-ISC.txt LICENSES/feather-MIT.txt -t $out/share/licenses/little-arms
    cp -r ${libghostty-vt}/share/licenses/libghostty-vt $out/share/licenses/little-arms/
  '';

  passthru = { inherit buildEnv; };

  meta = {
    description = "Native Linux desktop client for Rex";
    homepage = "https://github.com/ryanrhughes/little-arms";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
    mainProgram = "little-arms";
  };
}
