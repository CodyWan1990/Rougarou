%global debug_package %{nil}

Name:           rougarou
Version:        0.2.0~alpha1.3
Release:        1%{?dist}
Summary:        Rougarou Wayland desktop
License:        MIT AND Apache-2.0 AND BSD-3-Clause AND ISC AND OFL-1.1 AND Zlib
URL:            https://github.com/CodyWan1990/Rougarou
Source0:        %{name}-%{version}.tar.gz
# Both come from srpm.sh.
Source1:        %{name}-%{version}-vendor.tar.xz

BuildRequires:  cargo
BuildRequires:  gcc
BuildRequires:  pkgconf-pkg-config
BuildRequires:  systemd-rpm-macros
BuildRequires:  libdisplay-info-devel
BuildRequires:  libglvnd-devel
BuildRequires:  libinput-devel
BuildRequires:  libseat-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  mesa-libgbm-devel
BuildRequires:  systemd-devel
BuildRequires:  wayland-devel


BuildRequires:  cairo-devel
BuildRequires:  librsvg2-devel
BuildRequires:  gdk-pixbuf2-devel
# The tests sign in through real PAM modules.
BuildRequires:  pam
BuildRequires:  pam-devel
BuildRequires:  pango-devel
BuildRequires:  harfbuzz-devel
BuildRequires:  glib2-devel
# The lock screen asks the "login" PAM service, which util-linux owns.
Requires:       util-linux
# Asks for passwords through polkit's own helper.
Requires:       polkit
Requires:       gnome-keyring
Requires:       gnome-keyring-pam
Requires:       xdg-desktop-portal
Requires:       xdg-desktop-portal-gtk
Requires:       xdg-desktop-portal-wlr
Requires:       xorg-x11-server-Xwayland
Recommends:     wireplumber
Recommends:     brightnessctl
Suggests:       NetworkManager
Suggests:       bluez
Recommends:     /usr/bin/pactl
Recommends:     /usr/bin/pw-record
Recommends:     /usr/bin/pw-play
Recommends:     sound-theme-freedesktop
Recommends:     /usr/bin/curl
Recommends:     /usr/bin/ffmpeg
Recommends:     udisks2
Suggests:       ddcutil
Suggests:       ModemManager
Suggests:       cups-client
Suggests:       upower
# Finds network printers by their .local names.
Recommends:     (nss-mdns if cups)
# Without its firmware an adapter does not start.
Recommends:     (atheros-firmware if NetworkManager-wifi)
Recommends:     (brcmfmac-firmware if NetworkManager-wifi)
Recommends:     (iwlbluetooth-firmware if NetworkManager-wifi)
Recommends:     (iwlwifi-mld-firmware if NetworkManager-wifi)
Recommends:     (iwlwifi-mvm-firmware if NetworkManager-wifi)
Recommends:     (mt7xxx-firmware if NetworkManager-wifi)
Recommends:     (realtek-firmware if NetworkManager-wifi)
Suggests:       kitty

%description
A Wayland compositor and desktop shell in one program, with a login session.

%prep
%autosetup -a 1

%build
cargo build --release --locked --offline

%check
cargo test --release --locked --offline

%install
sh packaging/install.sh "%{buildroot}"

%files
%{_bindir}/rougarou
%{_datadir}/rougarou/
%{_datadir}/wayland-sessions/rougarou.desktop
%{_datadir}/xdg-desktop-portal/rougarou-portals.conf
%dir %{_sysconfdir}/xdg/xdg-desktop-portal-wlr
%config(noreplace) %{_sysconfdir}/xdg/xdg-desktop-portal-wlr/Rougarou
%{_userunitdir}/rougarou-session.target
%{_datadir}/icons/hicolor/*/apps/rougarou.png
%{_datadir}/doc/rougarou/
%{_datadir}/licenses/rougarou/
