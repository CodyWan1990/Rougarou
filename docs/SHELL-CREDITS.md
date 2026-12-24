# Credits

Rougarou is a Rust port of paw2 and paw2-shell by codywan-kenobi. The credits of paw2-shell follow.

paw2-shell is made possible by the work of many open-source projects and contributors.

## Based on Noctalia

paw2-shell began as a fork of [Noctalia](https://github.com/noctalia-dev/noctalia) v5.3.0 by noctalia-dev and its
contributors. The bars, panels, renderer, settings and most of the services are their work, used under the MIT License
(see [its license](../LICENSES/paw2-shell.txt)). If you enjoy this shell, please consider supporting the people who built its foundation:

- Star [noctalia-dev/noctalia](https://github.com/noctalia-dev/noctalia) on GitHub
- Donate through [Buy Me a Coffee](https://www.buymeacoffee.com/noctalia) or [Ko-fi](https://ko-fi.com/noctaliadev)

Please report paw2-shell bugs to paw2-shell, not to Noctalia. They don't maintain it.

## Screenshot tool

The screenshot tool is a port of the selector in [Revenant](https://github.com/CodyWan1990/Revenant) by CodyWan, used under the MIT License.

## Icons

- **[Tabler Icons](https://tabler.io/icons)** — Icon set used throughout the shell

## System Libraries

Provided by system packages at build time and linked dynamically where applicable:

- **[Wayland](https://wayland.freedesktop.org/)** (`wayland-client`, `wayland-protocols`, `wayland-egl`) — Display protocol
- **[Mesa / EGL / GLES2](https://www.mesa3d.org/)** (or **[libepoxy](https://github.com/anholt/libepoxy)** as fallback) — OpenGL ES context and dispatch
- **[Cairo](https://www.cairographics.org/)** — 2D graphics surface used for text and SVG rasterization
- **[Pango](https://pango.gnome.org/)** / **PangoCairo** — Text layout and shaping
- **[HarfBuzz](https://harfbuzz.github.io/)** — OpenType font metrics used for stable text alignment
- **[FreeType](https://freetype.org/)** — Font rasterization
- **[Fontconfig](https://www.fontconfig.org/)** — Font discovery
- **[librsvg](https://wiki.gnome.org/Projects/LibRsvg)** — SVG rendering (filters, clipPaths, masks)
- **[GLib / GObject / GIO](https://gitlab.gnome.org/GNOME/glib)** — Core utilities used by Pango/Cairo/librsvg
- **[libxkbcommon](https://xkbcommon.org/)** — Keyboard handling
- **[sdbus-c++](https://github.com/Kistler-Group/sdbus-cpp)** — D-Bus client bindings
- **[libsecret](https://gnome.pages.gitlab.gnome.org/libsecret/)** — Secret Service client for credential and encrypted-state persistence
- **[libsodium](https://doc.libsodium.org/)** — Cryptography for credential and encrypted-state persistence
- **[PipeWire](https://pipewire.org/)** — Audio capture and playback
- **[WirePlumber](https://pipewire.pages.freedesktop.org/wireplumber/)** — PipeWire mixer and default-node integration
- **[libsndfile](https://libsndfile.github.io/libsndfile/)** — UI sound effect decoding
- **[libcurl](https://curl.se/libcurl/)** — HTTP client
- **[libwebp](https://developers.google.com/speed/webp)** — WebP decoding and thumbnail/notification image encoding
- **[libjxl](https://github.com/libjxl/libjxl)** — JPEG XL decoding
- **[libqalculate](https://qalculate.github.io/)** — Calculator engine for the launcher (arithmetic, unit and currency conversion) (GPL-2.0-or-later)
- **[libxml2](https://gitlab.gnome.org/GNOME/libxml2)** — XML parser used to read CalDAV responses (MIT)
- **[libical](https://libical.github.io/libical/)** — iCalendar parsing for calendar events (MPL-2.0)
- **[md4c](https://github.com/mity/md4c)** — CommonMark parser used to render plugin README files (MIT)
- **[nlohmann/json](https://github.com/nlohmann/json)** — JSON for Modern C++ (MIT)
- **[stb](https://github.com/nothings/stb)** — Header-only image resizing and writing utilities (MIT / public domain)
- **[toml++](https://github.com/marzer/tomlplusplus)** — TOML parser (MIT)
- **[polkit](https://gitlab.freedesktop.org/polkit/polkit)** (`polkit-agent`, `polkit-gobject`) — Authentication agent
- **[Linux-PAM](https://github.com/linux-pam/linux-pam)** — Lockscreen authentication
- **[jemalloc](https://jemalloc.net/)** — Optional memory allocator used on glibc builds when detected

## Vendored Libraries

Bundled in `third_party/` and built from source:

- **[fzy](https://github.com/jhawthorn/fzy)** — Fuzzy matching algorithm used by the launcher, search pickers, and other shell ranking (MIT)
- **[Material Color Utilities](https://github.com/material-foundation/material-color-utilities)** — Material 3 palette generation (Apache-2.0)
- **[Wuffs](https://github.com/google/wuffs)** — Memory-safe image decoders (Apache-2.0)

## Palette Presets

The presets in `assets/palettes/` are built from each project's published colours:

- **[Tokyo Night](https://github.com/folke/tokyonight.nvim)** by folke — Storm, Moon and Day (Apache-2.0)
- **[Catppuccin](https://github.com/catppuccin/catppuccin)** — Macchiato, Frappé and Latte (MIT)
- **[Rosé Pine](https://github.com/rose-pine/rose-pine-theme)** — Moon and Dawn (MIT)
- **[Gruvbox Material](https://github.com/sainnhe/gruvbox-material)** by sainnhe (MIT)
- **[Everforest](https://github.com/sainnhe/everforest)** by sainnhe (MIT)
- **[Kanagawa](https://github.com/rebelot/kanagawa.nvim)** by rebelot — Dragon and Lotus (MIT)
- **[Solarized](https://github.com/altercation/solarized)** by Ethan Schoonover (MIT)
- **[Flexoki](https://github.com/kepano/flexoki)** by Steph Ango (MIT)
- **[Oxocarbon](https://github.com/nyoom-engineering/oxocarbon.nvim)** (MIT)
- **[One Dark / One Light](https://github.com/atom/atom)** from Atom (MIT)
- **[GitHub](https://github.com/primer/primitives)** from Primer (MIT)
- **[Tomorrow](https://github.com/chriskempson/tomorrow-theme)** by Chris Kempson (MIT)

## System Integration

External tools paw2-shell integrates with at runtime when present:

- **[ddcutil](https://www.ddcutil.com/)** — External display brightness control

## Special Thanks

- The **Wayland** community for building the future of Linux desktop graphics
- Everyone who has contributed to Noctalia and to paw2-shell

## License

paw2-shell is licensed under the MIT License. See [its license](../LICENSES/paw2-shell.txt) for details.

Each dependency listed above is governed by its own respective license. Please refer to their individual projects for licensing information.
