#!/usr/bin/env bash
# Install Syzygy (Rust/iced). Builds as you; only the file copy runs as root (via pkexec).
#
#   ./install.sh              system-wide: /usr/local/bin, app grid entry, icon
#   ./install.sh --user       per-user: ~/.local/bin and ~/.local/share (no root at all)
#   ./install.sh --uninstall  remove it again (add --user for a per-user install)
#   ./install.sh --run        launch after installing
#
# Settings in ~/.config/syzygy are always kept.
set -euo pipefail

HERE="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
WORKSPACE="$(cd "$HERE/.." && pwd)"
MODE=system; ACTION=install; RUN=0; ROOT_PHASE=""; STAGE=""
while (($#)); do
    a="$1"; shift
    case "$a" in
        --stage) STAGE="${1:?--stage needs a path}"; shift ;;
        --user) MODE=user ;;
        --uninstall) ACTION=uninstall ;;
        --run) RUN=1 ;;
        --root-phase) ROOT_PHASE=1 ;;
        -h|--help) sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "Unknown argument: $a" >&2; exit 1 ;;
    esac
done

if [[ $MODE == user ]]; then
    BINDIR="${HOME}/.local/bin"; DATADIR="${XDG_DATA_HOME:-$HOME/.local/share}"
else
    BINDIR=/usr/local/bin; DATADIR=/usr/local/share
fi
APPS="$DATADIR/applications"; ICONS="$DATADIR/icons/hicolor/scalable/apps"

install_files() {   # $1 = built binary
    install -d "$BINDIR" "$APPS" "$ICONS"
    # An old Python install owns this name: keep it as a fallback launcher.
    if [[ -f "$BINDIR/syzygy" ]] && grep -q "/opt/syzygy/venv" "$BINDIR/syzygy" 2>/dev/null; then
        mv -f "$BINDIR/syzygy" "$BINDIR/syzygy-python"
        echo "   Kept the old Python launcher as syzygy-python"
    fi
    install -m 755 "$1" "$BINDIR/.syzygy.new" && mv -f "$BINDIR/.syzygy.new" "$BINDIR/syzygy"
    install -m 755 "$HERE/syzygy-self-update" "$BINDIR/syzygy-self-update"
    sed "s|^Exec=.*|Exec=$BINDIR/syzygy|" "$HERE/syzygy.desktop" > "$APPS/syzygy.desktop"
    chmod 644 "$APPS/syzygy.desktop"
    install -m 644 "$HERE/syzygy.svg" "$ICONS/syzygy.svg"
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" 2>/dev/null || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$DATADIR/icons/hicolor" 2>/dev/null || true
}

remove_files() {
    rm -f "$BINDIR/syzygy" "$BINDIR/syzygy-self-update" "$APPS/syzygy.desktop" "$ICONS/syzygy.svg"
    if [[ -f "$BINDIR/syzygy-python" ]]; then mv -f "$BINDIR/syzygy-python" "$BINDIR/syzygy"; echo "   Restored the Python launcher"; fi
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" 2>/dev/null || true
}

# Re-entered through pkexec: nothing but the file copy/removal happens here.
if [[ -n $ROOT_PHASE ]]; then
    [[ $EUID -eq 0 ]] || { echo "root phase must run through pkexec" >&2; exit 1; }
    if [[ $ACTION == install ]]; then install_files "${STAGE:?}"; else remove_files; fi
    exit 0
fi

as_root() {
    if [[ $MODE == user || $EUID -eq 0 ]]; then "$@"; else
        command -v pkexec >/dev/null 2>&1 || { echo "pkexec not found (sudo dnf install polkit)" >&2; exit 1; }
        pkexec "$@"
    fi
}

if [[ $ACTION == uninstall ]]; then
    echo "==> Removing Syzygy from $BINDIR"
    if [[ $MODE == user ]]; then remove_files; else as_root "$HERE/install.sh" --uninstall --root-phase; fi
    echo "✔  Removed (settings in ~/.config/syzygy were kept)"; exit 0
fi

command -v cargo >/dev/null 2>&1 || PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null 2>&1 || { echo "cargo not found – sudo dnf install cargo" >&2; exit 1; }
echo "==> Building Syzygy (release)"
( cd "$WORKSPACE" && cargo build --release --locked -p syzygy-app )
BIN="$WORKSPACE/target/release/syzygy"
[[ -x $BIN ]] || { echo "Build finished but $BIN is missing" >&2; exit 1; }

echo "==> Installing into $BINDIR"
if [[ $MODE == user ]]; then install_files "$BIN"; else
    as_root "$HERE/install.sh" --root-phase --stage "$BIN"
fi
echo "✔  Syzygy installed. Launch it from your app launcher or run: syzygy"
[[ ":$PATH:" == *":$BINDIR:"* ]] || echo "!  $BINDIR is not on your PATH"
(( RUN )) && exec "$BINDIR/syzygy"
exit 0
