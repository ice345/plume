#!/bin/bash
# 打包 Plume.app 與 dmg（M5-04）。
#
#   scripts/package-macos.sh        # → target/package/Plume.app、target/package/Plume-<版本>.dmg
#
# 簽名：預設 ad-hoc（"-"），自己測試用，不需要 Apple Developer 帳號：在這台 Mac 上直接打得開；
# 從網路下載的要在「系統設定 → 隱私權與安全性」按「強制打開」。
# PLUME_SIGN_IDENTITY 指定鑰匙圈裡的憑證：
#   - 自己建的程式碼簽署憑證：身分固定，重新編譯後系統權限（例如存取「文件」）不必重給；
#   - Developer ID Application：之後加上 hardened runtime 與公證（M5-04 的其餘部分）。
# 圖示：assets/icon-1024.png（scripts/icon.swift 畫的「雙羽」），這裡做成 icns。
# bundle ID 是暫定的，公開發佈前要定案（改了通知權限要重給）。
set -euo pipefail
cd "$(dirname "$0")/.."

IDENTITY="${PLUME_SIGN_IDENTITY:--}"
BUNDLE_ID="${PLUME_BUNDLE_ID:-app.plume.Plume}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
OUT=target/package
APP="$OUT/Plume.app"

echo "== 編譯 release（plume、plumed）"
cargo build --release -p plume-app -p plume-daemon

MINOS="$(otool -l target/release/plume | awk '/LC_BUILD_VERSION/{f=1} f&&/minos/{print $2; exit}')"

echo "== 組 ${APP}（版本 ${VERSION}，bundle ID ${BUNDLE_ID}，最低 macOS ${MINOS}）"
rm -rf target/package/Plume.app target/package/dmg
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/plume target/release/plumed "$APP/Contents/MacOS/"
cp THIRD_PARTY_LICENSES.txt "$APP/Contents/Resources/"
ICONSET="$OUT/Plume.iconset"
rm -rf "$ICONSET" && mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/icon-1024.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) assets/icon-1024.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Plume.icns"
rm -rf "$ICONSET"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key>
	<string>Plume</string>
	<key>CFBundleDisplayName</key>
	<string>Plume</string>
	<key>CFBundleIdentifier</key>
	<string>$BUNDLE_ID</string>
	<key>CFBundleExecutable</key>
	<string>plume</string>
	<key>CFBundleIconFile</key>
	<string>Plume</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$VERSION</string>
	<key>CFBundleVersion</key>
	<string>$VERSION</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleDevelopmentRegion</key>
	<string>zh_TW</string>
	<key>LSMinimumSystemVersion</key>
	<string>$MINOS</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.developer-tools</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSSupportsAutomaticGraphicsSwitching</key>
	<true/>
	<key>NSHumanReadableCopyright</key>
	<string>免費使用。第三方授權見 Contents/Resources/THIRD_PARTY_LICENSES.txt</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null

echo "== 簽名（${IDENTITY/#-/ad-hoc}）"
# 先簽裡面的 plumed，再簽整個 App（主程式與資源一起封進簽名）。
codesign --force --sign "$IDENTITY" --identifier "$BUNDLE_ID.plumed" "$APP/Contents/MacOS/plumed"
codesign --force --sign "$IDENTITY" "$APP"
codesign --verify --strict --verbose=1 "$APP"

echo "== 做 dmg"
mkdir -p "$OUT/dmg"
cp -R "$APP" "$OUT/dmg/"
ln -s /Applications "$OUT/dmg/Applications"
DMG="$OUT/Plume-$VERSION.dmg"
rm -f "$DMG"
hdiutil create -quiet -volname "Plume $VERSION" -srcfolder "$OUT/dmg" -fs HFS+ -format UDZO -ov "$DMG"
rm -rf target/package/dmg
if [ "$IDENTITY" != "-" ]; then
	codesign --force --sign "$IDENTITY" "$DMG"
fi

echo "完成：$APP"
echo "      ${DMG}（$(du -h "$DMG" | awk '{print $1}')）"
