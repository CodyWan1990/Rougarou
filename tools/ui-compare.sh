#!/usr/bin/env bash
# Capture the original paw2-shell and this port side by side in nested sessions.
# Usage: ui-compare.sh OUTDIR [--defaults] [--only ref|port] [--settings FILE] [--scale N] [surface ...]
# UI_COMPARE_SETUP names a script to run inside each session first, e.g. to start test clients.
# UI_COMPARE_CONFIG names a compositor config.toml for the sessions, e.g. to allow clipboard clients.
# A surface is a `msg` command line, e.g. "panel-open control-center audio"; "desktop" is the bare desktop.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
port=${ROUGAROU:-$here/target/release/rougarou}
original=${PAW2_SHELL:-/usr/bin/paw2-shell}

if [[ ${1-} == --drive ]]; then
    # Runs inside the nested session; the parent process is its compositor.
    label=$2 out=$3; shift 3
    compositor=$PPID
    trap 'kill "$compositor" 2>/dev/null || true' EXIT
    if [[ $label == ref ]]; then
        msg=("$original" msg)
        "$original" >"$out/ref.log" 2>&1 &
    else
        msg=("$port" msg)
    fi
    for _ in $(seq 50); do "${msg[@]}" status >/dev/null 2>&1 && break; sleep 0.2; done
    [[ -z ${UI_COMPARE_SETUP-} ]] || OUT=$out/$label.setup "$UI_COMPARE_SETUP"
    sleep 3
    for surface in "$@"; do
        name=${surface//[^a-zA-Z0-9]/-}
        if [[ $surface != desktop ]]; then
            read -ra words <<<"$surface"
            "${msg[@]}" "${words[@]}" || echo "$label: $surface failed" >&2
        fi
        sleep "${UI_COMPARE_DELAY:-2}"
        grim "$out/$name.$label.png" || echo "$label: capture of $surface failed" >&2
        "${msg[@]}" panel-close >/dev/null 2>&1 || true
        "${msg[@]}" settings-close >/dev/null 2>&1 || true
        sleep 0.6
    done
    exit
fi

out=${1:?output directory required}; shift
mkdir -p "$out"; out=$(cd "$out" && pwd)
settings=${PAW2_SHELL_STATE_HOME:-${XDG_STATE_HOME:-$HOME/.local/state}}/paw2-shell/settings.toml
labels=(ref port)
while [[ ${1-} == --* ]]; do
    case $1 in
        --defaults) settings= ;;
        --settings) settings=$2; shift ;;
        --scale) export ROUGAROU_NESTED_SCALE=$2; shift ;;
        --only) labels=("$2"); shift ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
    shift
done
[[ $# -gt 0 ]] || set -- desktop "panel-open control-center" "panel-open launcher" "panel-open session" settings-open

profile=$(mktemp -d)
trap 'rm -rf "$profile"' EXIT
for label in "${labels[@]}"; do
    # Both get the original's files; the port imports them on its first start.
    home=$profile/$label
    mkdir -p "$home/paw2-shell"
    touch "$home/paw2-shell/.setup-complete"
    # Drop everything that could write outside the profile, reach the network or act on the host.
    if [[ -n $settings && -f $settings ]]; then
        awk 'BEGIN { keep = 1 } /^[ \t]*\[+[a-z]/ { keep = $0 !~ /^[ \t]*\[+(theme\.templates|hooks|idle|calendar|location|weather)[].]/ } keep' \
            "$settings" >"$home/paw2-shell/settings.toml"
        themes=$(dirname "$settings")/themes.json
        [[ ! -f $themes ]] || cp "$themes" "$home/paw2-shell/themes.json"
    fi
    cat >>"$home/paw2-shell/settings.toml" <<'TOML'

[theme.templates]
enable_builtin_templates = false
builtin_ids = []
TOML
    [[ -z ${UI_COMPARE_CONFIG-} ]] || install -Dm644 "$UI_COMPARE_CONFIG" "$home/paw2/config.toml"
    command=("$port")
    [[ $label == ref ]] && command+=(compositor)
    env XDG_CONFIG_HOME="$home" XDG_STATE_HOME="$home/state" PAW2_SHELL_CONFIG_HOME="$home/config" \
        PAW2_SHELL_STATE_HOME="$home" GSETTINGS_BACKEND=memory \
        timeout "${UI_COMPARE_TIMEOUT:-180}" dbus-run-session -- \
        "${command[@]}" --nested "$here/tools/ui-compare.sh" --drive "$label" "$out" "$@" \
        >"$out/$label.session.log" 2>&1 || true &
done
wait

for ref in "$out"/*.ref.png; do
    other=${ref%.ref.png}.port.png
    [[ -f $ref && -f $other ]] || continue
    compare -metric AE -fuzz 8% "$ref" "$other" "${ref%.ref.png}.diff.png" 2>&1 | sed "s|^|$(basename "${ref%.ref.png}"): |" || true
    echo
done
