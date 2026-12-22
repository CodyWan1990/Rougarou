#!/usr/bin/env bash
set -euo pipefail

GTK_IMPORT='@import url("paw2-shell.css");'

theme_exists() {
    local name="$1"
    local -a paths=(
        "$HOME/.themes"
        "${XDG_DATA_HOME:-$HOME/.local/share}/themes"
        /usr/share/themes
        /usr/local/share/themes
    )
    if [ -n "${XDG_DATA_DIRS:-}" ]; then
        IFS=':' read -ra xdg_dirs <<< "$XDG_DATA_DIRS"
        for dir in "${xdg_dirs[@]}"; do
            [ -n "$dir" ] && paths+=("$dir/themes")
        done
    fi
    for base in "${paths[@]}"; do
        [ -d "$base/$name" ] && return 0
    done
    return 1
}

ensure_gtk_css_import() {
    local gtk_css="$1" colors_file="$2" label="$3"

    if [ ! -f "$colors_file" ]; then
        echo "Error: $label paw2-shell.css not found at $colors_file" >&2
        return 1
    fi

    if [ -e "$gtk_css" ] || [ -L "$gtk_css" ]; then
        local content
        content=$(cat "$gtk_css")
        if [[ "$content" == *"paw2-shell.css"* ]] && [[ "$content" == *"@import"* ]]; then
            return 0
        fi
        local target="$gtk_css"
        if [ -L "$gtk_css" ]; then
            local resolved
            resolved=$(readlink -f "$gtk_css")
            if [ -w "$resolved" ]; then
                target="$resolved"
            else
                # Read-only symlink (e.g. NixOS): convert to a local file
                rm "$gtk_css"
            fi
        fi
        printf '%s\n\n%s\n' "$content" "$GTK_IMPORT" > "$target"
        echo "Appended $label paw2-shell.css import to gtk.css"
    else
        printf '%s\n' "$GTK_IMPORT" > "$gtk_css"
        echo "Created $label gtk.css with paw2-shell.css import"
    fi
}

SHIM_MARK='/* paw2-shell gtk3 shim: written by gtk/apply.sh, removed by gtk/undo-gtk3.sh */'

# The real (non-shim) directory of an installed GTK3 theme, or nothing.
system_theme_dir() {
    local name="$1" data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    local -a paths=(/usr/share/themes /usr/local/share/themes)
    if [ -n "${XDG_DATA_DIRS:-}" ]; then
        IFS=':' read -ra xdg_dirs <<< "$XDG_DATA_DIRS"
        for dir in "${xdg_dirs[@]}"; do
            [ -n "$dir" ] && [ "$dir" != "$data_home" ] && paths+=("$dir/themes")
        done
    fi
    for base in "${paths[@]}"; do
        if [ -f "$base/$name/gtk-3.0/gtk.css" ]; then
            echo "$base/$name"
            return 0
        fi
    done
    return 1
}

# GTK3 reads ~/.config/gtk-3.0/gtk.css once, at startup, but re-reads a theme's own files whenever the theme
# name changes. A same-named theme in XDG_DATA_HOME (searched before /usr/share) that imports the real adw-gtk3
# and then paw2-shell.css therefore lets running GTK3 apps pick up new colours. Returns 1 if adw-gtk3 is missing.
write_gtk3_theme_shims() {
    local colors_file="$1" data_home="${XDG_DATA_HOME:-$HOME/.local/share}" wrote=false name real file
    for name in adw-gtk3 adw-gtk3-dark; do
        real=$(system_theme_dir "$name") || continue
        mkdir -p "$data_home/themes/$name/gtk-3.0"
        for file in gtk.css gtk-dark.css; do
            [ -f "$real/gtk-3.0/$file" ] || continue
            printf '%s\n@import url("file://%s");\n@import url("file://%s");\n' \
                "$SHIM_MARK" "$real/gtk-3.0/$file" "$colors_file" > "$data_home/themes/$name/gtk-3.0/$file"
        done
        wrote=true
    done
    [ "$wrote" = "true" ]
}

# With the shims in place the gtk.css import must go: GTK3 keeps its startup copy at a higher priority than the
# theme, which would pin the old colours.
remove_gtk3_css_import() {
    local gtk_css="$1"
    [ -f "$gtk_css" ] || return 0
    local resolved
    resolved=$(readlink -f "$gtk_css")
    [ -w "$resolved" ] || return 0
    local tmp_file
    tmp_file="$(mktemp "${resolved}.tmp.XXXXXX")"
    awk '!/^[[:space:]]*@import[[:space:]]+url\("paw2-shell\.css"\);[[:space:]]*$/' "$resolved" > "$tmp_file"
    if cmp -s "$resolved" "$tmp_file"; then
        rm -f "$tmp_file"
    else
        cat "$tmp_file" > "$resolved"
        rm -f "$tmp_file"
        echo "Moved GTK3 paw2-shell.css import into the adw-gtk3 theme shim"
    fi
}

# The color-scheme preference is owned by paw2-shell's [theme].sync_color_scheme; this script only
# selects the matching adw-gtk3 variant.
sync_gtk_theme() {
    local mode="$1"
    local target_theme
    [ "$mode" = "light" ] && target_theme="adw-gtk3" || target_theme="adw-gtk3-dark"

    if ! theme_exists "$target_theme"; then
        echo "Theme '$target_theme' not found, skipping GTK theme set"
        return
    fi

    # Running GTK3 apps re-read gtk.css only when the theme name changes; setting the same name is a no-op, so
    # flip through Adwaita first or they keep the colours they started with.
    if command -v gsettings >/dev/null \
            && [[ "$(gsettings list-schemas 2>/dev/null || true)" == *"org.gnome.desktop.interface"* ]]; then
        if [ "$(gsettings get org.gnome.desktop.interface gtk-theme 2>/dev/null)" = "'$target_theme'" ]; then
            gsettings set org.gnome.desktop.interface gtk-theme Adwaita || true
        fi
        gsettings set org.gnome.desktop.interface gtk-theme "$target_theme" \
            || echo "Error running gsettings set gtk-theme" >&2
    elif command -v dconf >/dev/null; then
        if [ "$(dconf read /org/gnome/desktop/interface/gtk-theme 2>/dev/null)" = "'$target_theme'" ]; then
            dconf write /org/gnome/desktop/interface/gtk-theme "'Adwaita'" || true
        fi
        dconf write /org/gnome/desktop/interface/gtk-theme "'$target_theme'" \
            || echo "Error running dconf write gtk-theme" >&2
    else
        echo "No gsettings or dconf found, skip GTK theme set"
    fi
}

main() {
    if [ $# -ne 1 ] || { [ "$1" != "dark" ] && [ "$1" != "light" ]; }; then
        echo "Usage: apply.sh (dark|light)" >&2
        exit 1
    fi
    local mode="$1"

    local config_dir="${XDG_CONFIG_HOME:-$HOME/.config}"

    if [ ! -d "$config_dir" ]; then
        echo "Error: Config directory not found: $config_dir" >&2
        exit 1
    fi

    mkdir -p "$config_dir/gtk-3.0" "$config_dir/gtk-4.0"

    local gtk3_ok=true gtk4_ok=true
    local gtk3_colors="$config_dir/gtk-3.0/paw2-shell.css"
    if [ ! -f "$gtk3_colors" ]; then
        echo "Error: GTK3 paw2-shell.css not found at $gtk3_colors" >&2
        gtk3_ok=false
    elif write_gtk3_theme_shims "$gtk3_colors"; then
        remove_gtk3_css_import "$config_dir/gtk-3.0/gtk.css"
    elif ! ensure_gtk_css_import "$config_dir/gtk-3.0/gtk.css" "$gtk3_colors" "GTK3"; then
        # No adw-gtk3 installed: colours still apply, just at app start.
        gtk3_ok=false
    fi
    if ! ensure_gtk_css_import \
            "$config_dir/gtk-4.0/gtk.css" "$config_dir/gtk-4.0/paw2-shell.css" "GTK4"; then
        gtk4_ok=false
    fi

    [ "$gtk3_ok" = "true" ] && echo "GTK3 colors applied successfully"
    [ "$gtk4_ok" = "true" ] && echo "GTK4 colors applied successfully"

    if [ "$gtk3_ok" = "true" ] && [ "$gtk4_ok" = "true" ]; then
        sync_gtk_theme "$mode"
    else
        exit 1
    fi
}

main "$@"
