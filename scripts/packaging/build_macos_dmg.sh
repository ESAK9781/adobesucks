#!/usr/bin/env bash
set -euo pipefail

# Builds a compressed macOS disk image (.dmg) containing:
#   - adobesucks.app (with AppIcon.icns, PDF file associations, and ad-hoc signature)
#   - Applications symlink (standard drag-to-install)
#   - "Install CLI & Finder Actions.command" (optional 1-click setup for CLI + Finder Quick Actions)
#
# Usage: ./scripts/packaging/build_macos_dmg.sh <binary_path> <version> <out_dmg_path>

BINARY_PATH="$1"
VERSION="$2"
OUT_DMG="$3"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

DMG_STAGE="${WORK_DIR}/dmg_root"
APP_STAGE="${DMG_STAGE}/adobesucks.app"
ICONSET_DIR="${WORK_DIR}/AppIcon.iconset"
mkdir -p "${APP_STAGE}/Contents/MacOS" "${APP_STAGE}/Contents/Resources" "${ICONSET_DIR}"

# 1. Build AppIcon.icns from assets/logo.png
SRC_PNG="${REPO_ROOT}/assets/logo.png"
for sz in 16 32 128 256 512; do
  sips -z "$sz" "$sz" "$SRC_PNG" --out "${ICONSET_DIR}/icon_${sz}x${sz}.png" >/dev/null
  sz2=$((sz * 2))
  sips -z "$sz2" "$sz2" "$SRC_PNG" --out "${ICONSET_DIR}/icon_${sz}x${sz}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET_DIR" -o "${APP_STAGE}/Contents/Resources/AppIcon.icns"

# 2. Populate adobesucks.app
cp "$BINARY_PATH" "${APP_STAGE}/Contents/MacOS/adobesucks"
chmod +x "${APP_STAGE}/Contents/MacOS/adobesucks"

cat > "${APP_STAGE}/Contents/Info.plist" <<PLIST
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
    <string>${VERSION}</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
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

codesign --force --deep --sign - "$APP_STAGE"

# 3. Standard Applications drag-install symlink
ln -s /Applications "${DMG_STAGE}/Applications"

# 4. Optional 1-click CLI + Finder Quick Actions setup helper
cat > "${DMG_STAGE}/Install CLI & Finder Actions.command" <<'CMD'
#!/usr/bin/env bash
set -euo pipefail

APP="/Applications/adobesucks.app"
BIN="${APP}/Contents/MacOS/adobesucks"

if [[ ! -x "$BIN" ]]; then
  echo "Please drag adobesucks.app into Applications first, then run this again."
  read -r -p "Press Enter to close..." _
  exit 1
fi

echo "==> Registering adobesucks.app with LaunchServices..."
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP" || true

echo "==> Installing \`adobesucks\` CLI onto PATH..."
"$BIN" install-cli

ask_yes_no() {
  local reply=""
  read -r -p "$1 [Y/n]: " reply || true
  case "$reply" in
    [nN]|[nN][oO]) return 1 ;;
    *) return 0 ;;
  esac
}

echo ""
echo "==> Finder Right-Click Quick Actions for PDF files"
echo "    (All actions automatically convert Adobe XFA XML forms to standard PDFs)"
FLAGS=()
ask_yes_no "    Enable 'Open with adobesucks'?" && FLAGS+=(--open) || true
ask_yes_no "    Enable 'Merge PDFs with adobesucks'?" && FLAGS+=(--merge) || true
ask_yes_no "    Enable 'Nuke PDF with adobesucks'?" && FLAGS+=(--nuke) || true
ask_yes_no "    Enable 'Remove Locks with adobesucks'?" && FLAGS+=(--unlock) || true

if [[ ${#FLAGS[@]} -gt 0 ]]; then
  "$BIN" install-explorer "${FLAGS[@]}"
fi

echo ""
echo "==> Done! You can now launch adobesucks from Applications or your terminal."
read -r -p "Press Enter to close..." _
CMD
chmod +x "${DMG_STAGE}/Install CLI & Finder Actions.command"

# 5. Build compressed UDZO .dmg
mkdir -p "$(dirname "$OUT_DMG")"
rm -f "$OUT_DMG"
hdiutil create \
  -volname "adobesucks ${VERSION}" \
  -srcfolder "$DMG_STAGE" \
  -ov \
  -format UDZO \
  "$OUT_DMG" >/dev/null

echo "Built macOS disk image: $OUT_DMG"
