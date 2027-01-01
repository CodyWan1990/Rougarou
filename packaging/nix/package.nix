{
  src,
  lib,
  rustPlatform,
  pkg-config,
  makeWrapper,
  bash,
  coreutils,
  dbus,
  diffutils,
  findutils,
  gawk,
  gnugrep,
  gnused,
  procps,
  gnome-keyring,
  gsettings-desktop-schemas,
  xwayland,
  cairo,
  gdk-pixbuf,
  glib,
  harfbuzz,
  libdisplay-info,
  libgbm,
  libglvnd,
  libinput,
  librsvg,
  libxkbcommon,
  pam,
  pango,
  pipewire,
  pulseaudio,
  seatd,
  shared-mime-info,
  systemd,
  tzdata,
  wayland,
  wireplumber,
  libx11,
  libxcb,
  libxcursor,
  libxext,
  libxfixes,
  libxi,
  libxinerama,
  libxrandr,
}:
let
  # The theme fixtures use a private PATH with stubs for host applications.
  shellTools = [
    bash
    coreutils
    diffutils
    findutils
    gawk
    gnugrep
    gnused
  ];

  runtimeTools = shellTools ++ [
    dbus
    glib
    gnome-keyring
    pipewire
    procps
    pulseaudio
    systemd
    wireplumber
    xwayland
  ];

  # Smithay and winit open these at runtime, so ELF fixup alone cannot find them.
  runtimeLibraries = [
    libglvnd
    libx11
    libxcb
    libxcursor
    libxext
    libxfixes
    libxi
    libxinerama
    libxkbcommon
    libxrandr
    wayland
  ];
in
rustPlatform.buildRustPackage {
  pname = "rougarou";
  version = (lib.importTOML ../../Cargo.toml).workspace.package.version;
  inherit src;

  # Not a cargoHash, which would change with every version of Rougarou. Smithay's changes only with its `rev`.
  cargoLock = {
    lockFile = ../../Cargo.lock;
    outputHashes."smithay-0.7.0" = "sha256-r05waY/EGFVaO0FqpAT/jG3G5wmS128uG9dH94JM+uo=";
  };

  nativeBuildInputs = [
    pkg-config
    makeWrapper
  ];

  buildInputs = [
    cairo
    gdk-pixbuf
    glib
    harfbuzz
    libdisplay-info
    libgbm
    libglvnd
    libinput
    librsvg
    libxkbcommon
    pam
    pango
    seatd
    systemd
    wayland
  ];

  postPatch = ''
    substituteInPlace crates/rougarou-shell/src/settings.rs \
      --replace-fail /usr/share/rougarou "$out/share/rougarou"
    substituteInPlace crates/rougarou-shell/src/templates.rs \
      --replace-fail '#!/bin/bash' '#!${lib.getExe bash}' \
      --replace-fail ':/usr/bin:/bin' ':${lib.makeBinPath shellTools}'
    substituteInPlace crates/rougarou-shell/src/lock.rs \
      --replace-fail '#!/bin/sh' '#!${lib.getExe bash}' \
      --replace-fail '$(tr -d' '$(${lib.getExe' coreutils "tr"} -d'
  '';

  # Match the upstream release-fast profile without a second optimized build for the tests.
  env = {
    CARGO_PROFILE_RELEASE_LTO = "false";
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16";
  };
  checkType = "debug";
  cargoTestFlags = [
    "--workspace"
    "--no-fail-fast"
  ];

  preCheck = ''
    export TZDIR="${tzdata}/share/zoneinfo"
    export XDG_DATA_DIRS="${shared-mime-info}/share"
    # Use the repository font for notification layout measurements.
    export FONTCONFIG_FILE="$TMPDIR/rougarou-fonts.conf"
    cat > "$FONTCONFIG_FILE" <<EOF
    <?xml version="1.0"?>
    <!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
    <fontconfig>
      <dir>$PWD/assets</dir>
      <cachedir>$TMPDIR/fontconfig</cachedir>
    </fontconfig>
    EOF
  '';

  postInstall = ''
    stage=$(mktemp -d)
    sh packaging/install.sh "$stage" "$out/bin/rougarou"
    cp -R "$stage/usr/." "$out/"
    cp -R "$stage/etc" "$out/"
    substituteInPlace "$out/share/wayland-sessions/rougarou.desktop" \
      --replace-fail 'Exec=rougarou' "Exec=$out/bin/rougarou"
    substituteInPlace "$out/etc/xdg/xdg-desktop-portal-wlr/Rougarou" \
      --replace-fail 'chooser_cmd=rougarou' "chooser_cmd=$out/bin/rougarou"
  '';

  postFixup = ''
    patchelf --add-rpath '${lib.makeLibraryPath runtimeLibraries}' "$out/bin/rougarou"
    wrapProgram "$out/bin/rougarou" \
      --prefix PATH : '${lib.makeBinPath runtimeTools}' \
      --prefix XDG_DATA_DIRS : "$out/share:${glib.getSchemaPath gsettings-desktop-schemas}" \
      --suffix XDG_DATA_DIRS : "${shared-mime-info}/share" \
      --set-default TZDIR "${tzdata}/share/zoneinfo"
  '';

  passthru.providedSessions = [ "rougarou" ];

  meta = {
    description = "Wayland compositor and desktop shell";
    homepage = "https://github.com/CodyWan1990/Rougarou";
    license = lib.licenses.mit;
    mainProgram = "rougarou";
    platforms = lib.platforms.linux;
  };
}
