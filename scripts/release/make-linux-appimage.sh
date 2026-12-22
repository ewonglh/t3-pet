#!/usr/bin/env bash
# Assembles an unsigned Linux preview AppImage for t3-pet.
#
# Usage: bash scripts/release/make-linux-appimage.sh [binary] [out-dir] [version] [arch] [icons-dir]
# Inputs may also be set via APP_BINARY, APP_OUT_DIR, APP_VERSION, APP_ARCH and APP_ICONS_DIR;
# arguments win. appimagetool is supplied through APPIMAGETOOL (required); relative paths resolve
# against the repo root. Defaults:
#   binary     target/release/t3pet-app
#   out-dir    dist
#   version    first `version = "..."` in the workspace Cargo.toml
#   arch       `uname -m`
#   icons-dir  build/icons
#
# Outputs:
#   <out-dir>/t3-pet-<version>-<appimage-arch>.AppImage
set -euo pipefail

fail() {
  echo "make-linux-appimage: $*" >&2
  exit 1
}

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/../.." && pwd)"

resolve() {
  case "$1" in
    /*) printf '%s\n' "$1" ;;
    *) printf '%s\n' "$repo_root/$1" ;;
  esac
}

binary="$(resolve "${1:-${APP_BINARY:-target/release/t3pet-app}}")"
out_dir="$(resolve "${2:-${APP_OUT_DIR:-dist}}")"
version="${3:-${APP_VERSION:-}}"
arch="${4:-${APP_ARCH:-}}"
icons_dir="$(resolve "${5:-${APP_ICONS_DIR:-build/icons}}")"

if [ -z "$version" ]; then
  version="$(sed -nE 's/^version = "([^"]+)".*/\1/p' "$repo_root/Cargo.toml" | head -n 1)"
fi
[ -n "$version" ] || fail "could not read the workspace version from $repo_root/Cargo.toml; set APP_VERSION"
case "$version" in
  */*|*' '*|*[!A-Za-z0-9._+-]*) fail "invalid version '$version'; set APP_VERSION to a plain version such as 0.7.2" ;;
esac

if [ -z "$arch" ]; then
  arch="$(uname -m)"
fi
case "$arch" in
  x86_64) appimage_arch=x86_64 ;;
  aarch64) appimage_arch=aarch64 ;;
  *) fail "unsupported architecture '$arch'; expected x86_64 or aarch64 (set APP_ARCH)" ;;
esac

appimagetool="${APPIMAGETOOL:-}"
[ -n "$appimagetool" ] || fail "APPIMAGETOOL is required; set it to the path of an appimagetool binary (download one from the AppImage releases)"
appimagetool="$(resolve "$appimagetool")"
[ -f "$appimagetool" ] || fail "appimagetool not found: $appimagetool (set APPIMAGETOOL to the downloaded appimagetool binary)"
[ -x "$appimagetool" ] || fail "appimagetool is not executable: $appimagetool (chmod +x it)"

[ -f "$binary" ] || fail "binary not found: $binary (build it first: cargo build --locked --release -p t3pet-app)"
[ -x "$binary" ] || fail "binary is not executable: $binary"

[ -d "$icons_dir" ] || fail "icons directory not found: $icons_dir (build the app first: cargo build --locked --release -p t3pet-app)"
# build.rs writes build/icons/hicolor/<size>x<size>/apps/t3-pet.png; accept either build/icons
# (the default) or the hicolor directory itself.
if [ -d "$icons_dir/hicolor" ]; then
  hicolor_dir="$icons_dir/hicolor"
else
  hicolor_dir="$icons_dir"
fi
[ -f "$hicolor_dir/256x256/apps/t3-pet.png" ] || fail "missing icon: $hicolor_dir/256x256/apps/t3-pet.png (build.rs writes the icons on Linux; build the app first)"

[ -f "$repo_root/LICENSE" ] || fail "LICENSE not found: $repo_root/LICENSE"

appdir="$out_dir/t3-pet.AppDir"
appimage="$out_dir/t3-pet-${version}-${appimage_arch}.AppImage"

mkdir -p "$out_dir"
rm -rf "$appdir"
rm -f "$appimage"

mkdir -p \
  "$appdir/usr/bin" \
  "$appdir/usr/share/applications" \
  "$appdir/usr/share/doc/t3-pet"

cp "$binary" "$appdir/usr/bin/t3pet-app" || fail "could not copy $binary to $appdir/usr/bin/t3pet-app"
chmod 755 "$appdir/usr/bin/t3pet-app" || fail "could not make $appdir/usr/bin/t3pet-app executable"

ln -s usr/bin/t3pet-app "$appdir/AppRun" || fail "could not link $appdir/AppRun"

cat > "$appdir/t3-pet.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=T3 Pet
Comment=Desktop pet that follows your T3 Code sessions
Exec=t3pet-app
Icon=t3-pet
Terminal=false
Categories=Utility;
StartupNotify=false
DESKTOP
[ -s "$appdir/t3-pet.desktop" ] || fail "could not write $appdir/t3-pet.desktop"
chmod 644 "$appdir/t3-pet.desktop"
cp "$appdir/t3-pet.desktop" "$appdir/usr/share/applications/t3-pet.desktop" || fail "could not copy the desktop entry into usr/share/applications"
chmod 644 "$appdir/usr/share/applications/t3-pet.desktop"

cp "$hicolor_dir/256x256/apps/t3-pet.png" "$appdir/t3-pet.png" || fail "could not copy the 256x256 icon to $appdir/t3-pet.png"
chmod 644 "$appdir/t3-pet.png" || fail "could not chmod $appdir/t3-pet.png"

icon_count=0
for size_dir in "$hicolor_dir"/*x*/; do
  [ -d "$size_dir" ] || continue
  size="$(basename "$size_dir")"
  src="$size_dir/apps/t3-pet.png"
  [ -f "$src" ] || continue
  dest_dir="$appdir/usr/share/icons/hicolor/$size/apps"
  mkdir -p "$dest_dir"
  cp "$src" "$dest_dir/t3-pet.png" || fail "could not copy $src to $dest_dir/t3-pet.png"
  chmod 644 "$dest_dir/t3-pet.png" || fail "could not chmod $dest_dir/t3-pet.png"
  icon_count=$((icon_count + 1))
done
[ "$icon_count" -gt 0 ] || fail "no <size>x<size>/apps/t3-pet.png icons found in $hicolor_dir"

cp "$repo_root/LICENSE" "$appdir/usr/share/doc/t3-pet/copyright" || fail "could not copy $repo_root/LICENSE to $appdir/usr/share/doc/t3-pet/copyright"
chmod 644 "$appdir/usr/share/doc/t3-pet/copyright" || fail "could not chmod $appdir/usr/share/doc/t3-pet/copyright"

ARCH="$appimage_arch" APPIMAGE_EXTRACT_AND_RUN="${APPIMAGE_EXTRACT_AND_RUN:-1}" \
  "$appimagetool" --no-appstream "$appdir" "$appimage" || fail "appimagetool could not build $appimage"
[ -f "$appimage" ] || fail "appimagetool did not produce $appimage"

rm -rf "$appdir"

echo "make-linux-appimage: built $appimage ($version, $appimage_arch, $icon_count icons)"
