#!/usr/bin/env bash
set -euo pipefail

# Builds a native macOS Installer Wizard (.pkg) with customizable checkboxes for:
#   - adobesucks.app + CLI symlink (required)
#   - Finder Quick Actions: Open, Merge, Nuke, Remove Locks (optional, checked by default)
#
# Usage: ./scripts/packaging/build_macos_pkg.sh <binary_path> <version> <out_pkg_path> [arch]

BINARY_PATH="$1"
VERSION="$2"
OUT_PKG="$3"
ARCH="${4:-arm64}"
if [[ "$ARCH" == "arm64" ]]; then
  HOST_ARCHS="arm64"
else
  HOST_ARCHS="x86_64,arm64"
fi
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

APP_STAGE="${WORK_DIR}/app_root/Applications/adobesucks.app"
ICONSET_DIR="${WORK_DIR}/AppIcon.iconset"
PKG_DIR="${WORK_DIR}/pkgs"
mkdir -p "${APP_STAGE}/Contents/MacOS" "${APP_STAGE}/Contents/Resources" "${ICONSET_DIR}" "${PKG_DIR}"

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

# 3. Core App + CLI component package
CORE_SCRIPTS="${WORK_DIR}/scripts_core"
mkdir -p "$CORE_SCRIPTS"
cat > "${CORE_SCRIPTS}/postinstall" <<'SH'
#!/bin/sh
set -e
APP="/Applications/adobesucks.app"
BIN="${APP}/Contents/MacOS/adobesucks"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP" || true
if [ -d "/opt/homebrew/bin" ]; then
  ln -sf "$BIN" /opt/homebrew/bin/adobesucks || true
fi
mkdir -p /usr/local/bin
ln -sf "$BIN" /usr/local/bin/adobesucks || true
exit 0
SH
chmod +x "${CORE_SCRIPTS}/postinstall"

pkgbuild \
  --root "${WORK_DIR}/app_root" \
  --scripts "$CORE_SCRIPTS" \
  --identifier "com.adobesucks.pkg.core" \
  --version "$VERSION" \
  --install-location "/" \
  "${PKG_DIR}/core.pkg" >/dev/null

# 4. Optional Finder Quick Action component packages (selectable checkboxes in Installer wizard!)
make_finder_pkg() {
  local id="$1"
  local flag="$2"
  local sdir="${WORK_DIR}/scripts_${id}"
  mkdir -p "$sdir"
  cat > "${sdir}/postinstall" <<SH
#!/bin/sh
CONSOLE_USER=\$(stat -f '%Su' /dev/console 2>/dev/null || echo "")
if [ -n "\$CONSOLE_USER" ] && [ "\$CONSOLE_USER" != "root" ]; then
  su - "\$CONSOLE_USER" -c "/Applications/adobesucks.app/Contents/MacOS/adobesucks install-explorer --${flag}" >/dev/null 2>&1 || true
fi
exit 0
SH
  chmod +x "${sdir}/postinstall"
  pkgbuild \
    --nopayload \
    --scripts "$sdir" \
    --identifier "com.adobesucks.pkg.finder.${id}" \
    --version "$VERSION" \
    "${PKG_DIR}/finder_${id}.pkg" >/dev/null
}

make_finder_pkg "open" "open"
make_finder_pkg "merge" "merge"
make_finder_pkg "nuke" "nuke"
make_finder_pkg "unlock" "unlock"

# 5. Distribution XML + Welcome HTML for the native Installer wizard
RES_DIR="${WORK_DIR}/resources"
mkdir -p "$RES_DIR"
cat > "${RES_DIR}/welcome.html" <<HTML
<!doctype html>
<html>
<head><meta charset="utf-8"><style>
body { font-family: -apple-system, BlinkMacSystemFont, sans-serif; font-size: 13px; line-height: 1.5; color: #222; }
h1 { font-size: 20px; margin-bottom: 8px; }
ul { padding-left: 18px; }
</style></head>
<body>
<h1>Welcome to adobesucks v${VERSION}</h1>
<p>This installer sets up <strong>adobesucks.app</strong> in <code>/Applications</code>, installs the <code>adobesucks</code> CLI onto your <code>PATH</code>, and registers PDF file associations.</p>
<p>Click <strong>Customize</strong> during installation to toggle macOS Finder right-click Quick Actions for PDF files (all actions automatically convert proprietary Adobe XFA XML forms to standard PDFs):</p>
<ul>
  <li>Open with adobesucks</li>
  <li>Merge PDFs with adobesucks</li>
  <li>Nuke PDF with adobesucks</li>
  <li>Remove Locks with adobesucks</li>
</ul>
</body>
</html>
HTML

cat > "${WORK_DIR}/distribution.xml" <<XML
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
    <title>adobesucks ${VERSION}</title>
    <welcome file="welcome.html"/>
    <options customize="allow" require-scripts="false" hostArchitectures="${HOST_ARCHS}"/>
    <choices-outline>
        <line choice="core"/>
        <line choice="finder_open"/>
        <line choice="finder_merge"/>
        <line choice="finder_nuke"/>
        <line choice="finder_unlock"/>
    </choices-outline>
    <choice id="core" title="adobesucks App &amp; CLI" description="Installs /Applications/adobesucks.app and the adobesucks command-line tool." enabled="false" selected="true">
        <pkg-ref id="com.adobesucks.pkg.core"/>
    </choice>
    <choice id="finder_open" title="Finder Quick Action: Open with adobesucks" description="Adds 'Open with adobesucks' to Finder's PDF Quick Actions (auto-converts Adobe XFA XML)." selected="true">
        <pkg-ref id="com.adobesucks.pkg.finder.open"/>
    </choice>
    <choice id="finder_merge" title="Finder Quick Action: Merge PDFs" description="Adds 'Merge PDFs with adobesucks' to Finder's PDF Quick Actions (auto-converts Adobe XFA XML)." selected="true">
        <pkg-ref id="com.adobesucks.pkg.finder.merge"/>
    </choice>
    <choice id="finder_nuke" title="Finder Quick Action: Nuke PDF" description="Adds 'Nuke PDF with adobesucks' to Finder's PDF Quick Actions (preserves signed signatures &amp; restores form fields)." selected="true">
        <pkg-ref id="com.adobesucks.pkg.finder.nuke"/>
    </choice>
    <choice id="finder_unlock" title="Finder Quick Action: Remove Locks" description="Adds 'Remove Locks with adobesucks' to Finder's PDF Quick Actions (strips DRM, DocMDP, UR3 &amp; read-only flags)." selected="true">
        <pkg-ref id="com.adobesucks.pkg.finder.unlock"/>
    </choice>
    <pkg-ref id="com.adobesucks.pkg.core" version="${VERSION}">core.pkg</pkg-ref>
    <pkg-ref id="com.adobesucks.pkg.finder.open" version="${VERSION}">finder_open.pkg</pkg-ref>
    <pkg-ref id="com.adobesucks.pkg.finder.merge" version="${VERSION}">finder_merge.pkg</pkg-ref>
    <pkg-ref id="com.adobesucks.pkg.finder.nuke" version="${VERSION}">finder_nuke.pkg</pkg-ref>
    <pkg-ref id="com.adobesucks.pkg.finder.unlock" version="${VERSION}">finder_unlock.pkg</pkg-ref>
</installer-gui-script>
XML

mkdir -p "$(dirname "$OUT_PKG")"
productbuild \
  --distribution "${WORK_DIR}/distribution.xml" \
  --resources "$RES_DIR" \
  --package-path "$PKG_DIR" \
  "$OUT_PKG" >/dev/null

echo "Built macOS installer wizard: $OUT_PKG"
