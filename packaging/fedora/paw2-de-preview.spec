%global debug_package %{nil}

Name:           paw2-de-preview
Version:        1.1.0
Release:        7%{?dist}
Summary:        Preview of the integrated Paw2 Wayland desktop
License:        MIT AND OFL-1.1
URL:            https://github.com/CodyWan1990/paw2
Source0:        %{name}-%{version}.tar.gz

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
BuildRequires:  pango-devel
BuildRequires:  harfbuzz-devel
BuildRequires:  glib2-devel
Requires:       xorg-x11-server-Xwayland
Recommends:     wireplumber
Recommends:     brightnessctl
Suggests:       NetworkManager
Suggests:       bluez
Recommends:     /usr/bin/pactl
Recommends:     /usr/bin/pw-record
Recommends:     /usr/bin/curl
Suggests:       upower
Suggests:       kitty

%description
An isolated preview of the Rust Paw2 compositor and desktop shell.

%prep
%autosetup

%build
cargo build --release --locked

%check
cargo test --release --locked

%install
sh packaging/install-preview.sh "%{buildroot}"

%files
%{_bindir}/paw-MAX
%{_bindir}/paw2-preview
/usr/lib/paw2-de-preview/
%{_datadir}/paw2-de-preview/
%{_datadir}/icons/hicolor/scalable/apps/paw2-preview.svg
%{_datadir}/doc/paw2-de-preview/
%{_datadir}/licenses/paw2-de-preview/
