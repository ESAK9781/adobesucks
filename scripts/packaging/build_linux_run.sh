#!/usr/bin/env bash
set -euo pipefail

# Builds a self-extracting single-file Linux installer wizard (.run) with GUI (zenity/kdialog)
# and terminal fallback, plus checkboxes for file manager PDF context-menu actions.
#
# Usage: ./scripts/packaging/build_linux_run.sh <binary_path> <version> <out_run_path>

BINARY_PATH="$1"
VERSION="$2"
OUT_RUN="$3"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

STAGE="${WORK_DIR}/payload"
mkdir -p "$STAGE"
cp "$BINARY_PATH" "${STAGE}/adobesucks"
chmod +x "${STAGE}/adobesucks"
cp "${REPO_ROOT}/assets/logo.png" "${STAGE}/adobesucks.png"
cp "${REPO_ROOT}/README.md" "${STAGE}/README.md"

PAYLOAD_TGZ="${WORK_DIR}/payload.tar.gz"
tar -czf "$PAYLOAD_TGZ" -C "$STAGE" .

mkdir -p "$(dirname "$OUT_RUN")"
cat > "$OUT_RUN" <<'HEADER'
#!/usr/bin/env bash
set -euo pipefail

# adobesucks self-extracting Linux installer wizard
INSTALL_BIN="${HOME}/.local/bin"
INSTALL_APP="${HOME}/.local/share/applications"
INSTALL_ICON="${HOME}/.local/share/icons/hicolor/256x256/apps"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

ARCHIVE_LINE=$(awk '/^__ADOBESUCKS_PAYLOAD__$/ { print NR + 1; exit 0; }' "$0")
tail -n +"$ARCHIVE_LINE" "$0" | tar -xzf - -C "$TMP_DIR"

OPT_OPEN=1
OPT_MERGE=1
OPT_NUKE=1
OPT_UNLOCK=1

if [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]] && command -v zenity >/dev/null 2>&1; then
  SEL=$(zenity --list --checklist \
    --title="adobesucks Installer" \
    --text="Select file manager right-click PDF actions to enable (all auto-convert Adobe XFA XML):" \
    --width=520 --height=300 \
    --column="Enable" --column="ID" --column="Action" --hide-column=2 --print-column=2 \
    TRUE open "Open with adobesucks" \
    TRUE merge "Merge PDFs with adobesucks" \
    TRUE nuke "Nuke PDF with adobesucks" \
    TRUE unlock "Remove Locks with adobesucks" || echo "__CANCEL__")
  if [[ "$SEL" == "__CANCEL__" ]]; then
    exit 0
  fi
  OPT_OPEN=0; OPT_MERGE=0; OPT_NUKE=0; OPT_UNLOCK=0
  IFS='|' read -ra CHOSEN <<< "$SEL"
  for item in "${CHOSEN[@]}"; do
    case "$item" in
      open) OPT_OPEN=1 ;;
      merge) OPT_MERGE=1 ;;
      nuke) OPT_NUKE=1 ;;
      unlock) OPT_UNLOCK=1 ;;
    esac
  done
elif [[ -t 0 ]]; then
  echo "=== adobesucks Linux Installer ==="
  ask() {
    local reply=""
    read -r -p "$1 [Y/n]: " reply || true
    case "$reply" in [nN]|[nN][oO]) return 1 ;; *) return 0 ;; esac
  }
  ask "Enable file manager action: Open with adobesucks?" && OPT_OPEN=1 || OPT_OPEN=0
  ask "Enable file manager action: Merge PDFs with adobesucks?" && OPT_MERGE=1 || OPT_MERGE=0
  ask "Enable file manager action: Nuke PDF with adobesucks?" && OPT_NUKE=1 || OPT_NUKE=0
  ask "Enable file manager action: Remove Locks with adobesucks?" && OPT_UNLOCK=1 || OPT_UNLOCK=0
fi

mkdir -p "$INSTALL_BIN" "$INSTALL_APP" "$INSTALL_ICON"
cp "${TMP_DIR}/adobesucks" "${INSTALL_BIN}/adobesucks"
chmod +x "${INSTALL_BIN}/adobesucks"
cp "${TMP_DIR}/adobesucks.png" "${INSTALL_ICON}/adobesucks.png"

cat > "${INSTALL_APP}/adobesucks.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=adobesucks
Comment=Fast Native Rust PDF Editor & Adobe-Restriction Destroyer
Exec=${INSTALL_BIN}/adobesucks %F
Icon=adobesucks
Terminal=false
Categories=Office;Utility;
MimeType=application/pdf;
DESKTOP

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$INSTALL_APP" >/dev/null 2>&1 || true

FLAGS=()
[[ "$OPT_OPEN" -eq 1 ]] && FLAGS+=(--open)
[[ "$OPT_MERGE" -eq 1 ]] && FLAGS+=(--merge)
[[ "$OPT_NUKE" -eq 1 ]] && FLAGS+=(--nuke)
[[ "$OPT_UNLOCK" -eq 1 ]] && FLAGS+=(--unlock)
if [[ ${#FLAGS[@]} -gt 0 ]]; then
  "${INSTALL_BIN}/adobesucks" install-explorer "${FLAGS[@]}" >/dev/null 2>&1 || true
fi

MSG="Installed adobesucks to ${INSTALL_BIN}/adobesucks and registered desktop + file manager actions."
if [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]] && command -v zenity >/dev/null 2>&1; then
  zenity --info --title="adobesucks Installed" --text="$MSG" || true
else
  echo "$MSG"
fi
exit 0
__ADOBESUCKS_PAYLOAD__
HEADER

cat "$PAYLOAD_TGZ" >> "$OUT_RUN"
chmod +x "$OUT_RUN"
echo "Built Linux installer wizard: $OUT_RUN"
