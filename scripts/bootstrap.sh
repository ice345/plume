#!/usr/bin/env bash
# 準備專案內的工具鏈，不動系統環境：
#   1. Zig 0.17.x（libghostty-vt 1.x 需要）
#   2. libghostty-vt 1.0.2 官方原始碼包與依賴包（校驗 SHA-256），套用 scripts/patches/*.diff，離線編譯到 .tools/ghostty-vt
# Rust 綁定（libghostty-rs）透過 .cargo/config.toml 的 GHOSTTY_DIR 連結這份官方穩定 ABI 的靜態庫。
# 用法：scripts/bootstrap.sh
# CI 或已自備 Zig 0.17：PLUME_ZIG=zig scripts/bootstrap.sh（跳過下載，Windows 一律用這個方式）
set -euo pipefail

ZIG_VERSION="0.17.1"
VT_VERSION="1.0.2"
VT_SHA="1dcafa8a3357f3a6bbf4f2696e61de611400c5469518716793dfffd35f008b3e"
VT_DEPS_SHA="c56156dbea82fdf71f13bf0d704cdf4393b6a04208d7f9691e0d7f60c7f9ca4d"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TOOLS="$ROOT/.tools"
mkdir -p "$TOOLS/bin" "$TOOLS/src"

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

fetch() { # url dest sha256
  if [ ! -f "$2" ]; then
    curl -fL --retry 3 -C - --progress-bar "$1" -o "$2.part"
    mv "$2.part" "$2"
  fi
  [ "$(sha256 "$2")" = "$3" ] || { echo "SHA-256 不符：$2" >&2; rm -f "$2"; exit 1; }
}

# 1. Zig
if [ -n "${PLUME_ZIG:-}" ]; then
  ZIG="$(command -v "$PLUME_ZIG")"
else
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64)  KEY="aarch64-macos"; ZIG_SHA="75f1bc7a1e9852f17ec9a0c1895f767c4ec56d46bc8a834920eece1d0359dd8d" ;;
    Darwin-x86_64) KEY="x86_64-macos";  ZIG_SHA="9af07b20319fbd0c92ee46ad23e81d6a782b1aaea2cfb8dcbff35f1d2c7ddbb7" ;;
    Linux-x86_64)  KEY="x86_64-linux";  ZIG_SHA="3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a" ;;
    *) echo "bootstrap.sh: 這個平臺請自備 Zig $ZIG_VERSION 並設定 PLUME_ZIG" >&2; exit 1 ;;
  esac
  ZIG_DIR="$TOOLS/zig-$KEY-$ZIG_VERSION"
  if [ ! -x "$ZIG_DIR/zig" ]; then
    fetch "https://ziglang.org/download/$ZIG_VERSION/zig-$KEY-$ZIG_VERSION.tar.xz" "$TOOLS/zig-$KEY-$ZIG_VERSION.tar.xz" "$ZIG_SHA"
    tar -xJf "$TOOLS/zig-$KEY-$ZIG_VERSION.tar.xz" -C "$TOOLS"
    rm -f "$TOOLS/zig-$KEY-$ZIG_VERSION.tar.xz"
  fi
  ln -sf "$ZIG_DIR/zig" "$TOOLS/bin/zig"
  ZIG="$TOOLS/bin/zig"
fi
echo "zig $("$ZIG" version)"

# 2. 補丁：修正上游缺陷，說明見 docs/upstream/libghostty-patches.md。版本或補丁一變就重新編譯。
PATCHES=("$ROOT"/scripts/patches/*.diff)
STAMP="$VT_VERSION"
for p in "${PATCHES[@]}"; do STAMP="$STAMP+$(sha256 "$p" | cut -c1-12)"; done

# 3. libghostty-vt 官方原始碼包與依賴包（見 PACKAGING-LIBGHOSTTY.md）。編譯不連網（--system 指向依賴包），
#    用全新的空快取（Zig 0.17 的快取裡若有套件壓縮檔會讓建置崩潰）。
VT_BASE="https://release.files.ghostty.org/libghostty-vt/$VT_VERSION"
VT_SRC="$TOOLS/src/libghostty-vt-$VT_VERSION"
VT_DEPS="$TOOLS/src/libghostty-vt-$VT_VERSION-deps"
PREFIX="$TOOLS/ghostty-vt"
if [ ! -f "$PREFIX/.version" ] || [ "$(cat "$PREFIX/.version")" != "$STAMP" ]; then
  fetch "$VT_BASE/libghostty-vt-$VT_VERSION.tar.gz" "$TOOLS/src/libghostty-vt-$VT_VERSION.tar.gz" "$VT_SHA"
  if [ ! -d "$VT_DEPS" ]; then
    fetch "$VT_BASE/libghostty-vt-$VT_VERSION-deps.tar.gz" "$TOOLS/src/libghostty-vt-$VT_VERSION-deps.tar.gz" "$VT_DEPS_SHA"
    tar -xzf "$TOOLS/src/libghostty-vt-$VT_VERSION-deps.tar.gz" -C "$TOOLS/src"
  fi
  rm -rf "$PREFIX" "$TOOLS/zig-build-cache" "$VT_SRC"
  tar -xzf "$TOOLS/src/libghostty-vt-$VT_VERSION.tar.gz" -C "$TOOLS/src"
  for p in "${PATCHES[@]}"; do
    echo "套用補丁 $(basename "$p")"
    patch -p1 --forward --quiet -d "$VT_SRC" < "$p"
  done
  (cd "$VT_SRC" && ZIG_GLOBAL_CACHE_DIR="$TOOLS/zig-build-cache" "$ZIG" build \
    --prefix "$PREFIX" \
    --system "$VT_DEPS" \
    -Doptimize=ReleaseFast \
    -Dcpu=baseline)
  rm -rf "$TOOLS/zig-build-cache" "$VT_SRC/.zig-cache"
  echo "$STAMP" > "$PREFIX/.version"
  # rustc 會把靜態庫打包進 libghostty-vt-sys 的 rlib：換了庫就要讓它重編，否則連結的還是舊的。
  if command -v cargo >/dev/null && [ -d "$ROOT/target" ]; then
    (cd "$ROOT" && cargo clean -q -p libghostty-vt-sys && cargo clean -q --release -p libghostty-vt-sys) || true
  fi
fi
echo "libghostty-vt $STAMP → $PREFIX"
ls "$PREFIX/lib"
