#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
APP_NAME="adobesucks"
APP_BUNDLE="/Applications/${APP_NAME}.app"
ICONSET_DIR="$(mktemp -d)/AppIcon.iconset"
trap 'rm -rf "$(dirname "$ICONSET_DIR")"' EXIT

# Optional non-interactive flags for Finder Quick Action PDF context-menu options:
#   --all-finder-actions     Enable all 4 Finder PDF Quick Actions without prompting
#   --no-finder-actions      Skip installing Finder PDF Quick Actions
#   --finder-open            Enable "Open with adobesucks"
#   --finder-merge           Enable "Merge PDFs with adobesucks"
#   --finder-nuke            Enable "Nuke PDF with adobesucks"
#   --finder-unlock          Enable "Remove Locks with adobesucks"
FINDER_MODE="prompt"
OPT_OPEN=0
OPT_MERGE=0
OPT_NUKE=0
OPT_UNLOCK=0

for arg in "$@"; do
  case "$arg" in
    --all-finder-actions)
      FINDER_MODE="flags"
      OPT_OPEN=1; OPT_MERGE=1; OPT_NUKE=1; OPT_UNLOCK=1
      ;;
    --no-finder-actions)
      FINDER_MODE="none"
      ;;
    --finder-open)
      FINDER_MODE="flags"; OPT_OPEN=1
      ;;
    --finder-merge)
      FINDER_MODE="flags"; OPT_MERGE=1
      ;;
    --finder-nuke)
      FINDER_MODE="flags"; OPT_NUKE=1
      ;;
    --finder-unlock)
      FINDER_MODE="flags"; OPT_UNLOCK=1
      ;;
    -h|--help)
      cat <<'HELP'
Usage: ./scripts/install_macos.sh [OPTIONS]

Builds and installs /Applications/adobesucks.app, links the `adobesucks` CLI onto PATH,
and optionally enables macOS Finder right-click Quick Actions for PDF files
(all actions automatically convert proprietary Adobe XFA XML forms to standard PDFs).

Options:
  --all-finder-actions   Enable all Finder PDF Quick Actions without prompting
  --no-finder-actions    Skip Finder PDF Quick Actions
  --finder-open          Enable "Open with adobesucks"
  --finder-merge         Enable "Merge PDFs with adobesucks"
  --finder-nuke          Enable "Nuke PDF with adobesucks"
  --finder-unlock        Enable "Remove Locks with adobesucks"
  -h, --help             Show this help
HELP
      exit 0
      ;;
    *)
      echo "Unknown option: $arg (use --help for usage)" >&2
      exit 1
      ;;
  esac
done

echo "==> Building release binary..."
cd "$REPO_ROOT"
cargo build --locked --release --bin "${APP_NAME}"

echo "==> Generating macOS AppIcon.icns from assets/logo.png..."
mkdir -p "$ICONSET_DIR"
SRC_PNG="${REPO_ROOT}/assets/logo.png"
for sz in 16 32 128 256 512; do
  sips -z "$sz" "$sz" "$SRC_PNG" --out "${ICONSET_DIR}/icon_${sz}x${sz}.png" >/dev/null
  sz2=$((sz * 2))
  sips -z "$sz2" "$sz2" "$SRC_PNG" --out "${ICONSET_DIR}/icon_${sz}x${sz}@2x.png" >/dev/null
done

echo "==> Assembling ${APP_BUNDLE}..."
rm -rf "$APP_BUNDLE"
mkdir -p "${APP_BUNDLE}/Contents/MacOS" "${APP_BUNDLE}/Contents/Resources"
cp "${TARGET_DIR}/release/${APP_NAME}" "${APP_BUNDLE}/Contents/MacOS/${APP_NAME}"
chmod +x "${APP_BUNDLE}/Contents/MacOS/${APP_NAME}"
iconutil -c icns "$ICONSET_DIR" -o "${APP_BUNDLE}/Contents/Resources/AppIcon.icns"

cat > "${APP_BUNDLE}/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>adobesucks</string>
    <key>CFBundleDisplayName</key>
    <string>adobesucks</string>
    <key>CFBundleIdentifier</key>
    <string>com.adobesucks.app</string>
    <key>CFBundleVersion</key>
    <string>0.1.0</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleExecutable</key>
    <string>adobesucks</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>PDF Document</string>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>com.adobe.pdf</string>
            </array>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>pdf</string>
                <string>PDF</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
PLIST

echo "==> Ad-hoc signing ${APP_BUNDLE}..."
codesign --force --deep --sign - "$APP_BUNDLE"

LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
if [[ -x "$LSREGISTER" ]]; then
  echo "==> Registering with macOS LaunchServices..."
  "$LSREGISTER" -f "$APP_BUNDLE" || true
fi

echo "==> Installing \`${APP_NAME}\` CLI onto PATH..."
"${APP_BUNDLE}/Contents/MacOS/${APP_NAME}" install-cli

ask_yes_no() {
  local prompt="$1"
  local reply=""
  read -r -p "${prompt} [Y/n]: " reply || true
  case "$reply" in
    [nN]|[nN][oO]) return 1 ;;
    *) return 0 ;;
  esac
}

if [[ "$FINDER_MODE" == "prompt" ]]; then
  if [[ -t 0 ]]; then
    echo ""
    echo "==> Finder Right-Click Quick Actions for PDF files"
    echo "    (All actions automatically convert Adobe XFA XML forms to standard PDFs)"
    ask_yes_no "    Enable 'Open with adobesucks'?" && OPT_OPEN=1 || OPT_OPEN=0
    ask_yes_no "    Enable 'Merge PDFs with adobesucks'?" && OPT_MERGE=1 || OPT_MERGE=0
    ask_yes_no "    Enable 'Nuke PDF with adobesucks'?" && OPT_NUKE=1 || OPT_NUKE=0
    ask_yes_no "    Enable 'Remove Locks with adobesucks'?" && OPT_UNLOCK=1 || OPT_UNLOCK=0
  else
    # Non-interactive shell without explicit flags: enable all by default.
    OPT_OPEN=1; OPT_MERGE=1; OPT_NUKE=1; OPT_UNLOCK=1
  fi
fi

if [[ "$FINDER_MODE" != "none" ]]; then
  EXPLORER_FLAGS=()
  [[ "$OPT_OPEN" -eq 1 ]] && EXPLORER_FLAGS+=(--open)
  [[ "$OPT_MERGE" -eq 1 ]] && EXPLORER_FLAGS+=(--merge)
  [[ "$OPT_NUKE" -eq 1 ]] && EXPLORER_FLAGS+=(--nuke)
  [[ "$OPT_UNLOCK" -eq 1 ]] && EXPLORER_FLAGS+=(--unlock)

  if [[ ${#EXPLORER_FLAGS[@]} -gt 0 ]]; then
    echo "==> Installing Finder Quick Actions..."
    "${APP_BUNDLE}/Contents/MacOS/${APP_NAME}" install-explorer "${EXPLORER_FLAGS[@]}"
  else
    echo "==> Skipping Finder Quick Actions (none selected)."
  fi
fi

echo "==> Done! Installed ${APP_BUNDLE}, registered PDF file association, and installed the \`${APP_NAME}\` CLI."
