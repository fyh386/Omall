#!/usr/bin/env bash
# 在 macOS 上构建 omall.app，做 ad-hoc 签名并打成 dmg（无需 Apple 开发者证书）。
# 用法：bash assets/macos/package_dmg.sh [target-triple]
#   target-triple 默认取当前主机目标，例如 aarch64-apple-darwin / x86_64-apple-darwin。
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "此脚本只能在 macOS 上运行（需要 codesign / hdiutil / iconutil）" >&2
  exit 1
fi

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

TARGET="${1:-$(rustc -vV | awk '/host:/ {print $2}')}"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)"
case "$TARGET" in
  aarch64-apple-darwin) ARCH="arm64" ;;
  x86_64-apple-darwin) ARCH="x64" ;;
  *) ARCH="$TARGET" ;;
esac

rustup target add "$TARGET" >/dev/null
cargo build --release --target "$TARGET"
BIN="$ROOT/target/$TARGET/release/omall"
if [[ ! -f "$BIN" ]]; then
  echo "未找到构建产物：$BIN" >&2
  exit 1
fi

DIST="$ROOT/dist"
APP="$DIST/omall.app"
rm -rf "$APP" "$DIST/dmg" "$DIST/omall.iconset"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/Frameworks"
cp "$BIN" "$APP/Contents/MacOS/omall"
chmod +x "$APP/Contents/MacOS/omall"

sed "s/__VERSION__/$VERSION/g" assets/macos/Info.plist > "$APP/Contents/Info.plist"

# 图标：由 256px PNG 生成 iconset 再合成 icns
ICON_PNG="$ROOT/assets/omall-icon-256.png"
if [[ -f "$ICON_PNG" ]] && command -v sips >/dev/null && command -v iconutil >/dev/null; then
  ICONSET="$DIST/omall.iconset"
  mkdir -p "$ICONSET"
  while read -r size name; do
    sips -z "$size" "$size" "$ICON_PNG" --out "$ICONSET/$name" >/dev/null
  done <<'SIZES'
16 icon_16x16.png
32 icon_16x16@2x.png
32 icon_32x32.png
64 icon_32x32@2x.png
128 icon_128x128.png
256 icon_128x128@2x.png
256 icon_256x256.png
512 icon_256x256@2x.png
512 icon_512x512.png
1024 icon_512x512@2x.png
SIZES
  iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/omall.icns"
fi

# 可选：把本机 libmpv.dylib 放进包内 Frameworks（omall 会从 ../Frameworks 加载）
MPV_SRC="${OMALL_MPV_DYLIB:-}"
if [[ -z "$MPV_SRC" ]]; then
  for cand in /opt/homebrew/lib/libmpv.dylib /usr/local/lib/libmpv.dylib; do
    if [[ -f "$cand" ]]; then
      MPV_SRC="$cand"
      break
    fi
  done
fi
if [[ -n "$MPV_SRC" && -f "$MPV_SRC" ]]; then
  cp "$MPV_SRC" "$APP/Contents/Frameworks/libmpv.dylib"
  echo "已附带 $(basename "$MPV_SRC")（若其依赖 Homebrew 中其他动态库，目标机需具备相同路径）"
else
  echo "未找到 libmpv.dylib：媒体播放依赖目标机自行安装 mpv（brew install mpv）或 OMALL_MPV_DLL"
fi

# ad-hoc 签名（无需证书）：先签包内可执行文件，再签整个 app
while IFS= read -r -d '' f; do
  codesign --force --sign - "$f"
done < <(find "$APP/Contents" -type f \( -name "*.dylib" -o -name "omall" \) -print0)
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

# 生成 dmg：应用 + Applications 便捷入口
STAGE="$DIST/dmg"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
DMG="$DIST/omall-${VERSION}-macos-${ARCH}.dmg"
rm -f "$DMG" "$DMG.sha256"
hdiutil create -volname "omall" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
codesign --force --sign - "$DMG"
shasum -a 256 "$DMG" | tee "$DMG.sha256"
echo "已生成：$DMG"
