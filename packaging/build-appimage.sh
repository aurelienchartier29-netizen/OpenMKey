#!/usr/bin/env bash
# Build OpenMKey-x86_64.AppImage.
#
# Requirements: rustup/cargo, `pip install ziglang cargo-zigbuild` (to target an old glibc),
# ImageMagick (`convert`) for the PNG icon. appimagetool and the static type2 runtime are
# downloaded automatically.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
GLIBC=${GLIBC:-2.17}
TARGET=x86_64-unknown-linux-gnu
TOOLS=${TOOLS:-$ROOT/target/appimage-tools}
APPDIR=$ROOT/target/OpenMKey.AppDir
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)

mkdir -p "$TOOLS"
if [ ! -x "$TOOLS/appimagetool" ]; then
  curl -fsSL -o "$TOOLS/appimagetool" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  curl -fsSL -o "$TOOLS/runtime-x86_64" https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64
  chmod +x "$TOOLS/appimagetool"
fi

# Neutral paths in the binary (no build-machine user or home directory).
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$ROOT=/openmkey --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$HOME=/build"
if command -v cargo-zigbuild >/dev/null; then
  cargo zigbuild --release --target "$TARGET.$GLIBC" -p openmkey
else
  echo "cargo-zigbuild absent : compilation contre la glibc de l'hôte" >&2
  cargo build --release --target "$TARGET" -p openmkey
fi
BIN=$ROOT/target/$TARGET/release/openmkey

rm -rf "$APPDIR"
install -Dm755 "$BIN" "$APPDIR/usr/bin/openmkey"
install -Dm755 packaging/AppRun "$APPDIR/AppRun"
install -Dm644 packaging/io.github.openmkey.OpenMKey.desktop "$APPDIR/io.github.openmkey.OpenMKey.desktop"
install -Dm644 packaging/io.github.openmkey.OpenMKey.desktop "$APPDIR/usr/share/applications/io.github.openmkey.OpenMKey.desktop"
install -Dm644 packaging/io.github.openmkey.OpenMKey.metainfo.xml "$APPDIR/usr/share/metainfo/io.github.openmkey.OpenMKey.metainfo.xml"
# Application ID = desktop file name = StartupWMClass = Wayland app_id = icon name.
ID=io.github.openmkey.OpenMKey
install -Dm644 assets/openmkey.svg "$APPDIR/usr/share/icons/hicolor/scalable/apps/$ID.svg"
mkdir -p "$APPDIR/usr/share/icons/hicolor/256x256/apps"
convert -background none -density 300 assets/openmkey.svg -resize 256x256 "$APPDIR/usr/share/icons/hicolor/256x256/apps/$ID.png"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/$ID.png" "$APPDIR/$ID.png"
ln -sf "$ID.png" "$APPDIR/.DirIcon"
if command -v desktop-file-validate >/dev/null; then desktop-file-validate "$APPDIR/$ID.desktop"; fi
"$BIN" --print-udev-rules > /dev/null # sanity check
"$APPDIR/usr/bin/openmkey" --print-udev-rules | install -Dm644 /dev/stdin "$APPDIR/usr/share/openmkey/70-openmkey.rules"
install -Dm644 LICENSE "$APPDIR/usr/share/licenses/openmkey/LICENSE"
install -Dm644 assets/fonts/OFL.txt "$APPDIR/usr/share/licenses/openmkey/OFL-font.txt"
install -Dm644 CHANGELOG.md "$APPDIR/usr/share/doc/openmkey/CHANGELOG.md"
install -Dm644 SECURITE.md "$APPDIR/usr/share/doc/openmkey/SECURITE.md"
install -Dm644 assets/icons/LICENSE-material-symbols.txt "$APPDIR/usr/share/licenses/openmkey/LICENSE-material-symbols.txt"

mkdir -p "$ROOT/dist"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 VERSION=$VERSION "$TOOLS/appimagetool" \
  --runtime-file "$TOOLS/runtime-x86_64" --no-appstream \
  "$APPDIR" "$ROOT/dist/OpenMKey-$VERSION-x86_64.AppImage"
(cd "$ROOT/dist" && sha256sum "OpenMKey-$VERSION-x86_64.AppImage" > "OpenMKey-$VERSION-x86_64.AppImage.sha256")
echo "→ dist/OpenMKey-$VERSION-x86_64.AppImage (+ .sha256)"
